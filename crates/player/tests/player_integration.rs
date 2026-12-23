#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Split};
use soulcrate_core::{
    AppEvent, AudioPlayer, EventBus, PlayableTrack, PlaybackState, PlayerSnapshot, ReplayGainInfo,
    ReplayGainMode,
};
use soulcrate_player::{
    GaplessPlaybackEngine, LinearResampler, NativeAudioPlayer, SymphoniaDecoder,
    compute_replay_gain_linear,
};
use std::path::PathBuf;
use uuid::Uuid;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

/// Polls `player.snapshot()` until `cond` holds or the timeout expires.
/// Fixed sleeps make worker-based tests flaky: the headless worker startup
/// (OS media controls registration) and its tick period vary widely with
/// machine speed and load, while the snapshot properties settle eventually.
async fn wait_for_snapshot<F>(
    player: &NativeAudioPlayer,
    cond: F,
    timeout: std::time::Duration,
) -> bool
where
    F: Fn(&PlayerSnapshot) -> bool,
{
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if cond(&player.snapshot()) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[test]
fn test_symphonia_decodes_flac_mp3_m4a_and_seeks() {
    for name in ["sample.flac", "sample.mp3", "sample.m4a"] {
        let path = fixtures_dir().join(name);
        let mut decoder = SymphoniaDecoder::open(&path).unwrap();
        assert_eq!(decoder.sample_rate(), 44100, "sample rate for {name}");
        assert!(decoder.duration_ms() >= 900, "duration for {name}");

        let mut buf = Vec::new();
        let read = decoder.decode_next_packet(&mut buf).unwrap();
        assert!(read > 0, "expected decoded samples for {name}");
        assert!(
            buf.iter().any(|&s| s.abs() > 1e-4),
            "expected non-silent audio for {name}"
        );

        decoder.seek(500).unwrap();
        assert!(decoder.position_ms() >= 450, "seek position for {name}");
    }
}

#[test]
fn test_replay_gain_calculation_and_peak_limiting() {
    let rg = ReplayGainInfo {
        track_gain_db: Some(6.0), // ~2.0x linear
        track_peak: Some(0.8),    // 2.0 * 0.8 = 1.6 > 1.0 -> must be limited to 1.0 / 0.8 = 1.25
        album_gain_db: Some(-6.0),
        album_peak: Some(0.95),
    };

    assert!((compute_replay_gain_linear(&rg, ReplayGainMode::Off, 0.0) - 1.0).abs() < 1e-6);

    let track_lin = compute_replay_gain_linear(&rg, ReplayGainMode::Track, 0.0);
    assert!(
        (track_lin * 0.8 - 1.0).abs() < 1e-4,
        "peak limiting failed: {track_lin}"
    );

    let album_lin = compute_replay_gain_linear(&rg, ReplayGainMode::Album, 0.0);
    assert!((album_lin - 10.0_f32.powf(-6.0 / 20.0)).abs() < 1e-4);
}

#[test]
fn test_resampler_converts_44100_to_48000() {
    let mut resampler = LinearResampler::new(44100, 48000);
    // 4410 stereo frames (8820 interleaved f32 samples) = 100ms
    let input: Vec<f32> = (0_u16..4410)
        .flat_map(|i| {
            let v = (f32::from(i) * 0.05).sin();
            [v, v]
        })
        .collect();
    let mut output = Vec::new();
    resampler.process(&input, &mut output);
    let out_frames = output.len() / 2;
    assert!(
        (4780..=4820).contains(&out_frames),
        "expected ~4800 frames, got {out_frames}"
    );
}

#[test]
fn test_gapless_transition_across_two_tracks_in_ringbuf() {
    let flac = fixtures_dir().join("sample.flac");
    let tracks = vec![
        PlayableTrack {
            track_id: Uuid::new_v4(),
            file_path: flac.clone(),
            title: "Track 1".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            duration_ms: 1000,
            replay_gain: ReplayGainInfo::default(),
        },
        PlayableTrack {
            track_id: Uuid::new_v4(),
            file_path: flac,
            title: "Track 2".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            duration_ms: 1000,
            replay_gain: ReplayGainInfo::default(),
        },
    ];

    let rb = HeapRb::<f32>::new(4096);
    let (mut prod, mut cons) = rb.split();
    let mut engine = GaplessPlaybackEngine::new(44100);
    engine.set_queue(tracks, 0).unwrap();

    let mut total_samples_drained = 0usize;
    let mut saw_track_two = false;

    for _ in 0..400 {
        let finished = engine.pump_into(&mut prod).unwrap();
        if engine.queue_index() == 1 {
            saw_track_two = true;
        }
        while cons.try_pop().is_some() {
            total_samples_drained += 1;
        }
        if finished {
            break;
        }
    }

    assert!(
        saw_track_two,
        "engine should have transitioned gaplessly to track 2"
    );
    assert!(
        total_samples_drained >= 44100 * 2 * 2 - 4096,
        "expected ~2 seconds of stereo audio, drained {total_samples_drained} samples"
    );
}

#[tokio::test]
async fn test_native_audio_player_lifecycle_and_events() {
    let bus = EventBus::new(64);
    let mut rx = bus.subscribe();
    let player = NativeAudioPlayer::new_headless(bus);

    let flac = fixtures_dir().join("sample.flac");
    let t1 = PlayableTrack {
        track_id: Uuid::new_v4(),
        file_path: flac.clone(),
        title: "One".to_string(),
        artist: "Test".to_string(),
        album: "Album".to_string(),
        duration_ms: 1000,
        replay_gain: ReplayGainInfo::default(),
    };
    let t2 = PlayableTrack {
        track_id: Uuid::new_v4(),
        file_path: flac,
        title: "Two".to_string(),
        artist: "Test".to_string(),
        album: "Album".to_string(),
        duration_ms: 1000,
        replay_gain: ReplayGainInfo::default(),
    };

    player
        .set_queue(vec![t1.clone(), t2.clone()], 0)
        .await
        .unwrap();
    player.play().await.unwrap();
    assert!(
        wait_for_snapshot(
            &player,
            |s| s.state == PlaybackState::Playing,
            std::time::Duration::from_secs(5)
        )
        .await,
        "player should reach the Playing state"
    );

    let snap = player.snapshot();
    assert_eq!(snap.state, PlaybackState::Playing);
    assert_eq!(snap.queue_len, 2);

    player.seek(500).await.unwrap();
    player.set_volume(0.65).await.unwrap();
    player
        .set_replay_gain_mode(ReplayGainMode::Track)
        .await
        .unwrap();
    player.next().await.unwrap();
    assert!(
        wait_for_snapshot(
            &player,
            |s| s.queue_index == 1,
            std::time::Duration::from_secs(5)
        )
        .await,
        "next() should move the queue to index 1"
    );
    assert_eq!(player.snapshot().queue_index, 1);

    player.pause().await.unwrap();
    assert!(
        wait_for_snapshot(
            &player,
            |s| s.state == PlaybackState::Paused,
            std::time::Duration::from_secs(5)
        )
        .await,
        "pause() should move to the Paused state"
    );
    assert_eq!(player.snapshot().state, PlaybackState::Paused);

    player.stop().await.unwrap();
    assert!(
        wait_for_snapshot(
            &player,
            |s| s.state == PlaybackState::Stopped,
            std::time::Duration::from_secs(5)
        )
        .await,
        "stop() should move to the Stopped state"
    );
    assert_eq!(player.snapshot().state, PlaybackState::Stopped);

    // Poll the event bus with a deadline instead of a single drain after a
    // fixed sleep: under load the worker may publish the events slightly
    // after the snapshot settles. The asserted conditions are unchanged.
    let mut saw_playing = false;
    let mut saw_volume = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !(saw_playing && saw_volume) && std::time::Instant::now() < deadline {
        if let Ok(ev) = rx.try_recv() {
            match ev {
                AppEvent::PlaybackStateChanged {
                    state: PlaybackState::Playing,
                    ..
                } => saw_playing = true,
                AppEvent::VolumeChanged { .. } => saw_volume = true,
                _ => {}
            }
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    assert!(saw_playing);
    assert!(saw_volume);
}

#[test]
fn test_engine_enqueue_append_and_play_next() {
    let flac = fixtures_dir().join("sample.flac");
    let track = |title: &str| PlayableTrack {
        track_id: Uuid::new_v4(),
        file_path: flac.clone(),
        title: title.to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        duration_ms: 1000,
        replay_gain: ReplayGainInfo::default(),
    };
    let t1 = track("One");
    let t2 = track("Two");
    let t3 = track("Three");
    let t4 = track("Four");

    let mut engine = GaplessPlaybackEngine::new(44100);
    engine.set_queue(vec![t1.clone(), t2.clone()], 0).unwrap();
    engine.enqueue(vec![t3.clone()], false).unwrap();
    assert_eq!(engine.queue_len(), 3);
    assert_eq!(engine.current_track().unwrap().title, "One");
    assert!(engine.next_track().unwrap());
    assert_eq!(engine.current_track().unwrap().title, "Two");
    assert!(engine.next_track().unwrap());
    assert_eq!(engine.current_track().unwrap().title, "Three");

    engine.set_queue(vec![t1.clone(), t2.clone()], 0).unwrap();
    engine.enqueue(vec![t3.clone(), t4.clone()], true).unwrap();
    assert_eq!(engine.queue_len(), 4);
    assert_eq!(engine.queue_index(), 0);
    assert!(engine.next_track().unwrap());
    assert_eq!(engine.current_track().unwrap().title, "Three");
    assert!(engine.next_track().unwrap());
    assert_eq!(engine.current_track().unwrap().title, "Four");
    assert!(engine.next_track().unwrap());
    assert_eq!(engine.current_track().unwrap().title, "Two");
    assert!(!engine.next_track().unwrap());

    let mut empty = GaplessPlaybackEngine::new(44100);
    empty.enqueue(vec![t1], false).unwrap();
    assert_eq!(empty.queue_len(), 1);
    assert_eq!(empty.current_track().unwrap().title, "One");
}

#[tokio::test]
async fn test_manual_seek_near_end_flushes_ringbuf_and_advances_promptly() {
    // End-to-end regression for the unflushed ringbuf: before the fix, a
    // manual seek moved the decoder but left ~1 s of audio from the OLD
    // position in the ringbuf, so the engine could only decode forward at
    // the rate the stale audio was drained by the worker (~10 ms per tick):
    // the queue advance lagged the seek by hundreds of milliseconds (up to
    // ~1 s). With the producer flushed on manual seeks, the remaining audio
    // is re-decoded from the target immediately and the engine advances to
    // the next track within a few worker ticks.
    let bus = EventBus::new(64);
    let player = NativeAudioPlayer::new_headless(bus);

    let flac = fixtures_dir().join("sample.flac");
    let track = |title: &str| PlayableTrack {
        track_id: Uuid::new_v4(),
        file_path: flac.clone(),
        title: title.to_string(),
        artist: "Test".to_string(),
        album: "Album".to_string(),
        duration_ms: 1000,
        replay_gain: ReplayGainInfo::default(),
    };

    if let Err(e) = player
        .set_queue(vec![track("One"), track("Two"), track("Three")], 0)
        .await
    {
        panic!("set_queue failed: {e}");
    }
    if let Err(e) = player.play().await {
        panic!("play failed: {e}");
    }

    // Wait (bounded) for playback to start and naturally advance to track 2:
    // track 1 (~1 s, the same size as the ring) is fully buffered in the
    // first ticks and the engine moves on while its audio is drained at
    // realtime rate. Fixed sleeps here are flaky on slow or loaded machines.
    assert!(
        wait_for_snapshot(
            &player,
            |s| s.state == PlaybackState::Playing && s.queue_index == 1,
            std::time::Duration::from_secs(5)
        )
        .await,
        "playback should start and advance naturally to track 2"
    );
    let snap = player.snapshot();
    assert_eq!(snap.state, PlaybackState::Playing);
    assert_eq!(snap.queue_index, 1, "playback should be on track 2");

    // Manual seek close to the end of track 2 (~1000 ms long).
    let target = snap.duration_ms.saturating_sub(300).max(600);
    if let Err(e) = player.seek(target).await {
        panic!("seek failed: {e}");
    }

    // With the ringbuf flushed, the engine exhausts track 2 and advances to
    // track 3 within a few worker ticks (~20-60 ms). Without the flush it
    // would take >= 300 ms: the decoder can only push ~10 ms of audio per
    // worker tick while the stale audio drains, and every tick sleeps 10 ms,
    // so the ~300 ms of remaining audio is a hard floor. 250 ms is the
    // regression boundary: above the flushed path, below the unflushed one.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    let mut observed = None;
    loop {
        let s = player.snapshot();
        if s.queue_index >= 2 {
            observed = Some(s);
            break;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    let Some(s) = observed else {
        panic!(
            "ringbuf flush regression: the queue did not advance to track 3 within 250 ms \
             after the manual seek; last snapshot: {:?}",
            player.snapshot()
        );
    };
    // The snapshot must reflect the seek target: after the flush the engine
    // refills the ring from the target position (t2 tail + ~target ms of t3).
    assert!(
        s.position_ms + 150 >= target,
        "snapshot should reflect the seek target: position_ms={}, target={target}",
        s.position_ms
    );
}
