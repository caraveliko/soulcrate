use soulcrate_core::{PlayableTrack, PlaybackState};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};

/// Best-effort OS media controls integration (MPRIS2 on Linux / SMTC on Windows).
pub struct OsMediaControls {
    controls: Option<MediaControls>,
}

impl OsMediaControls {
    #[must_use]
    pub fn new_best_effort<F>(on_event: F) -> Self
    where
        F: Fn(MediaControlEvent) + Send + 'static,
    {
        let config = PlatformConfig {
            dbus_name: "soulcrate",
            display_name: "SoulCrate",
            hwnd: None,
        };

        let controls = match MediaControls::new(config) {
            Ok(mut mc) => {
                if let Err(e) = mc.attach(on_event) {
                    tracing::debug!(error = ?e, "souvlaki attach skipped");
                    None
                } else {
                    Some(mc)
                }
            }
            Err(e) => {
                tracing::debug!(error = ?e, "souvlaki unavailable in current environment");
                None
            }
        };

        Self { controls }
    }

    /// Disabled media controls: never touches souvlaki/dbus.
    ///
    /// For headless/daemon/test mode, where OS media-key integration is not
    /// wanted and a session bus may not even exist (connecting to dbus can
    /// block or fail on CI runners without `DBUS_SESSION_BUS_ADDRESS`).
    #[must_use]
    pub fn disabled() -> Self {
        Self { controls: None }
    }

    pub fn update_metadata(&mut self, track: Option<&PlayableTrack>) {
        let Some(mc) = self.controls.as_mut() else {
            return;
        };
        if let Some(t) = track {
            let _ = mc.set_metadata(MediaMetadata {
                title: Some(&t.title),
                artist: Some(&t.artist),
                album: Some(&t.album),
                duration: Some(std::time::Duration::from_millis(t.duration_ms)),
                cover_url: None,
            });
        }
    }

    pub fn update_playback(&mut self, state: PlaybackState) {
        let Some(mc) = self.controls.as_mut() else {
            return;
        };
        let playback = match state {
            PlaybackState::Stopped => MediaPlayback::Stopped,
            PlaybackState::Playing => MediaPlayback::Playing { progress: None },
            PlaybackState::Paused => MediaPlayback::Paused { progress: None },
        };
        let _ = mc.set_playback(playback);
    }
}
