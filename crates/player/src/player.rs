use crate::engine::GaplessPlaybackEngine;
use crate::media_controls::OsMediaControls;
use crate::output::CpalOutput;
use async_trait::async_trait;
use crossbeam_channel::{Receiver, Sender};
use ringbuf::traits::{Consumer, Split};
use ringbuf::{HeapCons, HeapRb};
use soulcrate_core::{
    AppEvent, AudioPlayer, CoreError, CoreResult, EventBus, PlayableTrack, PlaybackState,
    PlayerSnapshot, ReplayGainMode,
};
use souvlaki::MediaControlEvent;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

enum PlayerCommand {
    SetQueue {
        tracks: Vec<PlayableTrack>,
        start_index: usize,
    },
    Enqueue {
        tracks: Vec<PlayableTrack>,
        play_next: bool,
    },
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(u64),
    SetVolume(f32),
    SetMuted(bool),
    SetReplayGain(ReplayGainMode),
    Shutdown,
}

/// Native Rust audio player (`symphonia` + `cpal` + `ringbuf` + `souvlaki`).
pub struct NativeAudioPlayer {
    tx: Sender<PlayerCommand>,
    snapshot: Arc<RwLock<PlayerSnapshot>>,
    _worker: Option<std::thread::JoinHandle<()>>,
}

impl NativeAudioPlayer {
    /// Creates a player attached to the default CPAL audio device and OS media controls.
    #[must_use]
    pub fn new(bus: EventBus) -> Self {
        Self::spawn(bus, false)
    }

    /// Creates a headless player (drains ringbuf without requiring an OS audio device),
    /// ideal for daemon mode or deterministic integration tests.
    #[must_use]
    pub fn new_headless(bus: EventBus) -> Self {
        Self::spawn(bus, true)
    }

    fn spawn(bus: EventBus, headless: bool) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded::<PlayerCommand>();
        let initial = PlayerSnapshot {
            state: PlaybackState::Stopped,
            current_track: None,
            queue_index: 0,
            queue_len: 0,
            position_ms: 0,
            duration_ms: 0,
            volume: 1.0,
            muted: false,
            replay_gain_mode: ReplayGainMode::Off,
        };
        let snapshot = Arc::new(RwLock::new(initial));
        let snap_clone = Arc::clone(&snapshot);
        let os_tx = tx.clone();

        let handle = match std::thread::Builder::new()
            .name("soulcrate-audio".to_string())
            .spawn(move || {
                audio_worker_loop(&rx, &snap_clone, &bus, &os_tx, headless);
            }) {
            Ok(handle) => Some(handle),
            Err(e) => {
                tracing::error!(error = %e, "failed to spawn audio worker thread");
                None
            }
        };

        Self {
            tx,
            snapshot,
            _worker: handle,
        }
    }

    fn send(&self, cmd: PlayerCommand) -> CoreResult<()> {
        self.tx
            .send(cmd)
            .map_err(|_| CoreError::Audio("audio worker channel closed".to_string()))
    }
}

impl Drop for NativeAudioPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(PlayerCommand::Shutdown);
    }
}

/// Worker-side handle to the consumer end of the playback ringbuf.
///
/// ringbuf 0.4 only allows discarding buffered items from the consumer side
/// (`Consumer::clear`; there is no producer-side equivalent), but the
/// consumer lives in different places depending on the output mode.
pub(crate) enum ConsumerHandle {
    /// Headless / cpal-fallback mode: the worker owns the consumer, so both
    /// the tick drain and the flush run inline.
    Owned(HeapCons<f32>),
    /// cpal mode: the audio callback owns the consumer, so the worker can
    /// only REQUEST a flush through an atomic flag that the callback checks
    /// on every invocation (see `output::apply_flush_request`). Real-time
    /// safe: no locks, no allocations, no syscalls on the audio thread.
    Remote(Arc<AtomicBool>),
}

impl ConsumerHandle {
    /// Discards up to `max_samples` buffered samples so headless playback
    /// progresses; no-op in cpal mode, where the audio callback drains the
    /// ring itself.
    fn drain(&mut self, max_samples: u32) {
        if let Self::Owned(cons) = self {
            for _ in 0..max_samples {
                if cons.try_pop().is_none() {
                    break;
                }
            }
        }
    }

    /// Drops every buffered sample. Called ONLY on MANUAL
    /// seek/stop/next/previous; the natural gapless advance inside
    /// `GaplessPlaybackEngine::pump_into` must never flush, so track
    /// transitions stay seamless.
    fn flush(&mut self) {
        match self {
            Self::Owned(cons) => {
                cons.clear();
            }
            Self::Remote(flush_requested) => {
                flush_requested.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Applies a MANUAL seek (user-initiated seek/stop) and flushes the ringbuf
/// so audio buffered from the old position is discarded immediately instead
/// of keep playing for up to ~1 s (the ring capacity) after the jump.
///
/// The flush is routed through [`ConsumerHandle`]: inline `Consumer::clear`
/// when the worker owns the consumer (headless/fallback), atomic flush
/// request consumed by the audio callback when cpal owns it.
pub(crate) fn seek_and_flush(
    engine: &mut GaplessPlaybackEngine,
    consumer: &mut ConsumerHandle,
    position_ms: u64,
) -> CoreResult<()> {
    engine.seek(position_ms)?;
    consumer.flush();
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn audio_worker_loop(
    rx: &Receiver<PlayerCommand>,
    snapshot: &Arc<RwLock<PlayerSnapshot>>,
    bus: &EventBus,
    os_tx: &Sender<PlayerCommand>,
    headless: bool,
) {
    let rb = HeapRb::<f32>::new(44100 * 2);
    let (mut prod, cons) = rb.split();

    let (output_rate, _cpal_guard, mut consumer) = if headless {
        (44100_u32, None, ConsumerHandle::Owned(cons))
    } else {
        let flush_requested = Arc::new(AtomicBool::new(false));
        match CpalOutput::try_open(cons, Arc::clone(&flush_requested)) {
            Ok(out) => {
                let rate = out.sample_rate();
                // The audio callback owns the consumer from now on; flushes
                // are requested through the shared atomic flag.
                (rate, Some(out), ConsumerHandle::Remote(flush_requested))
            }
            Err(e) => {
                tracing::warn!(error = %e, "falling back to headless audio sink");
                // `cons` was consumed by the failed `try_open`: start a fresh ring.
                let rb2 = HeapRb::<f32>::new(44100 * 2);
                let (p2, c2) = rb2.split();
                prod = p2;
                (44100_u32, None, ConsumerHandle::Owned(c2))
            }
        }
    };

    let os_sender = os_tx.clone();
    let mut media_controls = if headless {
        OsMediaControls::disabled()
    } else {
        OsMediaControls::new_best_effort(move |ev| match ev {
            MediaControlEvent::Play => {
                let _ = os_sender.send(PlayerCommand::Play);
            }
            MediaControlEvent::Pause => {
                let _ = os_sender.send(PlayerCommand::Pause);
            }
            MediaControlEvent::Stop => {
                let _ = os_sender.send(PlayerCommand::Stop);
            }
            MediaControlEvent::Next => {
                let _ = os_sender.send(PlayerCommand::Next);
            }
            MediaControlEvent::Previous => {
                let _ = os_sender.send(PlayerCommand::Previous);
            }
            _ => {}
        })
    };

    let mut engine = GaplessPlaybackEngine::new(output_rate);
    let mut state = PlaybackState::Stopped;
    let mut volume = 1.0_f32;
    let mut muted = false;
    let mut rg_mode = ReplayGainMode::Off;
    let mut last_pos_emit = Instant::now();
    let mut last_emitted_track = None;

    loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                PlayerCommand::SetQueue {
                    tracks,
                    start_index,
                } => {
                    if let Err(e) = engine.set_queue(tracks, start_index) {
                        bus.publish(AppEvent::SystemError {
                            component: "player".to_string(),
                            message: e.to_string(),
                        });
                    } else {
                        last_emitted_track = engine.current_track().map(|t| t.track_id);
                        media_controls.update_metadata(engine.current_track());
                    }
                }
                PlayerCommand::Enqueue { tracks, play_next } => {
                    if let Err(e) = engine.enqueue(tracks, play_next) {
                        bus.publish(AppEvent::SystemError {
                            component: "player".to_string(),
                            message: e.to_string(),
                        });
                    } else {
                        media_controls.update_metadata(engine.current_track());
                        bus.publish(AppEvent::PlaybackStateChanged {
                            state,
                            current_track_id: engine.current_track().map(|t| t.track_id),
                        });
                    }
                }
                PlayerCommand::Play => {
                    state = PlaybackState::Playing;
                    last_emitted_track = engine.current_track().map(|t| t.track_id);
                    media_controls.update_playback(state);
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: engine.current_track().map(|t| t.track_id),
                    });
                }
                PlayerCommand::Pause => {
                    state = PlaybackState::Paused;
                    media_controls.update_playback(state);
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: engine.current_track().map(|t| t.track_id),
                    });
                }
                PlayerCommand::Stop => {
                    state = PlaybackState::Stopped;
                    last_emitted_track = None;
                    if let Err(e) = seek_and_flush(&mut engine, &mut consumer, 0) {
                        bus.publish(AppEvent::SystemError {
                            component: "player".to_string(),
                            message: format!("stop (rewind to 0ms): {e}"),
                        });
                    }
                    media_controls.update_playback(state);
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: None,
                    });
                }
                PlayerCommand::Next => {
                    if let Ok(advanced) = engine.next_track() {
                        // Manual skip: drop audio from the old track buffered
                        // in the ring so the new track is heard immediately.
                        consumer.flush();
                        if !advanced {
                            state = PlaybackState::Stopped;
                        }
                        last_emitted_track = engine.current_track().map(|t| t.track_id);
                        media_controls.update_metadata(engine.current_track());
                        bus.publish(AppEvent::PlaybackStateChanged {
                            state,
                            current_track_id: engine.current_track().map(|t| t.track_id),
                        });
                    }
                }
                PlayerCommand::Previous => {
                    if engine.previous_track().is_ok() {
                        // Manual skip: drop audio from the old track buffered
                        // in the ring so the new track is heard immediately.
                        consumer.flush();
                    }
                    last_emitted_track = engine.current_track().map(|t| t.track_id);
                    media_controls.update_metadata(engine.current_track());
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: engine.current_track().map(|t| t.track_id),
                    });
                }
                PlayerCommand::Seek(ms) => {
                    if let Err(e) = seek_and_flush(&mut engine, &mut consumer, ms) {
                        bus.publish(AppEvent::SystemError {
                            component: "player".to_string(),
                            message: format!("seek to {ms}ms: {e}"),
                        });
                    }
                }
                PlayerCommand::SetVolume(v) => {
                    volume = v.clamp(0.0, 1.0);
                    engine.set_volume(volume);
                    bus.publish(AppEvent::VolumeChanged { volume, muted });
                }
                PlayerCommand::SetMuted(m) => {
                    muted = m;
                    engine.set_muted(muted);
                    bus.publish(AppEvent::VolumeChanged { volume, muted });
                }
                PlayerCommand::SetReplayGain(mode) => {
                    rg_mode = mode;
                    engine.set_replay_gain_mode(mode);
                }
                PlayerCommand::Shutdown => return,
            }
        }

        if state == PlaybackState::Playing {
            match engine.pump_into(&mut prod) {
                Ok(true) => {
                    state = PlaybackState::Stopped;
                    last_emitted_track = None;
                    media_controls.update_playback(state);
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: None,
                    });
                }
                Ok(false) => {}
                Err(e) => {
                    state = PlaybackState::Stopped;
                    bus.publish(AppEvent::SystemError {
                        component: "player".to_string(),
                        message: e.to_string(),
                    });
                }
            }

            // Headless playback progresses by draining ~10 ms of stereo
            // samples per tick; in cpal mode the audio callback drains the
            // ring and this is a no-op.
            consumer.drain((output_rate / 100) * 2);

            let current_id = engine.current_track().map(|t| t.track_id);
            if current_id.is_some() && current_id != last_emitted_track {
                last_emitted_track = current_id;
                media_controls.update_metadata(engine.current_track());
                bus.publish(AppEvent::PlaybackStateChanged {
                    state,
                    current_track_id: current_id,
                });
            }

            if last_pos_emit.elapsed() >= Duration::from_millis(250) {
                last_pos_emit = Instant::now();
                if let Some(track) = engine.current_track() {
                    bus.publish(AppEvent::PlaybackPosition {
                        track_id: track.track_id,
                        position_ms: engine.position_ms(),
                        duration_ms: engine.duration_ms(),
                    });
                }
            }
        }

        if let Ok(mut guard) = snapshot.write() {
            *guard = PlayerSnapshot {
                state,
                current_track: engine.current_track().cloned(),
                queue_index: engine.queue_index(),
                queue_len: engine.queue_len(),
                position_ms: engine.position_ms(),
                duration_ms: engine.duration_ms(),
                volume,
                muted,
                replay_gain_mode: rg_mode,
            };
        }

        std::thread::sleep(Duration::from_millis(10));
    }
}

#[async_trait]
impl AudioPlayer for NativeAudioPlayer {
    async fn set_queue(&self, tracks: Vec<PlayableTrack>, start_index: usize) -> CoreResult<()> {
        self.send(PlayerCommand::SetQueue {
            tracks,
            start_index,
        })
    }

    async fn enqueue(&self, tracks: Vec<PlayableTrack>, play_next: bool) -> CoreResult<()> {
        self.send(PlayerCommand::Enqueue { tracks, play_next })
    }

    async fn play(&self) -> CoreResult<()> {
        self.send(PlayerCommand::Play)
    }

    async fn pause(&self) -> CoreResult<()> {
        self.send(PlayerCommand::Pause)
    }

    async fn stop(&self) -> CoreResult<()> {
        self.send(PlayerCommand::Stop)
    }

    async fn next(&self) -> CoreResult<()> {
        self.send(PlayerCommand::Next)
    }

    async fn previous(&self) -> CoreResult<()> {
        self.send(PlayerCommand::Previous)
    }

    async fn seek(&self, position_ms: u64) -> CoreResult<()> {
        self.send(PlayerCommand::Seek(position_ms))
    }

    async fn set_volume(&self, volume: f32) -> CoreResult<()> {
        self.send(PlayerCommand::SetVolume(volume))
    }

    async fn set_muted(&self, muted: bool) -> CoreResult<()> {
        self.send(PlayerCommand::SetMuted(muted))
    }

    async fn set_replay_gain_mode(&self, mode: ReplayGainMode) -> CoreResult<()> {
        self.send(PlayerCommand::SetReplayGain(mode))
    }

    fn snapshot(&self) -> PlayerSnapshot {
        self.snapshot.read().map_or_else(
            |_| PlayerSnapshot {
                state: PlaybackState::Stopped,
                current_track: None,
                queue_index: 0,
                queue_len: 0,
                position_ms: 0,
                duration_ms: 0,
                volume: 1.0,
                muted: false,
                replay_gain_mode: ReplayGainMode::Off,
            },
            |g| g.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringbuf::traits::{Observer, Producer};
    use soulcrate_core::ReplayGainInfo;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn sample_track(title: &str) -> PlayableTrack {
        PlayableTrack {
            track_id: Uuid::new_v4(),
            file_path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("fixtures")
                .join("sample.flac"),
            title: title.to_string(),
            artist: "Test".to_string(),
            album: "Album".to_string(),
            duration_ms: 1000,
            replay_gain: ReplayGainInfo::default(),
        }
    }

    /// Regression for the unflushed ringbuf on manual seeks: `engine.seek()`
    /// moved the decoder and cleared `pending_samples`, but the ~1 s ringbuf
    /// kept audio from the OLD position, so up to ~1 s of stale audio played
    /// after the jump (same defect on Stop and manual Next/Previous). The
    /// worker now goes through `seek_and_flush`, exercised here: against the
    /// old seek-only path the ring would still hold ~88200 stale samples.
    #[test]
    fn manual_seek_flushes_stale_audio_from_ringbuf() {
        let rb = HeapRb::<f32>::new(44100 * 2); // same capacity as the worker
        let (mut prod, cons) = rb.split();
        let mut consumer = ConsumerHandle::Owned(cons);
        let mut engine = GaplessPlaybackEngine::new(44100);
        if let Err(e) = engine.set_queue(vec![sample_track("One"), sample_track("Two")], 0) {
            panic!("set_queue failed: {e}");
        }

        // Fill the ring with audio from the old position.
        if let Err(e) = engine.pump_into(&mut prod) {
            panic!("pump_into failed: {e}");
        }
        assert!(
            prod.occupied_len() > 0,
            "precondition: the ring must hold audio from the old position"
        );

        // Same flush+seek path the worker uses for the Seek and Stop commands.
        if let Err(e) = seek_and_flush(&mut engine, &mut consumer, 500) {
            panic!("seek_and_flush failed: {e}");
        }

        assert_eq!(
            prod.occupied_len(),
            0,
            "a manual seek must leave the ringbuf empty"
        );
        assert!(
            engine.position_ms() >= 450,
            "the engine must jump to the seek target, got {} ms",
            engine.position_ms()
        );
    }

    /// Regression for the cpal-mode flush path: when the audio callback owns
    /// the consumer, the worker requests the flush through the atomic flag
    /// and the callback (simulated here via `output::apply_flush_request`)
    /// empties the ring on its next invocation — and ONLY when a flush was
    /// requested, so natural gapless playback (which never raises the flag)
    /// stays intact.
    #[test]
    fn remote_flush_flag_empties_ring_via_callback_gate() {
        let rb = HeapRb::<f32>::new(4096);
        let (mut prod, mut cons) = rb.split();
        let staged: Vec<f32> = (0..2048_u16).map(|i| f32::from(i) * 0.001).collect();
        assert_eq!(prod.push_slice(&staged), 2048);
        assert_eq!(cons.occupied_len(), 2048);

        let flush_requested = Arc::new(AtomicBool::new(false));
        let mut consumer = ConsumerHandle::Remote(Arc::clone(&flush_requested));

        // Normal callback tick without a request: audio is untouched.
        assert_eq!(
            crate::output::apply_flush_request(&mut cons, &flush_requested),
            0
        );
        assert_eq!(cons.occupied_len(), 2048);

        // Manual seek/stop/skip in cpal mode raises the flag...
        consumer.flush();
        assert!(flush_requested.load(Ordering::Relaxed));

        // ...and the next callback invocation empties the ring once.
        assert_eq!(
            crate::output::apply_flush_request(&mut cons, &flush_requested),
            2048
        );
        assert_eq!(cons.occupied_len(), 0);
        assert!(
            !flush_requested.load(Ordering::Relaxed),
            "the callback must consume the flush request"
        );
    }

    /// Regression for the environment-dependent CI failure: `new_headless`
    /// used to build souvlaki media controls (dbus connection) even in
    /// headless mode, which could block the worker thread on runners without
    /// a session bus. Commands piled up in the unbounded channel — so
    /// `set_volume` "succeeded" — but the shared snapshot never updated.
    /// Headless mode must not touch dbus and volume changes must converge
    /// without an audio device.
    #[tokio::test]
    async fn headless_set_volume_converges_without_audio_or_dbus() {
        let player = NativeAudioPlayer::new_headless(EventBus::new(32));
        if let Err(e) = player.set_volume(0.5).await {
            panic!("set_volume failed: {e}");
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut snap = player.snapshot();
        while (snap.volume - 0.5).abs() >= 1e-4 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
            snap = player.snapshot();
        }
        assert!(
            (snap.volume - 0.5).abs() < 1e-4,
            "headless set_volume(0.5) never reached the snapshot within 2 s (volume = {})",
            snap.volume
        );
    }
}
