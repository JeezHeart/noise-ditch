use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use nnnoiseless::DenoiseState;

use crate::config::{DspConfig, FRAME_SIZE, INTERNAL_SAMPLE_RATE};

const RNNOISE_SCALE: f32 = 32768.0;
const INV_RNNOISE_SCALE: f32 = 1.0 / 32768.0;
const EPSILON: f32 = 1e-10;
const _: () = assert!(FRAME_SIZE == DenoiseState::FRAME_SIZE);

/// Lock-free atomic control block allowing the System Tray UI to update DSP
/// parameters on the fly with zero locks and zero audio stream restarts.
pub struct LiveDspControl {
    bypass: AtomicBool,
    gate_enabled: AtomicBool,
    strength_bits: AtomicU32,
    gate_open_db_bits: AtomicU32,
    gate_floor_db_bits: AtomicU32,
    hysteresis_db: f32,
}

impl LiveDspControl {
    pub fn from_config(cfg: &DspConfig) -> Self {
        Self {
            bypass: AtomicBool::new(cfg.bypass),
            gate_enabled: AtomicBool::new(cfg.gate_enabled),
            strength_bits: AtomicU32::new(cfg.suppression_strength.to_bits()),
            gate_open_db_bits: AtomicU32::new(cfg.gate_open_db.to_bits()),
            gate_floor_db_bits: AtomicU32::new(cfg.gate_floor_db.to_bits()),
            hysteresis_db: cfg.gate_hysteresis_db.abs(),
        }
    }

    pub fn is_bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }

    pub fn set_bypass(&self, bypass: bool) {
        self.bypass.store(bypass, Ordering::Relaxed);
    }

    pub fn is_gate_enabled(&self) -> bool {
        self.gate_enabled.load(Ordering::Relaxed)
    }

    pub fn set_gate_enabled(&self, enabled: bool) {
        self.gate_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn strength(&self) -> f32 {
        f32::from_bits(self.strength_bits.load(Ordering::Relaxed))
    }

    pub fn set_strength(&self, strength: f32) {
        self.strength_bits
            .store(strength.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn gate_open_db(&self) -> f32 {
        f32::from_bits(self.gate_open_db_bits.load(Ordering::Relaxed))
    }

    pub fn set_gate_open_db(&self, db: f32) {
        self.gate_open_db_bits
            .store(db.clamp(-80.0, -3.0).to_bits(), Ordering::Relaxed);
    }

    pub fn gate_floor_db(&self) -> f32 {
        f32::from_bits(self.gate_floor_db_bits.load(Ordering::Relaxed))
    }

    pub fn set_gate_floor_db(&self, db: f32) {
        self.gate_floor_db_bits
            .store(db.clamp(-96.0, 0.0).to_bits(), Ordering::Relaxed);
    }
}

/// Per-frame telemetry (10 ms @ 48 kHz) used for the live meter and diagnostics.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameMetrics {
    pub input_db: f32,
    pub output_db: f32,
    pub vad_prob: f32,
    pub gate_open: bool,
    #[allow(dead_code)]
    pub gate_gain: f32,
}

/// 2nd-order Butterworth High-Pass Filter (Direct Form II Transposed).
/// Removes HVAC rumble, desk thumps, and boom-mic breath plosives before denoising.
pub struct BiquadHighPass {
    enabled: bool,
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl BiquadHighPass {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        if cutoff_hz <= 0.0 {
            return Self {
                enabled: false,
                b0: 1.0,
                b1: 0.0,
                b2: 0.0,
                a1: 0.0,
                a2: 0.0,
                z1: 0.0,
                z2: 0.0,
            };
        }

        let clamped = cutoff_hz.clamp(10.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * clamped / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = std::f32::consts::FRAC_1_SQRT_2; // Butterworth Q = 0.7071
        let alpha = sin_w0 / (2.0 * q);

        let a0 = 1.0 + alpha;
        let b0 = ((1.0 + cos_w0) * 0.5) / a0;
        let b1 = -(1.0 + cos_w0) / a0;
        let b2 = ((1.0 + cos_w0) * 0.5) / a0;
        let a1 = (-2.0 * cos_w0) / a0;
        let a2 = (1.0 - alpha) / a0;

        Self {
            enabled: true,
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
    pub fn process_sample(&mut self, x: f32) -> f32 {
        if !self.enabled {
            return x;
        }
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn process_slice(&mut self, buf: &mut [f32]) {
        if !self.enabled {
            return;
        }
        for s in buf.iter_mut() {
            *s = self.process_sample(*s);
        }
    }
}

/// BPO Near-Field Voice Gate tuned for close-talking boom microphones (e.g. Jabra Evolve 20 MS).
///
/// Combines RNNoise's VAD probability with close-mic RMS energy + hysteresis + hold time +
/// a 1-frame (10 ms) lookahead delay so word-initial plosives ("p", "b", "t") are never clipped
/// while distant coworkers talking 1–2m away stay strongly attenuated.
pub struct NearFieldGate {
    enabled: bool,
    open_db: f32,
    close_db: f32,
    vad_threshold: f32,
    hold_frames: u32,
    floor_gain: f32,
    attack_coeff: f32,
    release_coeff: f32,

    is_open: bool,
    hold_remaining: u32,
    current_gain: f32,
    lookahead: [f32; FRAME_SIZE],
}

impl NearFieldGate {
    pub fn new(cfg: &DspConfig, sample_rate: f32) -> Self {
        let floor_gain = db_to_linear(cfg.gate_floor_db);
        let hold_frames = (cfg.gate_hold_ms + 9) / 10; // 10 ms per frame

        let attack_samples = (cfg.gate_attack_ms.max(0.5) * 0.001 * sample_rate).max(1.0);
        let release_samples = (cfg.gate_release_ms.max(5.0) * 0.001 * sample_rate).max(1.0);

        Self {
            enabled: cfg.gate_enabled,
            open_db: cfg.gate_open_db,
            close_db: cfg.gate_open_db - cfg.gate_hysteresis_db.abs(),
            vad_threshold: cfg.vad_threshold,
            hold_frames,
            floor_gain,
            attack_coeff: (-1.0 / attack_samples).exp(),
            release_coeff: (-1.0 / release_samples).exp(),
            is_open: false,
            hold_remaining: 0,
            current_gain: if cfg.gate_enabled { floor_gain } else { 1.0 },
            lookahead: [0.0; FRAME_SIZE],
        }
    }

    pub fn update_params(&mut self, enabled: bool, open_db: f32, hysteresis_db: f32, floor_db: f32) {
        self.enabled = enabled;
        self.open_db = open_db;
        self.close_db = open_db - hysteresis_db.abs();
        self.floor_gain = db_to_linear(floor_db);
    }

    /// Evaluates gate state on the incoming frame and applies the smoothed gain envelope
    /// to the 1-frame lookahead buffer (10 ms lookahead for zero clipped attacks).
    pub fn process_frame(
        &mut self,
        incoming: &[f32; FRAME_SIZE],
        out: &mut [f32; FRAME_SIZE],
        input_rms_db: f32,
        vad_prob: f32,
    ) -> (bool, f32) {
        if !self.enabled {
            out.copy_from_slice(incoming);
            return (true, 1.0);
        }

        // Open when BOTH speech-like (VAD) AND loud enough to be the close-talking agent.
        // Also open if signal is very strong (> open_db + 10 dB) in case RNNoise misses a short consonant.
        let trigger_open = (input_rms_db >= self.open_db && vad_prob >= self.vad_threshold)
            || input_rms_db >= (self.open_db + 10.0);

        let keep_open = input_rms_db >= self.close_db
            && (vad_prob >= self.vad_threshold * 0.65 || input_rms_db >= self.open_db - 2.0);

        if trigger_open {
            self.is_open = true;
            self.hold_remaining = self.hold_frames;
        } else if self.is_open {
            if keep_open {
                self.hold_remaining = self.hold_frames;
            } else if self.hold_remaining > 0 {
                self.hold_remaining -= 1;
            } else {
                self.is_open = false;
            }
        }

        let target_gain = if self.is_open { 1.0 } else { self.floor_gain };
        let coeff = if target_gain > self.current_gain {
            self.attack_coeff
        } else {
            self.release_coeff
        };

        // Apply envelope to the delayed lookahead frame while staging `incoming` for the next frame.
        for i in 0..FRAME_SIZE {
            self.current_gain = coeff * self.current_gain + (1.0 - coeff) * target_gain;
            let delayed = self.lookahead[i];
            self.lookahead[i] = incoming[i];
            out[i] = delayed * self.current_gain;
        }

        (self.is_open, self.current_gain)
    }
}

/// Complete real-time 48 kHz mono BPO Noise Blocker pipeline.
/// Zero heap allocations after `new()`.
pub struct NoiseBlockerPipeline {
    cfg: DspConfig,
    hpf: BiquadHighPass,
    rnnoise: Box<DenoiseState<'static>>,
    gate: NearFieldGate,
    makeup_gain: f32,

    // Pre-allocated scratch buffers (zero allocations on audio path)
    hpf_buf: [f32; FRAME_SIZE],
    rnn_in: [f32; FRAME_SIZE],
    rnn_out: [f32; FRAME_SIZE],
    mixed: [f32; FRAME_SIZE],
}

impl NoiseBlockerPipeline {
    pub fn new(cfg: DspConfig) -> Self {
        let sr = INTERNAL_SAMPLE_RATE as f32;
        let hpf = BiquadHighPass::new(cfg.hpf_cutoff_hz, sr);
        let rnnoise = DenoiseState::new();
        let gate = NearFieldGate::new(&cfg, sr);
        let makeup_gain = db_to_linear(cfg.makeup_gain_db);

        Self {
            cfg,
            hpf,
            rnnoise,
            gate,
            makeup_gain,
            hpf_buf: [0.0; FRAME_SIZE],
            rnn_in: [0.0; FRAME_SIZE],
            rnn_out: [0.0; FRAME_SIZE],
            mixed: [0.0; FRAME_SIZE],
        }
    }

    /// Sync lock-free runtime parameters from the tray UI before processing the next frame.
    pub fn sync_live_control(&mut self, ctrl: &LiveDspControl) {
        self.cfg.bypass = ctrl.is_bypass();
        self.cfg.suppression_strength = ctrl.strength();
        self.gate.update_params(
            ctrl.is_gate_enabled(),
            ctrl.gate_open_db(),
            ctrl.hysteresis_db,
            ctrl.gate_floor_db(),
        );
    }

    /// Process a single 480-sample (10 ms @ 48 kHz) mono frame in `[-1.0, 1.0]`.
    pub fn process_frame(
        &mut self,
        input: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
    ) -> FrameMetrics {
        let raw_db = rms_db(input);

        if self.cfg.bypass {
            output.copy_from_slice(input);
            return FrameMetrics {
                input_db: raw_db,
                output_db: raw_db,
                vad_prob: 1.0,
                gate_open: true,
                gate_gain: 1.0,
            };
        }

        // Stage 1: High-pass filter (removes AC rumble / breath pops before energy & RNNoise)
        self.hpf_buf.copy_from_slice(input);
        self.hpf.process_slice(&mut self.hpf_buf);
        let post_hpf_db = rms_db(&self.hpf_buf);

        // Stage 2: RNNoise (expects 16-bit PCM scale [-32768.0, 32767.0])
        for i in 0..FRAME_SIZE {
            self.rnn_in[i] = self.hpf_buf[i] * RNNOISE_SCALE;
        }
        let vad_prob = self.rnnoise.process_frame(&mut self.rnn_out, &self.rnn_in);

        let wet = self.cfg.suppression_strength;
        let dry = 1.0 - wet;
        for i in 0..FRAME_SIZE {
            let denoised = self.rnn_out[i] * INV_RNNOISE_SCALE;
            self.mixed[i] = denoised * wet + self.hpf_buf[i] * dry;
        }

        // Stage 3: BPO Near-Field Voice Gate
        let (gate_open, gate_gain) =
            self.gate
                .process_frame(&self.mixed, output, post_hpf_db, vad_prob);

        // Stage 4: Makeup gain + soft ceiling limiter (prevents clipping in VoIP softphones)
        for s in output.iter_mut() {
            *s = soft_limit(*s * self.makeup_gain);
        }

        FrameMetrics {
            input_db: post_hpf_db,
            output_db: rms_db(output),
            vad_prob,
            gate_open,
            gate_gain,
        }
    }
}

#[inline]
pub fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -100.0;
    }
    let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    20.0 * (rms.max(EPSILON)).log10()
}

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// Transparent linear passthrough below -1 dBFS (~0.89), smooth `tanh` knee up to 0.99.
#[inline]
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.89;
    const HEADROOM: f32 = 0.10; // ceiling = 0.99
    let abs_x = x.abs();
    if abs_x <= KNEE {
        x
    } else {
        let excess = (abs_x - KNEE) / HEADROOM;
        x.signum() * (KNEE + HEADROOM * excess.tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_frame(freq_hz: f32, amp: f32, frame_idx: usize) -> [f32; FRAME_SIZE] {
        let mut buf = [0.0f32; FRAME_SIZE];
        let base = frame_idx * FRAME_SIZE;
        for (i, slot) in buf.iter_mut().enumerate() {
            let t = (base + i) as f32 / INTERNAL_SAMPLE_RATE as f32;
            *slot = (2.0 * PI * freq_hz * t).sin() * amp;
        }
        buf
    }

    #[test]
    fn hpf_attenuates_rumble_and_preserves_speech_band() {
        let mut hpf_low = BiquadHighPass::new(85.0, INTERNAL_SAMPLE_RATE as f32);
        let mut hpf_mid = BiquadHighPass::new(85.0, INTERNAL_SAMPLE_RATE as f32);

        let mut low_out = [0.0f32; FRAME_SIZE];
        let mut mid_out = [0.0f32; FRAME_SIZE];

        // Run 10 frames (100 ms) to settle filter transient
        for f in 0..10 {
            low_out = sine_frame(30.0, 0.5, f);
            hpf_low.process_slice(&mut low_out);

            mid_out = sine_frame(1000.0, 0.5, f);
            hpf_mid.process_slice(&mut mid_out);
        }

        let low_db = rms_db(&low_out);
        let mid_db = rms_db(&mid_out);
        assert!(
            mid_db - low_db > 15.0,
            "Expected >15 dB HPF rejection at 30 Hz vs 1 kHz, got low={low_db:.1} dB mid={mid_db:.1} dB"
        );
    }

    #[test]
    fn near_field_gate_blocks_distant_chatter_and_passes_close_speech() {
        let cfg = DspConfig {
            gate_open_db: -30.0,
            gate_floor_db: -40.0,
            vad_threshold: 0.45,
            gate_hold_ms: 40,
            ..DspConfig::default()
        };
        let mut gate = NearFieldGate::new(&cfg, INTERNAL_SAMPLE_RATE as f32);
        let mut out = [0.0f32; FRAME_SIZE];

        // 1. Distant coworker voice: high VAD (0.9) because it IS human speech,
        //    but quiet at the Jabra boom mic (-44 dBFS).
        let distant = sine_frame(400.0, db_to_linear(-44.0), 0);
        for _ in 0..10 {
            let (open, _) = gate.process_frame(&distant, &mut out, -44.0, 0.9);
            assert!(!open, "Gate must stay closed for distant coworker chatter");
        }
        assert!(
            rms_db(&out) < -75.0,
            "Distant chatter should be heavily attenuated, got {:.1} dBFS",
            rms_db(&out)
        );

        // 2. Primary agent speaking into boom mic (-16 dBFS, VAD 0.9).
        let close_speech = sine_frame(400.0, db_to_linear(-16.0), 1);
        for _ in 0..5 {
            let (open, _) = gate.process_frame(&close_speech, &mut out, -16.0, 0.9);
            assert!(open, "Gate must open for close-mic speech");
        }
        assert!(
            rms_db(&out) > -22.0,
            "Close speech should pass through cleanly, got {:.1} dBFS",
            rms_db(&out)
        );
    }

    #[test]
    fn pipeline_produces_finite_output_and_soft_limits_peaks() {
        let mut pipe = NoiseBlockerPipeline::new(DspConfig::default());
        let mut out = [0.0f32; FRAME_SIZE];

        for f in 0..15 {
            let frame = sine_frame(500.0, 1.5, f); // hot signal > 0 dBFS
            let metrics = pipe.process_frame(&frame, &mut out);
            assert!(metrics.input_db.is_finite());
            assert!(metrics.output_db.is_finite());
            for &s in &out {
                assert!(s.is_finite() && s.abs() <= 0.995, "Sample exceeded soft limit: {s}");
            }
        }
    }
}
