use crate::decoder::SymphoniaDecoder;
use crate::dsp::{apply_gain_and_volume, compute_replay_gain_linear};
use crate::resampler::LinearResampler;
use ringbuf::HeapProd;
use ringbuf::traits::{Observer, Producer};
use soulcrate_core::{CoreResult, PlayableTrack, ReplayGainMode};
use std::collections::VecDeque;

/// Gapless playback engine decoding tracks into a lock-free `ringbuf::HeapProd<f32>`.
pub struct GaplessPlaybackEngine {
    output_sample_rate: u32,
    queue: Vec<PlayableTrack>,
    queue_index: usize,
    current: Option<SymphoniaDecoder>,
    next_preopened: Option<(usize, SymphoniaDecoder)>,
    pending_samples: VecDeque<f32>,
    decode_scratch: Vec<f32>,
    resample_scratch: Vec<f32>,
    resampler: LinearResampler,
    volume: f32,
    muted: bool,
    replay_gain_mode: ReplayGainMode,
}

impl GaplessPlaybackEngine {
    #[must_use]
    pub fn new(output_sample_rate: u32) -> Self {
        Self {
            output_sample_rate: if output_sample_rate == 0 {
                44100
            } else {
                output_sample_rate
            },
            queue: Vec::new(),
            queue_index: 0,
            current: None,
            next_preopened: None,
            pending_samples: VecDeque::with_capacity(8192),
            decode_scratch: Vec::with_capacity(4096),
            resample_scratch: Vec::with_capacity(4096),
            resampler: LinearResampler::new(44100, output_sample_rate),
            volume: 1.0,
            muted: false,
            replay_gain_mode: ReplayGainMode::Off,
        }
    }

    pub fn set_queue(&mut self, tracks: Vec<PlayableTrack>, start_index: usize) -> CoreResult<()> {
        self.queue = tracks;
        self.pending_samples.clear();
        self.current = None;
        self.next_preopened = None;

        if self.queue.is_empty() {
            self.queue_index = 0;
            return Ok(());
        }

        self.queue_index = start_index.min(self.queue.len() - 1);
        self.open_current()?;
        self.preopen_next();
        Ok(())
    }

    /// Appends tracks to the queue (`play_next == false`) or inserts them right
    /// after the current track (`play_next == true`).
    pub fn enqueue(&mut self, tracks: Vec<PlayableTrack>, play_next: bool) -> CoreResult<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        if self.queue.is_empty() {
            return self.set_queue(tracks, 0);
        }
        let old_len = self.queue.len();
        if play_next {
            let insert_at = (self.queue_index + 1).min(old_len);
            self.queue.splice(insert_at..insert_at, tracks);
        } else {
            self.queue.extend(tracks);
        }
        self.next_preopened = None;
        // Only reposition/prime the decoder when a track is already loaded. If the queue
        // was restored without a playable current track (e.g. missing files), keep the
        // current index stable so "play next" inserts right after it.
        if self.current.is_some() {
            self.preopen_next();
        }
        Ok(())
    }

    fn open_current(&mut self) -> CoreResult<()> {
        if let Some(track) = self.queue.get(self.queue_index) {
            let dec = SymphoniaDecoder::open(&track.file_path)?;
            self.resampler
                .set_rates(dec.sample_rate(), self.output_sample_rate);
            self.current = Some(dec);
        }
        Ok(())
    }

    fn preopen_next(&mut self) {
        let next_idx = self.queue_index + 1;
        if let Some(track) = self.queue.get(next_idx)
            && let Ok(dec) = SymphoniaDecoder::open(&track.file_path)
        {
            self.next_preopened = Some((next_idx, dec));
        }
    }

    #[must_use]
    pub const fn queue_index(&self) -> usize {
        self.queue_index
    }

    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn current_track(&self) -> Option<&PlayableTrack> {
        self.queue.get(self.queue_index)
    }

    #[must_use]
    pub fn position_ms(&self) -> u64 {
        self.current
            .as_ref()
            .map_or(0, SymphoniaDecoder::position_ms)
    }

    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        self.current
            .as_ref()
            .map(SymphoniaDecoder::duration_ms)
            .filter(|&d| d > 0)
            .or_else(|| self.current_track().map(|t| t.duration_ms))
            .unwrap_or(0)
    }

    pub fn seek(&mut self, position_ms: u64) -> CoreResult<()> {
        self.pending_samples.clear();
        if let Some(dec) = self.current.as_mut() {
            dec.seek(position_ms)?;
        }
        Ok(())
    }

    pub fn next_track(&mut self) -> CoreResult<bool> {
        if self.queue_index + 1 >= self.queue.len() {
            self.current = None;
            self.pending_samples.clear();
            return Ok(false);
        }
        self.advance_to_next()?;
        Ok(true)
    }

    pub fn previous_track(&mut self) -> CoreResult<()> {
        if self.queue.is_empty() {
            return Ok(());
        }
        self.pending_samples.clear();
        self.next_preopened = None;
        self.queue_index = self.queue_index.saturating_sub(1);
        self.open_current()?;
        self.preopen_next();
        Ok(())
    }

    pub const fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub const fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub const fn set_replay_gain_mode(&mut self, mode: ReplayGainMode) {
        self.replay_gain_mode = mode;
    }

    fn advance_to_next(&mut self) -> CoreResult<bool> {
        let next_idx = self.queue_index + 1;
        if next_idx >= self.queue.len() {
            self.current = None;
            self.next_preopened = None;
            return Ok(false);
        }
        self.queue_index = next_idx;
        if let Some((idx, dec)) = self.next_preopened.take()
            && idx == next_idx
        {
            self.resampler
                .set_rates(dec.sample_rate(), self.output_sample_rate);
            self.current = Some(dec);
        } else {
            self.open_current()?;
        }
        self.preopen_next();
        Ok(true)
    }

    /// Pumps decoded audio into `prod` until `prod` is full or the queue ends.
    /// Returns `Ok(true)` when the entire queue has finished playing.
    pub fn pump_into(&mut self, prod: &mut HeapProd<f32>) -> CoreResult<bool> {
        while prod.vacant_len() > 0 {
            if let Some(sample) = self.pending_samples.pop_front() {
                if prod.try_push(sample).is_err() {
                    self.pending_samples.push_front(sample);
                    break;
                }
                continue;
            }

            let Some(dec) = self.current.as_mut() else {
                return Ok(true);
            };

            let read = dec.decode_next_packet(&mut self.decode_scratch)?;
            if read == 0 {
                if !self.advance_to_next()? {
                    return Ok(true);
                }
                continue;
            }

            self.resampler
                .process(&self.decode_scratch, &mut self.resample_scratch);

            let rg_linear = self.current_track().map_or(1.0, |t| {
                compute_replay_gain_linear(&t.replay_gain, self.replay_gain_mode, 0.0)
            });
            apply_gain_and_volume(
                &mut self.resample_scratch,
                rg_linear,
                self.volume,
                self.muted,
            );

            self.pending_samples
                .extend(self.resample_scratch.iter().copied());
        }
        Ok(false)
    }
}
