use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleRate, Stream, StreamConfig};
use ringbuf::HeapCons;
use ringbuf::traits::Consumer;
use soulcrate_core::{CoreError, CoreResult};

/// CPAL audio output stream draining an SPSC `ringbuf::HeapCons<f32>`.
pub struct CpalOutput {
    _stream: Stream,
    sample_rate: u32,
}

impl CpalOutput {
    pub fn try_open(mut cons: HeapCons<f32>) -> CoreResult<Self> {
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
