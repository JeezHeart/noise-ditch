use std::f32::consts::PI;

/// Lightweight, zero-dependency streaming sample-rate converter.
///
/// - When `in_rate == out_rate`, acts as a zero-overhead passthrough.
/// - Otherwise uses 4-point Catmull-Rom cubic interpolation with optional
///   2nd-order Butterworth low-pass anti-aliasing when downsampling, or
///   post-filtering when upsampling from narrow/wideband (e.g. 16 kHz -> 48 kHz
///   on Jabra Evolve 20 MS endpoints).
pub struct StreamingResampler {
    in_rate: u32,
    out_rate: u32,
    ratio: f64, // input samples advanced per output sample
    frac_pos: f64,
    history: [f32; 4], // [x[n-2], x[n-1], x[n], x[n+1]]
    primed: usize,
    pre_lpf: Option<(BiquadLowPass, BiquadLowPass)>,
    post_lpf: Option<(BiquadLowPass, BiquadLowPass)>,
}

impl StreamingResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        assert!(in_rate > 0 && out_rate > 0, "Sample rates must be > 0");
        let ratio = (in_rate as f64) / (out_rate as f64);

        // 4th-order cascaded Butterworth LPF (-24 dB/oct) eliminates high-frequency
        // imaging buzz when upsampling 8 kHz / 16 kHz headsets to 48 kHz for RNNoise.
        let pre_lpf = if out_rate < in_rate {
            let cutoff = (out_rate as f32) * 0.42;
            Some((
                BiquadLowPass::new(cutoff, in_rate as f32),
                BiquadLowPass::new(cutoff, in_rate as f32),
            ))
        } else {
            None
        };
        let post_lpf = if out_rate > in_rate {
            let cutoff = (in_rate as f32) * 0.42;
            Some((
                BiquadLowPass::new(cutoff, out_rate as f32),
                BiquadLowPass::new(cutoff, out_rate as f32),
            ))
        } else {
            None
        };

        Self {
            in_rate,
            out_rate,
            ratio,
            frac_pos: 0.0,
            history: [0.0; 4],
            primed: 0,
            pre_lpf,
            post_lpf,
        }
    }

    pub fn is_passthrough(&self) -> bool {
        self.in_rate == self.out_rate
    }

    /// Push input mono samples and append resampled output mono samples to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.is_passthrough() {
            out.extend_from_slice(input);
            return;
        }

        for &raw in input {
            let sample = match &mut self.pre_lpf {
                Some((lpf1, lpf2)) => lpf2.process(lpf1.process(raw)),
                None => raw,
            };

            self.history[0] = self.history[1];
            self.history[1] = self.history[2];
            self.history[2] = self.history[3];
            self.history[3] = sample;

            if self.primed < 3 {
                self.primed += 1;
                continue;
            }

            while self.frac_pos < 1.0 {
                let y = catmull_rom(
                    self.history[0],
                    self.history[1],
                    self.history[2],
                    self.history[3],
                    self.frac_pos as f32,
                );
                let filtered = match &mut self.post_lpf {
                    Some((lpf1, lpf2)) => lpf2.process(lpf1.process(y)),
                    None => y,
                };
                out.push(filtered);
                self.frac_pos += self.ratio;
            }
            self.frac_pos -= 1.0;
        }
    }
}

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

struct BiquadLowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl BiquadLowPass {
    fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let clamped = cutoff_hz.clamp(20.0, sample_rate * 0.48);
        let w0 = 2.0 * PI * clamped / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = std::f32::consts::FRAC_1_SQRT_2; // Butterworth Q = 0.7071
        let alpha = sin_w0 / (2.0 * q);

        let a0 = 1.0 + alpha;
        let b0 = ((1.0 - cos_w0) * 0.5) / a0;
        let b1 = (1.0 - cos_w0) / a0;
        let b2 = ((1.0 - cos_w0) * 0.5) / a0;
        let a1 = (-2.0 * cos_w0) / a0;
        let a2 = (1.0 - alpha) / a0;

        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_is_exact() {
        let mut r = StreamingResampler::new(48_000, 48_000);
        let input = vec![0.1, -0.2, 0.3, 0.4];
        let mut out = Vec::new();
        r.process(&input, &mut out);
        assert_eq!(input, out);
    }

    #[test]
    fn upsample_16k_to_48k_preserves_length_and_tone() {
        let mut r = StreamingResampler::new(16_000, 48_000);
        let n_in = 1600; // 100 ms at 16 kHz
        let freq = 1000.0f32;
        let input: Vec<f32> = (0..n_in)
            .map(|i| (2.0 * PI * freq * (i as f32) / 16_000.0).sin() * 0.5)
            .collect();
        let mut out = Vec::new();
        r.process(&input, &mut out);

        // Expect ~4800 samples (minus priming latency of ~9 samples)
        assert!((out.len() as i32 - 4800).abs() < 20, "got {} samples", out.len());

        // Check steady-state RMS in the second half matches 0.5 / sqrt(2) ~= 0.353
        let tail = &out[out.len() / 2..];
        let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(
            (rms - 0.353).abs() < 0.04,
            "expected rms ~0.353, got {rms}"
        );
    }

    #[test]
    fn downsample_48k_to_44k1_preserves_rate() {
        let mut r = StreamingResampler::new(48_000, 44_100);
        let input = vec![0.25f32; 4800]; // 100 ms DC
        let mut out = Vec::new();
        r.process(&input, &mut out);
        assert!((out.len() as i32 - 4410).abs() < 20, "got {} samples", out.len());
        let tail_avg = out[out.len() / 2..].iter().sum::<f32>() / (out.len() - out.len() / 2) as f32;
        assert!((tail_avg - 0.25).abs() < 0.01, "expected DC ~0.25, got {tail_avg}");
    }
}
