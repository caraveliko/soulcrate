use crate::engine::GaplessPlaybackEngine;
use crate::media_controls::OsMediaControls;
use crate::output::CpalOutput;
use async_trait::async_trait;
use crossbeam_channel::{Receiver, Sender};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Split};
use soulcrate_core::{
    AppEvent, AudioPlayer, CoreError, CoreResult, EventBus, PlayableTrack, PlaybackState,
    PlayerSnapshot, ReplayGainMode,
};
use souvlaki::MediaControlEvent;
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

        let handle = std::thread::Builder::new()
            .name("soulcrate-audio".to_string())
            .spawn(move || {
                audio_worker_loop(&rx, &snap_clone, &bus, &os_tx, headless);
            })
            .ok();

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

#[allow(clippy::too_many_lines)]
fn audio_worker_loop(
    rx: &Receiver<PlayerCommand>,
    snapshot: &Arc<RwLock<PlayerSnapshot>>,
    bus: &EventBus,
    os_tx: &Sender<PlayerCommand>,
    headless: bool,
) {
    let rb = HeapRb::<f32>::new(44100 * 2);
    let (mut prod, mut headless_cons) = rb.split();

    let (output_rate, _cpal_guard, is_headless) = if headless {
        (44100_u32, None, true)
    } else {
        match CpalOutput::try_open(headless_cons) {
            Ok(out) => {
                let rate = out.sample_rate();
                // Create a dummy consumer placeholder when CPAL owns the real one
                let dummy_rb = HeapRb::<f32>::new(8);
                let (_, dummy_cons) = dummy_rb.split();
                headless_cons = dummy_cons;
                (rate, Some(out), false)
            }
            Err(e) => {
                tracing::warn!(error = %e, "falling back to headless audio sink");
                let rb2 = HeapRb::<f32>::new(44100 * 2);
                let (p2, c2) = rb2.split();
                prod = p2;
                headless_cons = c2;
                (44100_u32, None, true)
            }
        }
    };

    let os_sender = os_tx.clone();
    let mut media_controls = if headless {
        OsMediaControls::new_best_effort(|_| {})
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
                    let _ = engine.seek(0);
                    media_controls.update_playback(state);
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: None,
                    });
                }
                PlayerCommand::Next => {
                    if let Ok(advanced) = engine.next_track() {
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
                    let _ = engine.previous_track();
                    last_emitted_track = engine.current_track().map(|t| t.track_id);
                    media_controls.update_metadata(engine.current_track());
                    bus.publish(AppEvent::PlaybackStateChanged {
                        state,
                        current_track_id: engine.current_track().map(|t| t.track_id),
                    });
                }
                PlayerCommand::Seek(ms) => {
                    let _ = engine.seek(ms);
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

            if is_headless {
                // Drain ~10ms of stereo samples per tick so headless playback progresses
                for _ in 0..(output_rate / 100) * 2 {
                    if headless_cons.try_pop().is_none() {
                        break;
                    }
                }
            }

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
