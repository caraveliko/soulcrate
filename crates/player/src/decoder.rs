use soulcrate_core::{CoreError, CoreResult};
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Symphonia-backed audio decoder producing interleaved stereo `f32` PCM samples.
pub struct SymphoniaDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    duration_ms: u64,
    decoded_frames: u64,
    sample_buf: Option<SampleBuffer<f32>>,
}

impl SymphoniaDecoder {
    pub fn open(path: &Path) -> CoreResult<Self> {
        let file = File::open(path)?;
        let mss = MediaSourceStream::new(
            Box::new(file),
            symphonia::core::io::MediaSourceStreamOptions::default(),
        );

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| CoreError::Audio(format!("probe {}: {e}", path.display())))?;

        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| CoreError::Audio(format!("no audio track in {}", path.display())))?;

        let track_id = track.id;
        let sample_rate = track.codec_params.sample_rate.unwrap_or(44100);
        let duration_ms = track
            .codec_params
            .n_frames
            .map_or(0, |frames| (frames * 1000) / u64::from(sample_rate.max(1)));

        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| CoreError::Audio(format!("decoder init {}: {e}", path.display())))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            sample_rate,
            duration_ms,
            decoded_frames: 0,
            sample_buf: None,
        })
    }

    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[must_use]
    pub const fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    #[must_use]
    pub const fn position_ms(&self) -> u64 {
        (self.decoded_frames * 1000) / self.sample_rate as u64
    }

    /// Decodes the next packet into `out` as interleaved stereo `f32` samples.
    /// Returns `Ok(0)` on clean EOF.
    pub fn decode_next_packet(&mut self, out: &mut Vec<f32>) -> CoreResult<usize> {
        out.clear();

        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::IoError(ref err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(0);
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(CoreError::Audio(format!("read packet: {e}"))),
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(CoreError::Audio(format!("decode packet: {e}"))),
            };

            let spec = *decoded.spec();
            let channels = spec.channels.count().max(1);
            let frames = decoded.frames();

            let sbuf = self
                .sample_buf
                .get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
            if sbuf.capacity() < decoded.capacity() {
                *sbuf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            }
            sbuf.copy_interleaved_ref(decoded);

            let samples = sbuf.samples();
            if channels == 2 {
                out.extend_from_slice(samples);
            } else if channels == 1 {
                out.reserve(frames * 2);
                for &s in samples {
                    out.push(s);
                    out.push(s);
                }
            } else {
                out.reserve(frames * 2);
                for frame in samples.chunks_exact(channels) {
                    out.push(frame[0]);
                    out.push(frame[1]);
                }
            }

            self.decoded_frames += frames as u64;
            return Ok(out.len());
        }
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn seek(&mut self, position_ms: u64) -> CoreResult<()> {
        let secs = position_ms / 1000;
        let frac = (position_ms % 1000) as f64 / 1000.0;
        let seek_to = SeekTo::Time {
            time: Time::new(secs, frac),
            track_id: Some(self.track_id),
        };
        let seeked = self
            .format
            .seek(SeekMode::Accurate, seek_to)
            .map_err(|e| CoreError::Audio(format!("seek to {position_ms}ms: {e}")))?;
        self.decoder.reset();
        self.decoded_frames = seeked.actual_ts;
        Ok(())
    }
}
