use soulcrate_core::{ReplayGainInfo, ReplayGainMode};

/// Computes linear `ReplayGain` multiplier with peak limiting to prevent clipping.
#[must_use]
pub fn compute_replay_gain_linear(
    rg: &ReplayGainInfo,
    mode: ReplayGainMode,
    preamp_db: f32,
) -> f32 {
    let (gain_db, peak) = match mode {
        ReplayGainMode::Off => return 1.0,
        ReplayGainMode::Track => (rg.track_gain_db, rg.track_peak),
        ReplayGainMode::Album => (
            rg.album_gain_db.or(rg.track_gain_db),
            rg.album_peak.or(rg.track_peak),
        ),
    };

    let Some(db) = gain_db else {
        return 1.0;
    };

    let linear = 10.0_f32.powf((db + preamp_db) / 20.0);
    if let Some(p) = peak
        && p > 0.0
        && linear * p > 1.0
    {
        return 1.0 / p;
    }
    linear
}

/// Applies `ReplayGain` and master volume in-place to interleaved PCM samples.
pub fn apply_gain_and_volume(samples: &mut [f32], rg_linear: f32, volume: f32, muted: bool) {
    let effective = if muted {
        0.0
    } else {
        rg_linear * volume.clamp(0.0, 1.0)
    };
    if (effective - 1.0).abs() < 1e-6 {
        return;
    }
    for s in samples {
        *s = (*s * effective).clamp(-1.0, 1.0);
    }
}
