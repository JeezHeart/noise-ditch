use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, SampleRate, Stream, StreamConfig, SupportedStreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::HeapRb;

use crate::config::{DspConfig, FRAME_SIZE, INTERNAL_SAMPLE_RATE};
use crate::dsp::{rms_db, BiquadHighPass, FrameMetrics, NoiseBlockerPipeline};
use crate::resample::StreamingResampler;

/// Lock-free telemetry shared between the DSP thread and optional terminal meter.
struct SharedMetrics {
    input_db_bits: AtomicU32,
    output_db_bits: AtomicU32,
    vad_bits: AtomicU32,
    gate_open: AtomicBool,
    underruns: AtomicU32,
    overruns: AtomicU32,
}

impl SharedMetrics {
    fn new() -> Self {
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

    fn load(&self) -> (f32, f32, f32, bool, u32, u32) {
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
        if lower.contains("cable input")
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
    let stream = build_capture_stream(&input_dev, &stream_cfg, sample_format, in_channels, move |mono| {
        let _ = prod.try_push(mono);
    })?;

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

    // Measure 10 ms frames after 85 Hz HPF (matching live pipeline energy measurement)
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
    // Place gate 6 dB above the 95th-percentile ambient floor, clamped to practical BPO bounds.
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
        println!("Applied auto-calibrated gate threshold: {:.1} dBFS\n", suggested);
    }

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

    println!("=== Open Noise Blocker (Live WASAPI Bridge) ===");
    println!("  Input  : {in_name} ({in_rate} Hz, {in_channels} ch, {in_format:?})");
    println!("  Output : {out_name} ({out_rate} Hz, {out_channels} ch, {out_format:?})");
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

    let running = Arc::new(AtomicBool::new(true));
    {
        let r = Arc::clone(&running);
        ctrlc::set_handler(move || {
            r.store(false, Ordering::SeqCst);
        })
        .map_err(|e| format!("Failed to install Ctrl+C handler: {e}"))?;
    }

    let metrics = Arc::new(SharedMetrics::new());

    // Lock-free SPSC ring buffers:
    //  capture callback -> DSP worker -> playback callback
    // Capacity ~200 ms prevents overruns during brief OS scheduling hiccups while
    // drift trimming keeps steady-state buffering tight (~20 ms).
    let in_rb_cap = (in_rate as usize / 5).max(FRAME_SIZE * 4);
    let out_rb_cap = (out_rate as usize / 5).max(FRAME_SIZE * 4);
    let (mut in_prod, mut in_cons) = HeapRb::<f32>::new(in_rb_cap).split();
    let (mut out_prod, mut out_cons) = HeapRb::<f32>::new(out_rb_cap).split();

    let dsp_running = Arc::clone(&running);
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

                    let m = pipeline.process_frame(&frame_in, &mut frame_out);
                    dsp_metrics.store(m);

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
    let wake_threshold = ((in_rate as usize) / 100).max(64); // ~10 ms of input samples
    let cap_metrics = Arc::clone(&metrics);

    let input_stream = build_capture_stream(
        &input_dev,
        &in_stream_cfg,
        in_format,
        in_channels,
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
    let mut playback_primed = false;
    let output_stream = build_playback_stream(
        &output_dev,
        &out_stream_cfg,
        out_format,
        out_channels,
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
                    // Count one underrun burst and briefly re-prime to avoid robotic micro-stutters.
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

    // Main loop: idle at very low CPU, optionally rendering a lightweight terminal meter.
    while running.load(Ordering::Relaxed) {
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
    println!("Stopping audio streams...");
    drop(input_stream);
    drop(output_stream);
    worker.thread().unpark();
    let _ = worker.join();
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
    if let Some(substr) = filter {
        let needle = substr.to_lowercase();
        let devices = host
            .input_devices()
            .map_err(|e| format!("Failed to enumerate input devices: {e}"))?;
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name.to_lowercase().contains(&needle) {
                    return Ok(dev);
                }
            }
        }
        return Err(format!(
            "No input device matching '{substr}'. Run with `--list` to see available devices."
        ));
    }

    // Auto-detect Jabra headset first
    if let Ok(devices) = host.input_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name.to_lowercase().contains("jabra") {
                    return Ok(dev);
                }
            }
        }
    }

    host.default_input_device()
        .ok_or_else(|| "No default input microphone found.".to_string())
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

    // Auto-detect a virtual audio cable (never silently default to speakers to prevent feedback!)
    let virtual_hints = ["cable input", "vb-audio", "virtual audio", "voicemeeter"];
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                let lower = name.to_lowercase();
                if virtual_hints.iter().any(|h| lower.contains(h)) {
                    return Ok(dev);
                }
            }
        }
    }

    Err(
        "No virtual audio cable output detected (e.g. VB-Cable 'CABLE Input').\n\
         Install VB-Cable (https://vb-audio.com/Cable/) so softphones can select 'CABLE Output',\n\
         or specify an explicit output device with `--output <NAME>` (run `--list` to inspect devices).\n\
         You can also test offline right now using `--wav-in raw.wav --wav-out clean.wav`."
            .to_string(),
    )
}

fn build_capture_stream<F>(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    mut on_mono: F,
) -> Result<Stream, String>
where
    F: FnMut(f32) + Send + 'static,
{
    let err_fn = |err| eprintln!("WASAPI input stream error: {err}");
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
    mut next_mono: F,
) -> Result<Stream, String>
where
    F: FnMut() -> f32 + Send + 'static,
{
    let err_fn = |err| eprintln!("WASAPI output stream error: {err}");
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
