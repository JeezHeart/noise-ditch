use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, SampleRate, Stream, StreamConfig, SupportedStreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;

use crate::config::{DspConfig, FRAME_SIZE, INTERNAL_SAMPLE_RATE};
use crate::dsp::{rms_db, BiquadHighPass, FrameMetrics, LiveDspControl, NoiseBlockerPipeline};
use crate::resample::StreamingResampler;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BridgeState {
    Connecting = 0,
    Running = 1,
    Reconnecting = 2,
}

impl BridgeState {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Running,
            2 => Self::Reconnecting,
            _ => Self::Connecting,
        }
    }
}

/// Lock-free telemetry shared between the DSP thread, CLI meter, and Tray UI.
pub struct SharedMetrics {
    input_db_bits: AtomicU32,
    output_db_bits: AtomicU32,
    vad_bits: AtomicU32,
    gate_open: AtomicBool,
    underruns: AtomicU32,
    overruns: AtomicU32,
}

impl SharedMetrics {
    pub fn new() -> Self {
        Self {
            input_db_bits: AtomicU32::new((-100.0f32).to_bits()),
            output_db_bits: AtomicU32::new((-100.0f32).to_bits()),
            vad_bits: AtomicU32::new(0.0f32.to_bits()),
            gate_open: AtomicBool::new(false),
            underruns: AtomicU32::new(0),
            overruns: AtomicU32::new(0),
        }
    }

    fn store(&self, m: FrameMetrics) {
        self.input_db_bits
            .store(m.input_db.to_bits(), Ordering::Relaxed);
        self.output_db_bits
            .store(m.output_db.to_bits(), Ordering::Relaxed);
        self.vad_bits
            .store(m.vad_prob.to_bits(), Ordering::Relaxed);
        self.gate_open.store(m.gate_open, Ordering::Relaxed);
    }

    pub fn load(&self) -> (f32, f32, f32, bool, u32, u32) {
        (
            f32::from_bits(self.input_db_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.output_db_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.vad_bits.load(Ordering::Relaxed)),
            self.gate_open.load(Ordering::Relaxed),
            self.underruns.load(Ordering::Relaxed),
            self.overruns.load(Ordering::Relaxed),
        )
    }
}

/// Supervised, auto-reconnecting WASAPI audio bridge for the System Tray UI.
/// Automatically recovers if the Jabra USB headset is unplugged and plugged back in.
pub struct AudioSupervisor {
    stop_flag: Arc<AtomicBool>,
    state: Arc<AtomicU8>,
    status_text: Arc<Mutex<String>>,
    live_ctrl: Arc<LiveDspControl>,
    metrics: Arc<SharedMetrics>,
    calibrate_frames: Arc<AtomicU32>,
    calibration_done: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioSupervisor {
    pub fn start(
        input_filter: Option<String>,
        output_filter: Option<String>,
        dsp_cfg: DspConfig,
        live_ctrl: Arc<LiveDspControl>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let state = Arc::new(AtomicU8::new(BridgeState::Connecting as u8));
        let status_text = Arc::new(Mutex::new("Connecting audio devices...".to_string()));
        let metrics = Arc::new(SharedMetrics::new());
        let calibrate_frames = Arc::new(AtomicU32::new(0));
        let calibration_done = Arc::new(AtomicBool::new(false));

        let sup_stop = Arc::clone(&stop_flag);
        let sup_state = Arc::clone(&state);
        let sup_text = Arc::clone(&status_text);
        let sup_ctrl = Arc::clone(&live_ctrl);
        let sup_metrics = Arc::clone(&metrics);
        let sup_cal_frames = Arc::clone(&calibrate_frames);
        let sup_cal_done = Arc::clone(&calibration_done);

        let handle = thread::Builder::new()
            .name("noise-blocker-supervisor".to_string())
            .spawn(move || {
                while !sup_stop.load(Ordering::Relaxed) {
                    sup_state.store(BridgeState::Connecting as u8, Ordering::Relaxed);
                    let stream_broken = Arc::new(AtomicBool::new(false));

                    match start_bridge_session(
                        input_filter.as_deref(),
                        output_filter.as_deref(),
                        dsp_cfg.clone(),
                        Arc::clone(&sup_ctrl),
                        Arc::clone(&sup_metrics),
                        Arc::clone(&stream_broken),
                        Arc::clone(&sup_cal_frames),
                        Arc::clone(&sup_cal_done),
                    ) {
                        Ok(session) => {
                            let label = format!("{} -> {}", session.in_name, session.out_name);
                            if let Ok(mut guard) = sup_text.lock() {
                                *guard = label;
                            }
                            sup_state.store(BridgeState::Running as u8, Ordering::Relaxed);

                            while !sup_stop.load(Ordering::Relaxed)
                                && !stream_broken.load(Ordering::Acquire)
                            {
                                thread::sleep(Duration::from_millis(120));
                            }

                            session.stop();

                            if !sup_stop.load(Ordering::Relaxed) {
                                sup_state.store(BridgeState::Reconnecting as u8, Ordering::Relaxed);
                                if let Ok(mut guard) = sup_text.lock() {
                                    *guard = "Headset disconnected — waiting to reconnect..."
                                        .to_string();
                                }
                                sleep_interruptible(&sup_stop, Duration::from_secs(2));
                            }
                        }
                        Err(err) => {
                            sup_state.store(BridgeState::Reconnecting as u8, Ordering::Relaxed);
                            let short = err.lines().next().unwrap_or("Waiting for audio devices...");
                            if let Ok(mut guard) = sup_text.lock() {
                                *guard = format!("Waiting: {short}");
                            }
                            sleep_interruptible(&sup_stop, Duration::from_secs(2));
                        }
                    }
                }
            })
            .ok();

        Self {
            stop_flag,
            state,
            status_text,
            live_ctrl,
            metrics,
            calibrate_frames,
            calibration_done,
            handle,
        }
    }

    pub fn state(&self) -> BridgeState {
        BridgeState::from_u8(self.state.load(Ordering::Relaxed))
    }

    pub fn status_text(&self) -> String {
        self.status_text
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "Running".to_string())
    }

    pub fn live_ctrl(&self) -> &Arc<LiveDspControl> {
        &self.live_ctrl
    }

    #[allow(dead_code)]
    pub fn metrics(&self) -> &Arc<SharedMetrics> {
        &self.metrics
    }

    /// Triggers a zero-interruption 3-second ambient floor calibration directly on the live DSP stream.
    pub fn trigger_live_calibration(&self) {
        self.calibration_done.store(false, Ordering::Release);
        self.calibrate_frames.store(300, Ordering::Release); // 300 x 10ms = 3.0s
    }

    pub fn is_calibrating(&self) -> bool {
        self.calibrate_frames.load(Ordering::Relaxed) > 0
    }

    /// Returns `true` once after a live calibration completes (and clears the flag).
    pub fn take_calibration_completed(&self) -> bool {
        self.calibration_done.swap(false, Ordering::AcqRel)
    }

    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn sleep_interruptible(stop: &AtomicBool, total: Duration) {
    let start = Instant::now();
    while start.elapsed() < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(150));
    }
}

struct BridgeSession {
    in_name: String,
    out_name: String,
    in_rate: u32,
    in_channels: usize,
    in_format: SampleFormat,
    out_rate: u32,
    out_channels: usize,
    out_format: SampleFormat,
    worker_running: Arc<AtomicBool>,
    input_stream: Stream,
    output_stream: Stream,
    worker: JoinHandle<()>,
}

impl BridgeSession {
    fn stop(self) {
        self.worker_running.store(false, Ordering::SeqCst);
        drop(self.input_stream);
        drop(self.output_stream);
        self.worker.thread().unpark();
        let _ = self.worker.join();
    }
}

#[allow(clippy::too_many_arguments)]
fn start_bridge_session(
    input_filter: Option<&str>,
    output_filter: Option<&str>,
    dsp_cfg: DspConfig,
    live_ctrl: Arc<LiveDspControl>,
    metrics: Arc<SharedMetrics>,
    stream_broken: Arc<AtomicBool>,
    calibrate_frames: Arc<AtomicU32>,
    calibration_done: Arc<AtomicBool>,
) -> Result<BridgeSession, String> {
    let host = cpal::default_host();
    let input_dev = select_input_device(&host, input_filter)?;
    let output_dev = select_output_device(&host, output_filter)?;

    let in_name = input_dev.name().unwrap_or_else(|_| "<unknown>".to_string());
    let out_name = output_dev.name().unwrap_or_else(|_| "<unknown>".to_string());

    let in_cfg = pick_best_input_config(&input_dev)?;
    let out_cfg = output_dev
        .default_output_config()
        .map_err(|e| format!("Failed to get output device config: {e}"))?;

    let in_rate = in_cfg.sample_rate().0;
    let in_channels = in_cfg.channels() as usize;
    let in_format = in_cfg.sample_format();
    let in_stream_cfg: StreamConfig = in_cfg.into();

    let out_rate = out_cfg.sample_rate().0;
    let out_channels = out_cfg.channels() as usize;
    let out_format = out_cfg.sample_format();
    let out_stream_cfg: StreamConfig = out_cfg.into();

    // Lock-free SPSC ring buffers: capture callback -> DSP worker -> playback callback
    let in_rb_cap = (in_rate as usize / 5).max(FRAME_SIZE * 4);
    let out_rb_cap = (out_rate as usize / 5).max(FRAME_SIZE * 4);
    let (mut in_prod, mut in_cons) = HeapRb::<f32>::new(in_rb_cap).split();
    let (mut out_prod, mut out_cons) = HeapRb::<f32>::new(out_rb_cap).split();

    let worker_running = Arc::new(AtomicBool::new(true));
    let dsp_running = Arc::clone(&worker_running);
    let dsp_metrics = Arc::clone(&metrics);
    let max_out_buffered = ((out_rate as usize) * 70) / 1000; // cap output drift at ~70 ms
    let prefill_samples = ((out_rate as usize) * 25) / 1000; // 25 ms jitter buffer cushion

    let worker = thread::Builder::new()
        .name("noise-blocker-dsp".to_string())
        .spawn(move || {
            let mut pipeline = NoiseBlockerPipeline::new(dsp_cfg);
            let mut in_resampler = StreamingResampler::new(in_rate, INTERNAL_SAMPLE_RATE);
            let mut out_resampler = StreamingResampler::new(INTERNAL_SAMPLE_RATE, out_rate);

            let mut raw_chunk = Vec::with_capacity(1024);
            let mut mono_48k_queue = Vec::with_capacity(FRAME_SIZE * 4);
            let mut out_resampled = Vec::with_capacity(FRAME_SIZE * 2);
            let mut cal_samples: Vec<f32> = Vec::with_capacity(320);
            let mut frame_in = [0.0f32; FRAME_SIZE];
            let mut frame_out = [0.0f32; FRAME_SIZE];

            while dsp_running.load(Ordering::Relaxed) {
                raw_chunk.clear();
                while raw_chunk.len() < 512 {
                    match in_cons.try_pop() {
                        Some(s) => raw_chunk.push(s),
                        None => break,
                    }
                }

                if raw_chunk.is_empty() {
                    thread::park_timeout(Duration::from_millis(3));
                    continue;
                }

                in_resampler.process(&raw_chunk, &mut mono_48k_queue);

                let mut consumed = 0;
                while mono_48k_queue.len() - consumed >= FRAME_SIZE {
                    frame_in.copy_from_slice(&mono_48k_queue[consumed..consumed + FRAME_SIZE]);
                    consumed += FRAME_SIZE;

                    pipeline.sync_live_control(&live_ctrl);
                    let m = pipeline.process_frame(&frame_in, &mut frame_out);
                    dsp_metrics.store(m);

                    // Optional zero-interruption live calibration (triggered from System Tray)
                    let rem = calibrate_frames.load(Ordering::Acquire);
                    if rem > 0 {
                        if m.input_db.is_finite() {
                            cal_samples.push(m.input_db);
                        }
                        if rem == 1 {
                            calibrate_frames.store(0, Ordering::Release);
                            if !cal_samples.is_empty() {
                                cal_samples.sort_by(|a, b| a.total_cmp(b));
                                let p95_idx = ((cal_samples.len() as f32) * 0.95) as usize;
                                let p95_db = cal_samples[p95_idx.min(cal_samples.len() - 1)];
                                let suggested = (p95_db + 6.0).clamp(-48.0, -18.0);
                                live_ctrl.set_gate_open_db(suggested);
                            }
                            cal_samples.clear();
                            calibration_done.store(true, Ordering::Release);
                        } else {
                            calibrate_frames.store(rem - 1, Ordering::Release);
                        }
                    }

                    out_resampled.clear();
                    out_resampler.process(&frame_out, &mut out_resampled);

                    // Clock-drift guard: prevent latency creep over long 8-hour BPO shifts.
                    if out_prod.occupied_len() > max_out_buffered {
                        dsp_metrics.overruns.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let pushed = out_prod.push_slice(&out_resampled);
                    if pushed < out_resampled.len() {
                        dsp_metrics.overruns.fetch_add(1, Ordering::Relaxed);
                    }
                }

                if consumed > 0 {
                    mono_48k_queue.drain(0..consumed);
                }
            }
        })
        .map_err(|e| format!("Failed to spawn DSP worker thread: {e}"))?;

    let worker_thread = worker.thread().clone();
    let wake_threshold = ((in_rate as usize) / 100).max(64);
    let cap_metrics = Arc::clone(&metrics);
    let cap_broken = Arc::clone(&stream_broken);

    let input_stream = build_capture_stream(
        &input_dev,
        &in_stream_cfg,
        in_format,
        in_channels,
        cap_broken,
        move |mono| {
            if in_prod.try_push(mono).is_err() {
                cap_metrics.overruns.fetch_add(1, Ordering::Relaxed);
            }
            if in_prod.occupied_len() >= wake_threshold {
                worker_thread.unpark();
            }
        },
    )?;

    let play_metrics = Arc::clone(&metrics);
    let play_broken = Arc::clone(&stream_broken);
    let mut playback_primed = false;
    let output_stream = build_playback_stream(
        &output_dev,
        &out_stream_cfg,
        out_format,
        out_channels,
        play_broken,
        move || {
            if !playback_primed {
                if out_cons.occupied_len() >= prefill_samples {
                    playback_primed = true;
                } else {
                    return 0.0;
                }
            }
            match out_cons.try_pop() {
                Some(s) => s,
                None => {
                    play_metrics.underruns.fetch_add(1, Ordering::Relaxed);
                    playback_primed = false;
                    0.0
                }
            }
        },
    )?;

    input_stream
        .play()
        .map_err(|e| format!("Failed to start input stream: {e}"))?;
    output_stream
        .play()
        .map_err(|e| format!("Failed to start output stream: {e}"))?;

    Ok(BridgeSession {
        in_name,
        out_name,
        in_rate,
        in_channels,
        in_format,
        out_rate,
        out_channels,
        out_format,
        worker_running,
        input_stream,
        output_stream,
        worker,
    })
}

#[cfg(windows)]
pub fn vb_cable_endpoints() -> Result<(bool, bool), cpal::DevicesError> {
    let host = cpal::default_host();
    let matches_endpoint = |device: Device, name: &str, branded: &str| {
        device.name().is_ok_and(|label| {
            let label = label.to_ascii_lowercase();
            label.starts_with(branded)
                || (label.starts_with(name) && label.contains("vb-audio virtual cable"))
        })
    };
    let capture = host
        .input_devices()?
        .any(|device| matches_endpoint(device, "cable output (", "noise ditch microphone ("));
    let render = host
        .output_devices()?
        .any(|device| matches_endpoint(device, "cable input (", "noise ditch ("));
    Ok((capture, render))
}

pub fn list_devices() -> Result<(), String> {
    let host = cpal::default_host();
    println!("Audio Host: {:?}\n", host.id());

    println!("=== INPUT DEVICES (Microphones) ===");
    let default_in = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();
    let inputs = host
        .input_devices()
        .map_err(|e| format!("Failed to enumerate input devices: {e}"))?;
    for (idx, dev) in inputs.enumerate() {
        let name = dev.name().unwrap_or_else(|_| "<unknown>".to_string());
        let cfg = dev
            .default_input_config()
            .map(|c| {
                format!(
                    "{} Hz, {} ch, {:?}",
                    c.sample_rate().0,
                    c.channels(),
                    c.sample_format()
                )
            })
            .unwrap_or_else(|_| "unavailable".to_string());
        let supported_rates = dev
            .supported_input_configs()
            .map(|ranges| {
                let parts: Vec<String> = ranges
                    .map(|r| {
                        format!(
                            "{}-{} Hz ({}ch {:?})",
                            r.min_sample_rate().0,
                            r.max_sample_rate().0,
                            r.channels(),
                            r.sample_format()
                        )
                    })
                    .collect();
                parts.join(", ")
            })
            .unwrap_or_default();
        let mut tags = Vec::new();
        if name == default_in {
            tags.push("DEFAULT");
        }
        if name.to_lowercase().contains("jabra") {
            tags.push("JABRA");
        }
        let tag_str = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        };
        println!("  [{idx}] {name}{tag_str}\n      default  : {cfg}");
        if !supported_rates.is_empty() {
            println!("      supported: {supported_rates}");
        }
    }

    println!("\n=== OUTPUT DEVICES (Virtual Cables / Playback) ===");
    let default_out = host
        .default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();
    let outputs = host
        .output_devices()
        .map_err(|e| format!("Failed to enumerate output devices: {e}"))?;
    for (idx, dev) in outputs.enumerate() {
        let name = dev.name().unwrap_or_else(|_| "<unknown>".to_string());
        let cfg = dev
            .default_output_config()
            .map(|c| {
                format!(
                    "{} Hz, {} ch, {:?}",
                    c.sample_rate().0,
                    c.channels(),
                    c.sample_format()
                )
            })
            .unwrap_or_else(|_| "unavailable".to_string());
        let lower = name.to_lowercase();
        let mut tags = Vec::new();
        if name == default_out {
            tags.push("DEFAULT");
        }
        if lower.contains("noise ditch") || lower.contains("noise-ditch") {
            tags.push("NOISE DITCH");
        } else if lower.contains("cable input")
            || lower.contains("vb-audio")
            || lower.contains("virtual")
        {
            tags.push("VIRTUAL CABLE");
        }
        let tag_str = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        };
        println!("  [{idx}] {name}{tag_str}\n      format: {cfg}");
    }

    Ok(())
}

/// Captures ambient room noise (while agent stays silent) and calculates a recommended
/// near-field gate open threshold (dBFS) with safety margin above background chatter.
pub fn calibrate_noise_floor(input_filter: Option<&str>, seconds: u32) -> Result<f32, String> {
    let host = cpal::default_host();
    let input_dev = select_input_device(&host, input_filter)?;
    let input_name = input_dev.name().unwrap_or_else(|_| "<unknown>".to_string());
    let in_cfg = pick_best_input_config(&input_dev)?;

    let in_rate = in_cfg.sample_rate().0;
    let in_channels = in_cfg.channels() as usize;
    let sample_format = in_cfg.sample_format();
    let stream_cfg: StreamConfig = in_cfg.into();

    println!(
        "Calibrating ambient floor on '{input_name}' ({in_rate} Hz, {in_channels} ch)..."
    );
    println!("Please stay SILENT for {seconds} seconds (normal BPO floor background is fine)...");

    let (mut prod, mut cons) = HeapRb::<f32>::new(in_rate as usize * (seconds as usize + 2)).split();
    let broken = Arc::new(AtomicBool::new(false));
    let stream = build_capture_stream(
        &input_dev,
        &stream_cfg,
        sample_format,
        in_channels,
        broken,
        move |mono| {
            let _ = prod.try_push(mono);
        },
    )?;

    stream
        .play()
        .map_err(|e| format!("Failed to start calibration capture: {e}"))?;

    let target_samples = (in_rate as usize) * (seconds as usize);
    let start = Instant::now();
    let max_wait = Duration::from_secs(seconds as u64 + 3);
    let mut collected = Vec::with_capacity(target_samples);

    while collected.len() < target_samples && start.elapsed() < max_wait {
        while let Some(s) = cons.try_pop() {
            collected.push(s);
            if collected.len() >= target_samples {
                break;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    drop(stream);

    if collected.len() < (in_rate as usize / 2) {
        return Err("Insufficient audio captured during calibration.".to_string());
    }

    let mut hpf = BiquadHighPass::new(85.0, in_rate as f32);
    hpf.process_slice(&mut collected);

    let frame_len = ((in_rate as usize) / 100).max(16);
    let mut frame_dbs: Vec<f32> = collected
        .chunks_exact(frame_len)
        .map(rms_db)
        .filter(|db| db.is_finite())
        .collect();

    if frame_dbs.is_empty() {
        return Err("No valid frames captured during calibration.".to_string());
    }
    frame_dbs.sort_by(|a, b| a.total_cmp(b));

    let median_db = frame_dbs[frame_dbs.len() / 2];
    let p95_idx = ((frame_dbs.len() as f32) * 0.95) as usize;
    let p95_db = frame_dbs[p95_idx.min(frame_dbs.len() - 1)];
    let suggested_db = (p95_db + 6.0).clamp(-48.0, -18.0);

    println!("Calibration results:");
    println!("  Ambient median level : {median_db:.1} dBFS");
    println!("  Ambient 95th pct     : {p95_db:.1} dBFS");
    println!("  Recommended threshold: {suggested_db:.1} dBFS  (use `--threshold {suggested_db:.1}`)");

    Ok(suggested_db)
}

pub fn run_live_bridge(
    input_filter: Option<&str>,
    output_filter: Option<&str>,
    auto_calibrate: bool,
    show_meter: bool,
    mut dsp_cfg: DspConfig,
) -> Result<(), String> {
    if auto_calibrate {
        let suggested = calibrate_noise_floor(input_filter, 3)?;
        dsp_cfg.gate_open_db = suggested;
        println!(
            "Applied auto-calibrated gate threshold: {:.1} dBFS\n",
            suggested
        );
    }

    let running = Arc::new(AtomicBool::new(true));
    {
        let r = Arc::clone(&running);
        ctrlc::set_handler(move || {
            r.store(false, Ordering::SeqCst);
        })
        .map_err(|e| format!("Failed to install Ctrl+C handler: {e}"))?;
    }

    let live_ctrl = Arc::new(LiveDspControl::from_config(&dsp_cfg));
    let metrics = Arc::new(SharedMetrics::new());
    let stream_broken = Arc::new(AtomicBool::new(false));
    let cal_frames = Arc::new(AtomicU32::new(0));
    let cal_done = Arc::new(AtomicBool::new(false));

    let session = start_bridge_session(
        input_filter,
        output_filter,
        dsp_cfg.clone(),
        Arc::clone(&live_ctrl),
        Arc::clone(&metrics),
        Arc::clone(&stream_broken),
        cal_frames,
        cal_done,
    )?;

    println!("=== Noise Ditch (Live WASAPI Bridge) ===");
    println!(
        "  Input  : {} ({} Hz, {} ch, {:?})",
        session.in_name, session.in_rate, session.in_channels, session.in_format
    );
    println!(
        "  Output : {} ({} Hz, {} ch, {:?})",
        session.out_name, session.out_rate, session.out_channels, session.out_format
    );
    println!(
        "  Engine : HPF {:.0} Hz | RNNoise {:.0}% | Near-Field Gate: {}",
        dsp_cfg.hpf_cutoff_hz,
        dsp_cfg.suppression_strength * 100.0,
        if dsp_cfg.gate_enabled {
            format!(
                "ON (open {:.1} dBFS, VAD {:.2}, hold {} ms, floor {:.0} dB)",
                dsp_cfg.gate_open_db,
                dsp_cfg.vad_threshold,
                dsp_cfg.gate_hold_ms,
                dsp_cfg.gate_floor_db
            )
        } else {
            "OFF".to_string()
        }
    );
    if dsp_cfg.bypass {
        println!("  WARNING: --bypass is enabled (dry passthrough, no noise cancellation)");
    }
    println!("  Press Ctrl+C to stop.\n");

    while running.load(Ordering::Relaxed) && !stream_broken.load(Ordering::Acquire) {
        if show_meter {
            let (in_db, out_db, vad, open, underruns, overruns) = metrics.load();
            let bar = render_db_bar(in_db, 20);
            let state = if open { "OPEN  " } else { "CLOSED" };
            print!(
                "\rIN {:5.1} dB [{}] | OUT {:5.1} dB | VAD {:3.0}% | GATE {} | xrun:{}/{}   ",
                in_db.max(-80.0),
                bar,
                out_db.max(-80.0),
                vad * 100.0,
                state,
                underruns,
                overruns
            );
            let _ = io::stdout().flush();
        }
        thread::sleep(Duration::from_millis(100));
    }

    if show_meter {
        println!();
    }
    if stream_broken.load(Ordering::Acquire) {
        println!("Audio device disconnected. (Use `--tray` for automatic USB hot-plug reconnect.)");
    }
    println!("Stopping audio streams...");
    session.stop();
    println!("Stopped cleanly.");
    Ok(())
}

fn render_db_bar(db: f32, width: usize) -> String {
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let filled = (norm * width as f32).round() as usize;
    let mut s = String::with_capacity(width);
    for i in 0..width {
        s.push(if i < filled { '#' } else { '-' });
    }
    s
}

fn pick_best_input_config(device: &Device) -> Result<SupportedStreamConfig, String> {
    if let Ok(ranges) = device.supported_input_configs() {
        let ranges: Vec<_> = ranges.collect();
        let preferred_rates = [48_000u32, 44_100, 32_000, 24_000, 16_000];
        let preferred_formats = [SampleFormat::F32, SampleFormat::I16, SampleFormat::I32];

        for &target_rate in &preferred_rates {
            for &fmt in &preferred_formats {
                if let Some(r) = ranges.iter().find(|r| {
                    r.sample_format() == fmt
                        && r.min_sample_rate().0 <= target_rate
                        && r.max_sample_rate().0 >= target_rate
                }) {
                    return Ok(r.with_sample_rate(SampleRate(target_rate)));
                }
            }
        }
    }

    device
        .default_input_config()
        .map_err(|e| format!("Failed to query input config: {e}"))
}

fn select_input_device(host: &cpal::Host, filter: Option<&str>) -> Result<Device, String> {
    let is_cable_input = |name: &str| {
        let name = name.to_ascii_lowercase();
        name.contains("vb-audio virtual cable")
            || name.starts_with("cable output")
            || name.starts_with("noise ditch microphone")
    };

    if let Some(substr) = filter {
        let needle = substr.to_lowercase();
        let devices = host
            .input_devices()
            .map_err(|e| format!("Failed to enumerate input devices: {e}"))?;
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name.to_lowercase().contains(&needle) {
                    if is_cable_input(&name) {
                        return Err("VB-CABLE is the virtual output. Select your headset as the input.".to_string());
                    }
                    return Ok(dev);
                }
            }
        }
        return Err(format!(
            "No input device matching '{substr}'. Run with `--list` to see available devices."
        ));
    }

    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name.to_lowercase().contains("jabra") && !is_cable_input(&name) {
                    return Ok(dev);
                }
            }
        }
    }

    let default = host
        .default_input_device()
        .ok_or_else(|| "No default input microphone found.".to_string())?;
    let name = default
        .name()
        .map_err(|err| format!("Could not identify the default microphone: {err}"))?;
    if is_cable_input(&name) {
        return Err("Connect your headset or set a physical microphone as the Windows default input.".to_string());
    }
    Ok(default)
}

fn select_output_device(host: &cpal::Host, filter: Option<&str>) -> Result<Device, String> {
    if let Some(substr) = filter {
        let needle = substr.to_lowercase();
        let devices = host
            .output_devices()
            .map_err(|e| format!("Failed to enumerate output devices: {e}"))?;
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name.to_lowercase().contains(&needle) {
                    return Ok(dev);
                }
            }
        }
        return Err(format!(
            "No output device matching '{substr}'. Run with `--list` to see available devices."
        ));
    }

    let virtual_hints = [
        "noise ditch",
        "noise-ditch",
        "cable input",
        "vb-audio",
        "virtual audio",
        "voicemeeter",
    ];
    if let Ok(devices) = host.output_devices() {
        let all: Vec<Device> = devices.collect();
        for hint in &virtual_hints {
            for dev in &all {
                if let Ok(name) = dev.name() {
                    if name.to_lowercase().contains(hint) {
                        // Re-fetch matching device by name via host to take ownership cleanly
                        if let Ok(mut iter) = host.output_devices() {
                            if let Some(found) =
                                iter.find(|d| d.name().ok().as_deref() == Some(name.as_str()))
                            {
                                return Ok(found);
                            }
                        }
                    }
                }
            }
        }
    }

    Err(
        "No Noise Ditch / virtual audio cable output detected.\n\
         Install VB-Cable (https://vb-audio.com/Cable/) and optionally run scripts/setup-sound-names.ps1\n\
         to rename it to 'Noise Ditch', or pass `--output <NAME>` (run `--list` to inspect devices).\n\
         You can also test offline right now using `--wav-in raw.wav --wav-out clean.wav`."
            .to_string(),
    )
}

fn build_capture_stream<F>(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    stream_broken: Arc<AtomicBool>,
    mut on_mono: F,
) -> Result<Stream, String>
where
    F: FnMut(f32) + Send + 'static,
{
    let err_fn = move |err| {
        eprintln!("WASAPI input stream error: {err}");
        stream_broken.store(true, Ordering::Release);
    };
    let ch = channels.max(1);
    let inv_ch = 1.0 / (ch as f32);

    let stream = match format {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _| {
                for frame in data.chunks_exact(ch) {
                    let mono: f32 = frame.iter().copied().sum::<f32>() * inv_ch;
                    on_mono(mono);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _| {
                for frame in data.chunks_exact(ch) {
                    let sum: f32 = frame.iter().map(|&s| (s as f32) / 32768.0).sum();
                    on_mono(sum * inv_ch);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            config,
            move |data: &[u16], _| {
                for frame in data.chunks_exact(ch) {
                    let sum: f32 = frame
                        .iter()
                        .map(|&s| ((s as f32) - 32768.0) / 32768.0)
                        .sum();
                    on_mono(sum * inv_ch);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            config,
            move |data: &[i32], _| {
                for frame in data.chunks_exact(ch) {
                    let sum: f32 = frame
                        .iter()
                        .map(|&s| (s as f32) / 2_147_483_648.0)
                        .sum();
                    on_mono(sum * inv_ch);
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported input sample format: {other:?}")),
    };

    stream.map_err(|e| format!("Failed to build input stream: {e}"))
}

fn build_playback_stream<F>(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    stream_broken: Arc<AtomicBool>,
    mut next_mono: F,
) -> Result<Stream, String>
where
    F: FnMut() -> f32 + Send + 'static,
{
    let err_fn = move |err| {
        eprintln!("WASAPI output stream error: {err}");
        stream_broken.store(true, Ordering::Release);
    };
    let ch = channels.max(1);

    let stream = match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| {
                for frame in data.chunks_exact_mut(ch) {
                    let mono = next_mono();
                    for slot in frame.iter_mut() {
                        *slot = mono;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                for frame in data.chunks_exact_mut(ch) {
                    let sample = (next_mono().clamp(-1.0, 1.0) * 32767.0) as i16;
                    for slot in frame.iter_mut() {
                        *slot = sample;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _| {
                for frame in data.chunks_exact_mut(ch) {
                    let sample = ((next_mono().clamp(-1.0, 1.0) * 32767.0) + 32768.0) as u16;
                    for slot in frame.iter_mut() {
                        *slot = sample;
                    }
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream(
            config,
            move |data: &mut [i32], _| {
                for frame in data.chunks_exact_mut(ch) {
                    let sample = (next_mono().clamp(-1.0, 1.0) * 2_147_483_647.0) as i32;
                    for slot in frame.iter_mut() {
                        *slot = sample;
                    }
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported output sample format: {other:?}")),
    };

    stream.map_err(|e| format!("Failed to build output stream: {e}"))
}
