/// Lightweight linear-interpolation resampler for interleaved stereo `f32` PCM.
#[derive(Debug, Clone)]
pub struct LinearResampler {
    src_rate: u32,
    dst_rate: u32,
    frac_pos: f64,
    prev_l: f32,
    prev_r: f32,
    has_prev: bool,
}

impl LinearResampler {
    #[must_use]
    pub const fn new(src_rate: u32, dst_rate: u32) -> Self {
        Self {
            src_rate: if src_rate == 0 { 44100 } else { src_rate },
            dst_rate: if dst_rate == 0 { 44100 } else { dst_rate },
            frac_pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            has_prev: false,
        }
    }

    pub fn set_rates(&mut self, src_rate: u32, dst_rate: u32) {
        if self.src_rate != src_rate || self.dst_rate != dst_rate {
            self.src_rate = src_rate.max(1);
            self.dst_rate = dst_rate.max(1);
            self.frac_pos = 0.0;
            self.has_prev = false;
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.clear();
        if self.src_rate == self.dst_rate {
            output.extend_from_slice(input);
            return;
        }

        let frames = input.len() / 2;
        if frames == 0 {
            return;
        }

        let step = f64::from(self.src_rate) / f64::from(self.dst_rate);
        if !self.has_prev {
            self.prev_l = input[0];
            self.prev_r = input[1];
            self.has_prev = true;
        }

        let estimated = ((frames as f64) / step).ceil() as usize + 4;
        output.reserve(estimated * 2);

        while self.frac_pos < frames as f64 {
            let idx = self.frac_pos.floor() as usize;
            let frac = (self.frac_pos - idx as f64) as f32;

            let (l0, r0) = if idx == 0 {
                (self.prev_l, self.prev_r)
            } else {
                (input[(idx - 1) * 2], input[(idx - 1) * 2 + 1])
            };
            let (l1, r1) = (input[idx * 2], input[idx * 2 + 1]);

            output.push(l0 + (l1 - l0) * frac);
            output.push(r0 + (r1 - r0) * frac);
            self.frac_pos += step;
        }

        self.frac_pos -= frames as f64;
        self.prev_l = input[(frames - 1) * 2];
        self.prev_r = input[(frames - 1) * 2 + 1];
    }
}
