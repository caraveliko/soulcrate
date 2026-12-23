#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use soulcrate_converter::{FfmpegConverter, parse_cue_sheet};
use soulcrate_core::{
    AppEvent, AudioConverter, AudioFormat, ConversionJob, ConversionProfile, CoreError, EventBus,
    LossyToLosslessPolicy, MetadataStore,
};
use soulcrate_library::LoftyMetadataStore;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn copy_fixture(name: &str, dest_dir: &Path) -> PathBuf {
    let src = fixtures_dir().join(name);
    let dst = dest_dir.join(name);
    std::fs::copy(&src, &dst).unwrap();
    dst
}

#[test]
fn test_cue_sheet_parser_timestamps_and_tracks() {
    let cue_text = r#"
PERFORMER "Portishead"
TITLE "Dummy"
FILE "Dummy.flac" WAVE
  TRACK 01 AUDIO
    TITLE "Mysterons"
    PERFORMER "Portishead"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Sour Times"
    INDEX 00 03:44:00
    INDEX 01 03:45:37
"#;

    let sheet = parse_cue_sheet(cue_text).unwrap();
    assert_eq!(sheet.performer.as_deref(), Some("Portishead"));
    assert_eq!(sheet.title.as_deref(), Some("Dummy"));
    assert_eq!(sheet.file_name, "Dummy.flac");
    assert_eq!(sheet.tracks.len(), 2);

    assert_eq!(sheet.tracks[0].track_number, 1);
    assert_eq!(sheet.tracks[0].title.as_deref(), Some("Mysterons"));
    assert_eq!(sheet.tracks[0].start_ms, 0);

    // 3m45s + 37/75s = 225_000 + 493ms = 225_493ms
    assert_eq!(sheet.tracks[1].track_number, 2);
    assert_eq!(sheet.tracks[1].title.as_deref(), Some("Sour Times"));
    assert_eq!(sheet.tracks[1].start_ms, 225_493);
}

#[tokio::test]
async fn test_verify_flac_integrity_valid_and_corrupted() {
    let bus = EventBus::new(16);
    let converter = FfmpegConverter::new(bus);

    let valid = converter
        .verify_flac_integrity(&fixtures_dir().join("sample.flac"))
        .await
        .unwrap();
    assert!(
        valid.is_valid,
        "expected valid sample.flac: {:?}",
        valid.details
    );

    let dir = TempDir::new().unwrap();
    let corrupted_path = dir.path().join("corrupted.flac");
    let raw = std::fs::read(fixtures_dir().join("sample.flac")).unwrap();
    std::fs::write(&corrupted_path, &raw[..512]).unwrap();

    let corrupted = converter
        .verify_flac_integrity(&corrupted_path)
        .await
        .unwrap();
    assert!(
        !corrupted.is_valid,
        "truncated flac must fail integrity check"
    );
}

#[tokio::test]
async fn test_lossy_to_lossless_policy_block_and_warn() {
    let dir = TempDir::new().unwrap();
    let mp3 = copy_fixture("sample.mp3", dir.path());
    let out_dir = dir.path().join("out");

    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();
    let converter = FfmpegConverter::new(bus);

    let profile = ConversionProfile {
        name: "Archive FLAC".to_string(),
        target_format: AudioFormat::Flac,
        bitrate_kbps: None,
        quality: None,
        preserve_sample_rate: true,
        preserve_bit_depth: true,
        preserve_metadata: true,
        preserve_cover_art: true,
    };

    // 1. Block policy
    let block_job = ConversionJob {
        job_id: Uuid::new_v4(),
        input_files: vec![mp3.clone()],
        output_dir: out_dir.clone(),
        profile: profile.clone(),
        lossy_to_lossless_policy: LossyToLosslessPolicy::Block,
        max_concurrency: 2,
    };
    let err = converter
        .convert_batch(block_job, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::PolicyViolation(_)));

    let mut saw_blocked = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, AppEvent::LossyToLosslessBlocked { .. }) {
            saw_blocked = true;
        }
    }
    assert!(saw_blocked, "expected AppEvent::LossyToLosslessBlocked");

    // 2. Warn policy
    let warn_job = ConversionJob {
        job_id: Uuid::new_v4(),
        input_files: vec![mp3],
        output_dir: out_dir,
        profile,
        lossy_to_lossless_policy: LossyToLosslessPolicy::Warn,
        max_concurrency: 2,
    };
    let report = converter
        .convert_batch(warn_job, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(report.output_files.len(), 1);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.output_files[0].exists());
}

#[tokio::test]
async fn test_convert_flac_to_mp3_and_opus_preserving_metadata() {
    let dir = TempDir::new().unwrap();
    let flac = copy_fixture("sample.flac", dir.path());

    let bus = EventBus::new(32);
    let converter = FfmpegConverter::new(bus);
    let meta_store = LoftyMetadataStore;

    for (fmt, bitrate) in [(AudioFormat::Mp3, 192), (AudioFormat::Opus, 128)] {
        let out_dir = dir.path().join(fmt.codec_str());
        let job = ConversionJob {
            job_id: Uuid::new_v4(),
            input_files: vec![flac.clone()],
            output_dir: out_dir,
            profile: ConversionProfile {
                name: format!("Portable {}", fmt.as_str()),
                target_format: fmt,
                bitrate_kbps: Some(bitrate),
                quality: None,
                preserve_sample_rate: true,
                preserve_bit_depth: false,
                preserve_metadata: true,
                preserve_cover_art: true,
            },
            lossy_to_lossless_policy: LossyToLosslessPolicy::Block,
            max_concurrency: 2,
        };

        let report = converter
            .convert_batch(job, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(report.output_files.len(), 1);
        let out_file = &report.output_files[0];
        assert!(out_file.exists());

        let read_back = meta_store.read_track_metadata(out_file).unwrap();
        assert_eq!(read_back.title.as_deref(), Some("Track One"));
        assert_eq!(read_back.artist.as_deref(), Some("Test Artist"));
        assert_eq!(read_back.album.as_deref(), Some("Test Album"));
    }
}

#[tokio::test]
async fn test_split_flac_cue_generates_individual_tracks() {
    let dir = TempDir::new().unwrap();
    let image_flac = dir.path().join("image.flac");
    let cue_path = dir.path().join("image.cue");
    let split_out = dir.path().join("split");

    // Generate a 2-second FLAC image using ffmpeg
    let status = tokio::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2:sample_rate=44100",
            "-ac",
            "2",
            "-sample_fmt",
            "s16",
        ])
        .arg(&image_flac)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(status.success());

    let cue_content = r#"
PERFORMER "Test Artist"
TITLE "Split Album"
FILE "image.flac" WAVE
  TRACK 01 AUDIO
    TITLE "First Half"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Second Half"
    INDEX 01 00:01:00
"#;
    std::fs::write(&cue_path, cue_content).unwrap();

    let bus = EventBus::new(32);
    let mut rx = bus.subscribe();
    let converter = FfmpegConverter::new(bus);

    let outputs = converter
        .split_flac_cue(&image_flac, &cue_path, &split_out, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(outputs.len(), 2);
    for out in &outputs {
        assert!(out.exists());
        let report = converter.verify_flac_integrity(out).await.unwrap();
        assert!(
            report.is_valid,
            "split track failed integrity: {}",
            out.display()
        );
    }

    let mut saw_split = false;
    while let Ok(ev) = rx.try_recv() {
        if let AppEvent::CueSplitCompleted {
            generated_tracks, ..
        } = ev
        {
            assert_eq!(generated_tracks, 2);
            saw_split = true;
        }
    }
    assert!(saw_split, "expected AppEvent::CueSplitCompleted");
}
