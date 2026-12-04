use std::env;
use std::path::PathBuf;

pub const INTERNAL_SAMPLE_RATE: u32 = 48_000;
pub const FRAME_SIZE: usize = 480; // 10 ms at 48 kHz (RNNoise native frame size)

#[derive(Debug, Clone)]
pub struct DspConfig {
    /// High-pass filter cutoff in Hz (0.0 disables HPF).
    pub hpf_cutoff_hz: f32,
    /// RNNoise wet/dry mix: 1.0 = full suppression, 0.0 = dry.
    pub suppression_strength: f32,
    /// Enable the BPO near-field voice gate (suppresses distant background speakers).
    pub gate_enabled: bool,
    /// Near-field RMS threshold (dBFS) required to open the gate.
    pub gate_open_db: f32,
    /// Hysteresis offset below `gate_open_db` before the gate closes (dB).
    pub gate_hysteresis_db: f32,
    /// RNNoise VAD probability threshold (0.0..=1.0) required alongside energy to open gate.
    pub vad_threshold: f32,
    /// Time (ms) to hold the gate open after speech drops below close threshold.
    pub gate_hold_ms: u32,
    /// Attenuation (dB, negative) applied when gate is closed (e.g. -36.0 dB or -60.0 dB).
    pub gate_floor_db: f32,
    /// Attack time constant in ms.
    pub gate_attack_ms: f32,
    /// Release time constant in ms.
    pub gate_release_ms: f32,
    /// Output makeup gain in dB.
    pub makeup_gain_db: f32,
    /// Complete dry passthrough for A/B comparison.
    pub bypass: bool,
}

impl Default for DspConfig {
    /// Defaults tuned for a close-talking Jabra Evolve 20 MS boom mic on a noisy BPO floor.
    fn default() -> Self {
        Self {
            hpf_cutoff_hz: 85.0,
            suppression_strength: 0.85,
            gate_enabled: true,
            gate_open_db: -34.0,
            gate_hysteresis_db: 6.0,
            vad_threshold: 0.45,
            gate_hold_ms: 180,
            gate_floor_db: -36.0,
            gate_attack_ms: 6.0,
            gate_release_ms: 120.0,
            makeup_gain_db: 0.0,
            bypass: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    Help,
    ListDevices,
    Calibrate {
        input: Option<String>,
        seconds: u32,
    },
    ProcessWav {
        input_path: PathBuf,
        output_path: PathBuf,
        dsp: DspConfig,
    },
    RunTray {
        input: Option<String>,
        output: Option<String>,
        dsp_override: Option<DspConfig>,
        hide_console: bool,
        show_dashboard: bool,
    },
    RunLive {
        input: Option<String>,
        output: Option<String>,
        auto_calibrate: bool,
        show_meter: bool,
        dsp: DspConfig,
    },
}

pub fn print_usage() {
    println!(
        "\
Noise Ditch v{} — Lightweight CPU-only BPO noise cancellation (Jabra Evolve 20 MS)

USAGE:
  noise-ditch [OPTIONS]

MODES:
  --tray                        Run in the Windows System Tray
  --dashboard                   Open the Windows dashboard (default when double-clicked)
  --cli                         Force console mode even when launched from Explorer
  --list                        List available Windows audio input/output devices
  --calibrate [SEC]             Measure room/chatter floor on mic (default 3s) and suggest threshold
  --wav-in <FILE> --wav-out <FILE>
                                Process a WAV file offline and report CPU usage / RTF
  (default in terminal)         Run live WASAPI mic -> denoiser -> virtual mic bridge

DEVICE OPTIONS:
  -i, --input <NAME>            Input mic substring (default: auto-detect 'Jabra', else system default)
  -o, --output <NAME>           Output device substring (default: auto-detect 'Noise Ditch' / 'CABLE Input')
  --auto-calibrate              Run a 3s noise-floor calibration before starting the live bridge
  --meter                       Display a lightweight live level / VAD / gate meter in the terminal

DSP OPTIONS (BPO Defaults):
  --threshold <dBFS>            Near-field gate open threshold in dBFS (default: -34.0)
  --vad <0.0..1.0>              RNNoise VAD probability threshold (default: 0.45)
  --floor <dB>                  Closed-gate attenuation in dB, e.g. -36 or -60 (default: -36.0)
  --hold <ms>                   Gate hold time after speech ends in ms (default: 180)
  --hpf <Hz>                    High-pass filter cutoff in Hz, 0 to disable (default: 85.0)
  --strength <0.0..1.0>         RNNoise suppression mix (default: 0.85 for natural voice)
  --gain <dB>                   Output makeup gain in dB (default: 0.0)
  --no-gate                     Disable near-field voice gate (HPF + RNNoise only)
  --bypass                      Dry passthrough for A/B listening tests
  -h, --help                    Show this help message
",
        env!("CARGO_PKG_VERSION")
    );
}

pub fn parse_args(launched_from_explorer: bool) -> Result<Command, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;

    let mut list_devices = false;
    let mut force_tray = false;
    let mut show_dashboard = false;
    let mut force_cli = false;
    let mut dsp_touched = false;
    let mut calibrate_only = false;
    let mut calibrate_seconds: u32 = 3;
    let mut auto_calibrate = false;
    let mut show_meter = false;
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut wav_in: Option<PathBuf> = None;
    let mut wav_out: Option<PathBuf> = None;
    let mut dsp = DspConfig::default();

    let no_args = args.is_empty();

    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Command::Help),
            "--list" => list_devices = true,
            "--tray" => force_tray = true,
            "--dashboard" => show_dashboard = true,
            "--cli" => force_cli = true,
            "--calibrate" => {
                calibrate_only = true;
                if i + 1 < args.len() && !args[i + 1].starts_with('-') {
                    if let Ok(sec) = args[i + 1].parse::<u32>() {
                        calibrate_seconds = sec.clamp(1, 30);
                        i += 1;
                    }
                }
            }
            "--auto-calibrate" => auto_calibrate = true,
            "--meter" => show_meter = true,
            "-i" | "--input" => {
                i += 1;
                input = Some(next_value(&args, i, "--input")?);
            }
            "-o" | "--output" => {
                i += 1;
                output = Some(next_value(&args, i, "--output")?);
            }
            "--wav-in" => {
                i += 1;
                wav_in = Some(PathBuf::from(next_value(&args, i, "--wav-in")?));
            }
            "--wav-out" => {
                i += 1;
                wav_out = Some(PathBuf::from(next_value(&args, i, "--wav-out")?));
            }
            "--threshold" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--threshold")?;
                dsp.gate_open_db = v.clamp(-80.0, -3.0);
                dsp_touched = true;
            }
            "--vad" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--vad")?;
                dsp.vad_threshold = v.clamp(0.0, 1.0);
                dsp_touched = true;
            }
            "--floor" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--floor")?;
                dsp.gate_floor_db = if v > 0.0 { -v } else { v }.clamp(-96.0, 0.0);
                dsp_touched = true;
            }
            "--hold" => {
                i += 1;
                let v: u32 = parse_num(&args, i, "--hold")?;
                dsp.gate_hold_ms = v.clamp(0, 2000);
                dsp_touched = true;
            }
            "--hpf" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--hpf")?;
                dsp.hpf_cutoff_hz = v.clamp(0.0, 400.0);
                dsp_touched = true;
            }
            "--strength" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--strength")?;
                dsp.suppression_strength = v.clamp(0.0, 1.0);
                dsp_touched = true;
            }
            "--gain" => {
                i += 1;
                let v: f32 = parse_num(&args, i, "--gain")?;
                dsp.makeup_gain_db = v.clamp(-24.0, 24.0);
                dsp_touched = true;
            }
            "--no-gate" => {
                dsp.gate_enabled = false;
                dsp_touched = true;
            }
            "--bypass" => {
                dsp.bypass = true;
                dsp_touched = true;
            }
            other => return Err(format!("Unknown argument: '{other}'. Use --help for usage.")),
        }
        i += 1;
    }

    if list_devices {
        return Ok(Command::ListDevices);
    }
    if calibrate_only {
        return Ok(Command::Calibrate {
            input,
            seconds: calibrate_seconds,
        });
    }
    match (wav_in, wav_out) {
        (Some(input_path), Some(output_path)) => Ok(Command::ProcessWav {
            input_path,
            output_path,
            dsp,
        }),
        (Some(_), None) | (None, Some(_)) => {
            Err("Both --wav-in and --wav-out must be provided together.".to_string())
        }
        (None, None) => {
            let show_dashboard = show_dashboard || (no_args && !force_cli && launched_from_explorer);
            if force_tray || show_dashboard {
                Ok(Command::RunTray {
                    input,
                    output,
                    dsp_override: if dsp_touched { Some(dsp) } else { None },
                    hide_console: true,
                    show_dashboard,
                })
            } else {
                Ok(Command::RunLive {
                    input,
                    output,
                    auto_calibrate,
                    show_meter,
                    dsp,
                })
            }
        }
    }
}

fn next_value(args: &[String], idx: usize, flag: &str) -> Result<String, String> {
    args.get(idx)
        .cloned()
        .ok_or_else(|| format!("Missing value for {flag}"))
}

fn parse_num<T: std::str::FromStr>(args: &[String], idx: usize, flag: &str) -> Result<T, String> {
    let raw = next_value(args, idx, flag)?;
    raw.parse::<T>()
        .map_err(|_| format!("Invalid numeric value '{raw}' for {flag}"))
}
