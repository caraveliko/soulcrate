use crate::cue::parse_cue_sheet;
use crate::integrity::verify_flac_file;
use async_trait::async_trait;
use soulcrate_core::{
    AppEvent, AudioConverter, AudioFormat, ConversionJob, ConversionProfile, ConversionReport,
    CoreError, CoreResult, EventBus, IntegrityReport, LossyToLosslessPolicy,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

/// Concurrent `FFmpeg` worker pool supporting all lossless/lossy formats,
/// metadata/cover preservation, FLAC+CUE splitting, and lossy->lossless guards.
pub struct FfmpegConverter {
    bus: EventBus,
}

impl FfmpegConverter {
    #[must_use]
    pub const fn new(bus: EventBus) -> Self {
        Self { bus }
    }

    fn extension_for(format: AudioFormat) -> &'static str {
        match format {
            AudioFormat::Flac => "flac",
            AudioFormat::Alac | AudioFormat::Aac => "m4a",
            AudioFormat::Wav => "wav",
            AudioFormat::Aiff => "aiff",
            AudioFormat::WavPack => "wv",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Opus => "opus",
            AudioFormat::OggVorbis => "ogg",
        }
    }

    fn codec_args(profile: &ConversionProfile) -> Vec<String> {
        let mut args = Vec::new();
        match profile.target_format {
            AudioFormat::Flac => {
                args.extend(["-c:a".to_string(), "flac".to_string()]);
            }
            AudioFormat::Alac => {
                args.extend(["-c:a".to_string(), "alac".to_string()]);
            }
            AudioFormat::Wav => {
                args.extend(["-c:a".to_string(), "pcm_s16le".to_string()]);
            }
            AudioFormat::Aiff => {
                args.extend(["-c:a".to_string(), "pcm_s16be".to_string()]);
            }
            AudioFormat::WavPack => {
                args.extend(["-c:a".to_string(), "wavpack".to_string()]);
            }
            AudioFormat::Mp3 => {
                args.extend(["-c:a".to_string(), "libmp3lame".to_string()]);
                if let Some(kbps) = profile.bitrate_kbps {
                    args.extend(["-b:a".to_string(), format!("{kbps}k")]);
                } else if let Some(q) = profile.quality {
                    args.extend(["-q:a".to_string(), q.to_string()]);
                }
            }
            AudioFormat::Opus => {
                args.extend(["-c:a".to_string(), "libopus".to_string()]);
                let kbps = profile.bitrate_kbps.unwrap_or(160);
                args.extend(["-b:a".to_string(), format!("{kbps}k")]);
            }
            AudioFormat::Aac => {
                args.extend(["-c:a".to_string(), "aac".to_string()]);
                let kbps = profile.bitrate_kbps.unwrap_or(256);
                args.extend(["-b:a".to_string(), format!("{kbps}k")]);
            }
            AudioFormat::OggVorbis => {
                args.extend(["-c:a".to_string(), "libvorbis".to_string()]);
                if let Some(kbps) = profile.bitrate_kbps {
                    args.extend(["-b:a".to_string(), format!("{kbps}k")]);
                } else if let Some(q) = profile.quality {
                    args.extend(["-q:a".to_string(), q.to_string()]);
                }
            }
        }
        args
    }

    async fn run_ffmpeg_with_cancel(mut cmd: Command, cancel: CancellationToken) -> CoreResult<()> {
        cmd.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| CoreError::Conversion(format!("failed to spawn ffmpeg: {e}")))?;

        let stderr_handle = child.stderr.take();

        tokio::select! {
            () = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(CoreError::Conversion("ffmpeg job cancelled".to_string()))
            }
            status = child.wait() => {
                let status = status.map_err(|e| CoreError::Conversion(format!("wait ffmpeg: {e}")))?;
                if !status.success() {
                    let mut err_msg = String::new();
                    if let Some(mut se) = stderr_handle {
                        use tokio::io::AsyncReadExt;
                        let _ = se.read_to_string(&mut err_msg).await;
                    }
                    return Err(CoreError::Conversion(format!(
                        "ffmpeg exited with {status}: {err_msg}"
                    )));
                }
                Ok(())
            }
        }
    }
}

#[async_trait]
impl AudioConverter for FfmpegConverter {
    #[allow(clippy::too_many_lines)]
    async fn convert_batch(
        &self,
        job: ConversionJob,
        cancel: CancellationToken,
    ) -> CoreResult<ConversionReport> {
        if job.input_files.is_empty() {
            return Err(CoreError::InvalidInput(
                "conversion job has no input files".to_string(),
            ));
        }

        let mut warnings = Vec::new();
        for input in &job.input_files {
            if let Some(ext) = input.extension().and_then(|e| e.to_str())
                && let Some(src_fmt) = AudioFormat::from_extension(ext)
                && !src_fmt.is_lossless()
                && job.profile.target_format.is_lossless()
            {
                match job.lossy_to_lossless_policy {
                    LossyToLosslessPolicy::Block => {
                        self.bus.publish(AppEvent::LossyToLosslessBlocked {
                            job_id: job.job_id,
                            source_format: src_fmt,
                            target_format: job.profile.target_format,
                        });
                        return Err(CoreError::PolicyViolation(format!(
                            "blocked lossy ({}) to lossless ({}) transcode for {}",
                            src_fmt.as_str(),
                            job.profile.target_format.as_str(),
                            input.display()
                        )));
                    }
                    LossyToLosslessPolicy::Warn => {
                        let msg = format!(
                            "Lossy ({}) -> Lossless ({}) conversion requested for {}",
                            src_fmt.as_str(),
                            job.profile.target_format.as_str(),
                            input.display()
                        );
                        self.bus.publish(AppEvent::SystemWarning {
                            component: "converter".to_string(),
                            message: msg.clone(),
                        });
                        warnings.push(msg);
                    }
                    LossyToLosslessPolicy::Allow => {}
                }
            }
        }

        tokio::fs::create_dir_all(&job.output_dir).await?;

        let total_tracks = job.input_files.len();
        self.bus.publish(AppEvent::ConversionStarted {
            job_id: job.job_id,
            input_count: total_tracks,
            target_format: job.profile.target_format,
        });

        let concurrency = job.max_concurrency.max(1);
        let semaphore = Arc::new(Semaphore::new(concurrency));
        let completed = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::with_capacity(total_tracks);

        for input in job.input_files {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| CoreError::Conversion(format!("semaphore closed: {e}")))?;

            let out_dir = job.output_dir.clone();
            let profile = job.profile.clone();
            let cancel_child = cancel.child_token();
            let bus = self.bus.clone();
            let completed_ref = Arc::clone(&completed);
            let job_id = job.job_id;

            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let stem = input
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("track");
                let ext = Self::extension_for(profile.target_format);
                let output_path = out_dir.join(format!("{stem}.{ext}"));

                let mut cmd = Command::new("ffmpeg");
                cmd.arg("-y").arg("-i").arg(&input);

                if profile.preserve_metadata {
                    cmd.args(["-map_metadata", "0"]);
                } else {
                    cmd.args(["-map_metadata", "-1"]);
                }

                // Opus in Ogg container doesn't reliably accept video stream mapping via -map 0:v
                if profile.preserve_cover_art && profile.target_format != AudioFormat::Opus {
                    cmd.args(["-map", "0:a", "-map", "0:v?", "-c:v", "copy"]);
                } else {
                    cmd.args(["-map", "0:a", "-vn"]);
                }

                for arg in Self::codec_args(&profile) {
                    cmd.arg(arg);
                }

                cmd.arg(&output_path);

                Self::run_ffmpeg_with_cancel(cmd, cancel_child).await?;

                let done = completed_ref.fetch_add(1, Ordering::SeqCst) + 1;
                bus.publish(AppEvent::ConversionProgress {
                    job_id,
                    completed_tracks: done,
                    total_tracks,
                });

                Ok::<PathBuf, CoreError>(output_path)
            }));
        }

        let mut output_files = Vec::with_capacity(total_tracks);
        for handle in handles {
            let path = handle
                .await
                .map_err(|e| CoreError::Conversion(format!("worker join error: {e}")))??;
            output_files.push(path);
        }

        self.bus.publish(AppEvent::ConversionCompleted {
            job_id: job.job_id,
            output_dir: job.output_dir.to_string_lossy().into_owned(),
        });

        Ok(ConversionReport {
            job_id: job.job_id,
            output_files,
            warnings,
        })
    }

    #[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
    async fn split_flac_cue(
        &self,
        flac_path: &Path,
        cue_path: &Path,
        output_dir: &Path,
        cancel: CancellationToken,
    ) -> CoreResult<Vec<PathBuf>> {
        let cue_content = tokio::fs::read_to_string(cue_path).await?;
        let sheet = parse_cue_sheet(&cue_content)?;
        tokio::fs::create_dir_all(output_dir).await?;

        let mut outputs = Vec::with_capacity(sheet.tracks.len());

        for (idx, track) in sheet.tracks.iter().enumerate() {
            let start_secs = format!("{:.3}", track.start_ms as f64 / 1000.0);
            let title_safe = track
                .title
                .as_deref()
                .unwrap_or("Track")
                .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
            let out_path =
                output_dir.join(format!("{:02} - {title_safe}.flac", track.track_number));

            let mut cmd = Command::new("ffmpeg");
            cmd.arg("-y")
                .arg("-ss")
                .arg(&start_secs)
                .arg("-i")
                .arg(flac_path);

            if let Some(next_track) = sheet.tracks.get(idx + 1)
                && next_track.start_ms > track.start_ms
            {
                let dur_secs = format!(
                    "{:.3}",
                    (next_track.start_ms - track.start_ms) as f64 / 1000.0
                );
                cmd.arg("-t").arg(dur_secs);
            }

            cmd.args(["-c:a", "flac"]);

            if let Some(ref title) = track.title {
                cmd.args(["-metadata", &format!("title={title}")]);
            }
            if let Some(artist) = track.performer.as_ref().or(sheet.performer.as_ref()) {
                cmd.args(["-metadata", &format!("artist={artist}")]);
            }
            if let Some(ref album) = sheet.title {
                cmd.args(["-metadata", &format!("album={album}")]);
            }
            cmd.args(["-metadata", &format!("track={}", track.track_number)]);

            cmd.arg(&out_path);
            Self::run_ffmpeg_with_cancel(cmd, cancel.child_token()).await?;
            outputs.push(out_path);
        }

        self.bus.publish(AppEvent::CueSplitCompleted {
            batch_id: output_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cue-split")
                .to_string(),
            generated_tracks: outputs.len(),
        });

        Ok(outputs)
    }

    async fn verify_flac_integrity(&self, path: &Path) -> CoreResult<IntegrityReport> {
        verify_flac_file(path).await
    }
}
