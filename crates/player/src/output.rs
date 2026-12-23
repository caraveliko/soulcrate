use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleRate, Stream, StreamConfig};
use ringbuf::HeapCons;
use ringbuf::traits::Consumer;
use soulcrate_core::{CoreError, CoreResult};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// CPAL audio output stream draining an SPSC `ringbuf::HeapCons<f32>`.
pub struct CpalOutput {
    _stream: Stream,
    sample_rate: u32,
}

/// Real-time-safe flush gate executed at the start of every audio callback
/// invocation. When the worker has requested a flush (MANUAL seek/stop/skip),
/// all buffered audio is discarded in one shot and the request is consumed.
///
/// Costs a single relaxed atomic swap on the common path; `Consumer::clear`
/// itself is lock-free index arithmetic (ringbuf 0.4 only allows discarding
/// buffered items from the consumer side). No locks, no allocations, no
/// syscalls: safe to run on the audio thread.
///
/// Natural gapless advancement never raises the flag, so audio buffered
/// across track boundaries is left untouched. Returns the number of
/// discarded samples.
pub(crate) fn apply_flush_request(cons: &mut HeapCons<f32>, flush_requested: &AtomicBool) -> usize {
    if flush_requested.swap(false, Ordering::Relaxed) {
        cons.clear()
    } else {
        0
    }
}

impl CpalOutput {
    pub fn try_open(mut cons: HeapCons<f32>, flush_requested: Arc<AtomicBool>) -> CoreResult<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| CoreError::Audio("no default audio output device".to_string()))?;

        let default_config = device
            .default_output_config()
            .map_err(|e| CoreError::Audio(format!("default output config: {e}")))?;

        let sample_rate = default_config.sample_rate().0;
        let channels = default_config.channels().max(2);
        let config = StreamConfig {
            channels,
            sample_rate: SampleRate(sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };

        let ch_count = usize::from(channels);
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    // Manual seek/stop/skip: drop stale buffered audio first.
                    apply_flush_request(&mut cons, &flush_requested);
                    for frame in data.chunks_exact_mut(ch_count) {
                        let l = cons.try_pop().unwrap_or(0.0);
                        let r = cons.try_pop().unwrap_or(0.0);
                        frame[0] = l;
                        frame[1] = r;
                        for extra in frame.iter_mut().skip(2) {
                            *extra = 0.0;
                        }
                    }
                },
                move |err| {
                    tracing::warn!(error = %err, "cpal output stream error");
                },
                None,
            )
            .map_err(|e| CoreError::Audio(format!("build output stream: {e}")))?;

        stream
            .play()
            .map_err(|e| CoreError::Audio(format!("start output stream: {e}")))?;

        Ok(Self {
            _stream: stream,
            sample_rate,
        })
    }

    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringbuf::HeapRb;
    use ringbuf::traits::{Observer, Producer, Split};

    /// Unit test for the cpal-mode flush path: the audio callback owns the
    /// consumer, so the worker can only REQUEST a flush through the atomic
    /// flag. `apply_flush_request` is exactly what the callback runs on every
    /// invocation: with the flag set it must empty a full ring in one shot
    /// (and consume the request); with the flag clear it must leave the ring
    /// untouched so natural gapless playback continues.
    #[test]
    fn apply_flush_request_empties_ring_only_when_flagged() {
        let rb = HeapRb::<f32>::new(1024);
        let (mut prod, mut cons) = rb.split();
        let staged: Vec<f32> = (0..512_u16).map(|i| f32::from(i) * 0.001).collect();
        assert_eq!(prod.push_slice(&staged), 512);
        assert_eq!(cons.occupied_len(), 512);

        // Flag clear (normal gapless ticking): buffered audio is not touched.
        let flush_requested = AtomicBool::new(false);
        assert_eq!(apply_flush_request(&mut cons, &flush_requested), 0);
        assert_eq!(cons.occupied_len(), 512);

        // Flag set (manual seek/stop/skip): one callback invocation empties
        // the ring and consumes the request.
        flush_requested.store(true, Ordering::Relaxed);
        assert_eq!(apply_flush_request(&mut cons, &flush_requested), 512);
        assert_eq!(cons.occupied_len(), 0);
        assert!(
            !flush_requested.load(Ordering::Relaxed),
            "the callback must consume the flush request"
        );

        // Without a new request, freshly buffered audio stays intact.
        assert_eq!(prod.push_slice(&staged[..256]), 256);
        assert_eq!(apply_flush_request(&mut cons, &flush_requested), 0);
        assert_eq!(cons.occupied_len(), 256);
    }
}
