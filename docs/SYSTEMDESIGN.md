# System Design — Open Noise Blocker (BPO Edition)

## 1. Problem Statement & Design Goals

Call-center (BPO) floors create an unusually difficult acoustic environment for real-time VoIP communication:
- **Competing human speech (background babble)**: Neighboring agents sitting 1–2 meters away talk continuously in the same frequency band (80 Hz–8 kHz) as the primary speaker.
- **Transient & stationary floor noise**: Mechanical keyboards, mouse clicks, chair squeaks, and HVAC/fan hum.
- **Constrained workstation hardware**: Many BPO PCs are low-to-mid-spec Windows desktops or thin workstations without GPUs, already running CRMs, browsers, and softphones simultaneously.
- **Long continuous shifts**: The audio bridge must run reliably for 8–12 hour shifts without memory leaks, audio glitches, or clock-drift latency creep.

### Non-Functional Targets
| Metric | Target | Measured (Phase 1 MVP) |
| :--- | :--- | :--- |
| **Single-Core CPU** | < 2% on standard x86_64 CPU | **~0.64%** (RTF `0.0064` @ 48 kHz) |
| **GPU Requirement** | None (0% GPU) | **None** |
| **Binary Footprint** | < 5 MB standalone native binaries | The Windows x64 dashboard preview EXE is about **2.82 MB**, including two embedded Montserrat fonts. |
| **DSP Algorithmic Latency** | ≤ 20 ms | **20 ms** (10 ms RNNoise frame + 10 ms gate lookahead) |
| **Steady-State Heap Allocations** | Zero on audio callbacks & DSP loop | **Zero** after startup |
| **External Runtime Dependencies** | None on agent PCs (Phase 1 uses VB-Cable) | Single `.exe` + VB-Cable |

---

## 2. High-Level System Architecture

```mermaid
flowchart LR
    subgraph Hardware["Physical Hardware"]
        MIC["Jabra Evolve 20 MS\n(Boom Mic, WASAPI)"]
    end

    subgraph App["noise-ditch.exe (User-Mode Native Rust)"]
        CAP["WASAPI Capture Callback\n(Any rate/ch -> Mono f32)"]
        RB1["Lock-Free SPSC RingBuf\n(in_rb, ~200 ms cap)"]
        subgraph Worker["Dedicated DSP Worker Thread"]
            RS1["Streaming Resampler\n(-> 48 kHz)"]
            HPF["1. 85 Hz Butterworth HPF"]
            RNN["2. Pure-Rust RNNoise\n(nnnoiseless, 10 ms)"]
            GATE["3. BPO Near-Field Gate\n(VAD + RMS + 10 ms LA)"]
            LIM["4. Gain + Soft Limiter"]
            RS2["Streaming Resampler\n(48 kHz -> out_rate)"]
        end
        RB2["Lock-Free SPSC RingBuf\n(out_rb, 25 ms pre-roll,\n70 ms drift cap)"]
        PLAY["WASAPI Playback Callback\n(Mono -> Out ch/format)"]
        MET["Atomic Telemetry\n(Lock-Free Meter)"]
    end

    subgraph WindowsAudio["Windows Audio Routing"]
        VBC["VB-Cable Virtual Driver\n(CABLE Input -> CABLE Output)"]
        SOFT["VoIP Softphone\n(Teams / Genesys / Five9 / Zoom)"]
    end

    MIC --> CAP --> RB1 --> RS1 --> HPF --> RNN --> GATE --> LIM --> RS2 --> RB2 --> PLAY --> VBC --> SOFT
    GATE -.->|"Relaxed Atomics"| MET
```

---

## 3. Codebase Module Structure

| Module | Responsibility | Execution Context |
| :--- | :--- | :--- |
| `src/main.rs` | Entry point; dispatches Help, List, Calibrate, Offline WAV, and Live Bridge modes | Main thread |
| `src/config.rs` | Zero-dependency CLI parser, constants (`48 kHz`, `480` samples), BPO-tuned `DspConfig` defaults | Main thread |
| `src/audio.rs` | WASAPI device enumeration, best sample-rate negotiation, Jabra/Virtual-Cable auto-detection, 3-second calibration, `AudioSupervisor` with USB hot-plug auto-reconnect, lock-free SPSC bridge, optional terminal meter | Main thread + Supervisor + OS Audio Callbacks + DSP Worker |
| `src/dsp.rs` | Real-time 4-stage mono DSP pipeline (`BiquadHighPass`, `nnnoiseless::DenoiseState`, `NearFieldGate`, `soft_limit`) + lock-free `LiveDspControl` atomics | DSP Worker thread / Offline WAV |
| `src/resample.rs` | Zero-overhead passthrough (when `in_rate == out_rate`) or 4-point Catmull-Rom streaming resampler with cascaded 4th-order Butterworth anti-aliasing / anti-imaging filter | DSP Worker thread / Offline WAV |
| `src/settings.rs` | Zero-dependency INI persistence (`%APPDATA%\NoiseDitch\settings.ini`) | Main / Tray UI thread |
| `src/tray.rs` | Native Win32 System Tray (`Shell_NotifyIconW`, GDI programmatic status icons, context menu, `HKCU\...\Run` autostart, `Local\` single-instance mutex) | Win32 UI message loop thread |
| `src/dashboard.rs` | Native status window, device rows, theme switch, and live charts fed by the existing audio metrics | Win32 UI message loop thread |
| `src/wav.rs` | Offline WAV reader/writer (`hound`) + Real-Time Factor (RTF) CPU benchmark | Main thread |
| `src/lib.rs` | Shared library crate exporting `config`, `dsp`, `resample`, and `settings` for both `noise-ditch.exe` and `noise_ditch_apo.dll` | Shared library |
| `apo/src/lib.rs` | Pure-Rust COM Windows Capture APO (`DllMain`, `DllGetClassObject`, `DllRegisterServer`, `IAudioProcessingObject`, `IAudioProcessingObjectConfiguration`, `IAudioProcessingObjectRT`, `IAudioSystemEffects2`) | `audiodg.exe` (`NT AUTHORITY\LOCAL SERVICE`) |
| `apo/src/com_types.rs` | Exact Win32 `audioenginebaseapo.h` / `audiomediatype.h` COM vtables, GUIDs, and IEEE float format validation | `noise_ditch_apo.dll` |
| `apo/src/registry.rs` | Self-registration (`regsvr32`) for `HKCR\CLSID` and `HKLM\...\AudioProcessingObjects` | Installer / `regsvr32` |
| `scripts/install-apo.ps1` | 1-click APO installer (copies DLL, grants `LOCAL SERVICE` RX, registers COM, backs up & patches Jabra `FxProperties`, restarts `audiosrv`) | Admin PowerShell |
| `scripts/uninstall-apo.ps1` | Clean APO uninstaller (restores `FxProperties` backup, unregisters DLL, restarts `audiosrv`) | Admin PowerShell |
| `installer/NoiseDitch.iss` | Packages the tray EXE and base VB-CABLE ZIP. Runs the EXE's endpoint probe before launching the vendor setup when needed. | Inno Setup |

---

## 4. Real-Time Concurrency & Memory Model

Real-time audio threads must **never** acquire mutexes, allocate heap memory, or perform blocking I/O. The live bridge separates work across **4 isolated threads**:

1. **WASAPI Capture Thread (OS-managed high priority)**
   - Converts `F32` / `I16` / `U16` / `I32` interleaved frames into mono `f32` in `[-1.0, 1.0]`.
   - Pushes samples into lock-free `in_rb` (`ringbuf::HeapRb<f32>`).
   - Once `in_rb` holds ≥ 10 ms of input audio, calls `worker_thread.unpark()` (fast lock-free wakeup).
2. **DSP Worker Thread (`noise-blocker-dsp`)**
   - Pops available raw samples, resamples to `48 kHz`, and processes exact `480`-sample (10 ms) frames through `NoiseBlockerPipeline` using pre-allocated fixed-size arrays (`[f32; 480]`).
   - Resamples processed audio to the virtual cable's output rate and pushes into lock-free `out_rb`.
   - Parks with a `3 ms` timeout when `in_rb` is empty, keeping idle CPU near zero.
3. **WASAPI Playback Thread (OS-managed high priority)**
   - Waits until `out_rb` has accumulated a **25 ms jitter buffer pre-roll** (`prefill_samples`) before opening audio output.
   - Pops one sample per frame and duplicates mono to all output channels (`CABLE Input` is typically 2-channel stereo).
   - On a genuine underrun, records a single burst event in `AtomicU32` and briefly re-primes to prevent periodic robotic micro-stutters.
4. **Main Thread (Low priority)**
   - Sleeps `100 ms` per tick; if `--meter` is active, reads `SharedMetrics` (`AtomicU32` bit-packed `f32`s + `AtomicBool`) and renders the terminal meter without touching audio threads.
   - Handles `Ctrl+C` (`ctrlc`) for clean stream teardown and worker join.

### Dual-Clock Drift Protection (8-Hour Shift Stability)
A USB headset (Jabra Evolve 20 MS) and a virtual audio driver (VB-Cable) run on independent clocks that can drift by 10–100 ppm (~36–360 ms per hour). Without drift management, latency would grow steadily across an 8-hour shift.
- **Design**: `out_rb` has a 200 ms hard capacity, a **25 ms target jitter cushion**, and a **70 ms drift ceiling** (`max_out_buffered`). If clock drift pushes buffered output above 70 ms, the DSP worker skips pushing one 10 ms frame to snap latency back into the sweet spot instead of letting lag accumulate.

---

## 5. DSP Pipeline Design

All DSP runs at **48,000 Hz mono** in **480-sample (10 ms)** frames (`FRAME_SIZE == DenoiseState::FRAME_SIZE`, verified at compile time).

### Pre-Stage: Streaming Sample-Rate Conversion (`src/resample.rs`)
- **Passthrough**: When `in_rate == 48_000`, copies slices directly with zero filter delay or CPU cost.
- **Conversion** (e.g., `8 kHz` or `16 kHz` Jabra input → `48 kHz`):
  - Uses 4-point **Catmull-Rom cubic interpolation**.
  - Cascades two 2nd-order Butterworth low-pass filters (**4th-order, -24 dB/oct**) at `0.42 × min(in_rate, out_rate)` to suppress aliasing (downsampling) and high-frequency imaging buzz (upsampling) before RNNoise sees the signal.

### Stage 1: High-Pass Filter (`BiquadHighPass`)
- 2nd-order Butterworth HPF (`Q = 0.7071`, default `85 Hz`), implemented in Direct Form II Transposed.
- Strips low-frequency AC/HVAC rumble, desk thumps, and boom-mic breath plosives **before** both RNNoise and the gate's RMS energy detector so low-end rumble cannot falsely trigger the voice gate.

### Stage 2: Neural Speech Enhancement (`nnnoiseless` / RNNoise)
- Pure-Rust port of Xiph's RNNoise (GRU-based recurrent network operating on 22 Bark-scale frequency bands).
- **Scaling**: Converts normalized `[-1.0, 1.0]` floats to 16-bit PCM range `[-32768.0, 32767.0]` expected by RNNoise, then rescales output back to `[-1.0, 1.0]`.
- **Natural Vocal Blend**: Mixes `85%` denoised + `15%` post-HPF dry signal by default (`--strength 0.85`). This eliminates metallic over-processing on close-mic speech while Stage 3 guarantees quiet silence between utterances.
- Outputs `vad_prob ∈ [0.0, 1.0]` per 10 ms frame.

### Stage 3: BPO Near-Field Voice Gate (`NearFieldGate`)
Standard RNNoise alone cannot block a coworker speaking 1.5 m away because their voice *is* valid human speech (`vad_prob ≈ 0.8–0.95`). The near-field gate exploits the Jabra Evolve 20 MS boom mic's proximity advantage:
- **Dual-Condition Open Trigger**:
  - Opens when `(post_hpf_rms_db >= open_db && vad_prob >= vad_threshold)` **OR** `post_hpf_rms_db >= open_db + 10 dB` (safety net for sharp consonants where VAD lags).
- **Hysteresis**: Remains open while `rms_db >= open_db - 6.0 dB` (prevents chattering on natural volume dips).
- **Hold Timer**: Keeps gate open for `180 ms` (18 frames) after speech drops below the close threshold so trailing consonants (`s`, `t`, `k`) and short inter-word pauses are never chopped.
- **1-Frame (10 ms) Lookahead Buffer**: Applies the gate decision computed on frame $N$ to delayed frame $N-1$, ensuring word-initial plosives (`p`, `b`, `t`) are never clipped.
- **Smooth Per-Sample Envelope**: Exponential attack (`6 ms`) and release (`120 ms`) ramps smoothly between `1.0` (open) and `gate_floor_gain` (default `-36 dB`), avoiding harsh clicks or artificial pumping.

### Stage 4: Makeup Gain & Soft Peak Limiter
- Applies optional linear makeup gain (`--gain`), followed by a transparent ceiling limiter:
  - Linear passthrough below `0.89` (`-1 dBFS`).
  - Smooth `tanh` saturation knee from `0.89` to `0.99` ceiling so sudden laughs or mic taps never hard-clip the VoIP encoder.

### Auto-Calibration Algorithm (`--calibrate` / `--auto-calibrate`)
1. Captures `3` seconds of ambient room noise (agent silent, normal BPO floor chatter).
2. Applies the same `85 Hz` HPF used in the live pipeline.
3. Splits audio into 10 ms frames, computes RMS in dBFS, and sorts the distribution.
4. Sets recommended `gate_open_db = clamp(p95_db + 6.0, -48.0, -18.0)`, placing the trigger 6 dB above the 95th-percentile background floor.

---

## 6. Latency Budget

| Component | Latency | Notes |
| :--- | :---: | :--- |
| WASAPI Shared Capture Packet | ~10 ms | OS audio engine delivery cadence |
| RNNoise Analysis Frame | 10 ms | Fixed 480-sample frame @ 48 kHz |
| Near-Field Gate Lookahead | 10 ms | Prevents clipped word attacks |
| Output Jitter Buffer Pre-Roll | 25 ms | Absorbs USB / WASAPI callback jitter |
| **Total End-to-End Added Latency** | **~55 ms** | Well below ITU-T G.114 150 ms conversational threshold |

---

## 7. Safety & Failure-Mode Design

| Failure Mode | Built-In Mitigation |
| :--- | :--- |
| **Acoustic feedback loop** (no VB-Cable installed) | Output auto-detection **never** falls back to physical speakers; exits with a clear setup message unless `--output` is explicitly passed. |
| **Jabra locked at 8 kHz or 16 kHz** | `pick_best_input_config` requests `48 kHz` → `16 kHz` → device default; cascaded 4th-order resampler cleanly upsamples any lower rate to `48 kHz`. |
| **Sample format mismatch across Windows drivers** | Supports `F32`, `I16`, `U16`, and `I32` natively on both capture and playback streams. |
| **USB packet jitter causing robotic stutters** | 25 ms pre-roll jitter buffer + burst re-priming prevents per-sample zero-fill dropouts. |
| **Clock drift on 8–12 hour shifts** | 70 ms output buffer ceiling drops excess frames instead of growing latency unboundedly. |

---

## 8. Evolution Architecture (Phase 2 & Phase 3)

### Phase 2 (Implemented) — Native Windows System Tray App (`noise-ditch.exe`, Zero Electron/GPU)
- Win32 icons composite the bundled logo over Pandr pink. The tray adds a green, amber, or red status badge. It polls audio status every 500 ms and refreshes registration on the `TaskbarCreated` notification or after a failed registration.
- The tray tooltip, menu, and dashboard share audio status and the same noise cancellation action. While open, Overview samples the existing input and output levels every 100 ms and keeps 50 samples per trace. Both traces use −96 to 0 dBFS; they clear when audio goes offline or the dashboard closes. Closing it keeps the audio bridge running.
- The Win32 layout puts Overview and Audio Setup in a shared branded header, stacks metric cards at narrow widths, and wraps device names in the route rows. GDI loads bundled Montserrat into the process and draws the live digits with equal advances. Light and dark mode share the layout and save the theme per user.
- Windows Start opens the dashboard via `--dashboard`; autostart uses tray-only mode. The microphone picker rejects VB-CABLE even when it is the Windows default or selected by name, preventing the app from receiving its own output as input.
- Persists per-agent settings (`bypass`, `gate_enabled`, `suppression_strength`, `gate_open_db`, `gate_floor_db`, selected devices) in `%APPDATA%\NoiseDitch\settings.ini` (`src/settings.rs`).
- Live lock-free controls via `LiveDspControl` atomics (`src/dsp.rs`), USB headset hot-plug auto-reconnect via `AudioSupervisor` (`src/audio.rs`), one-click **Start with Windows** (`HKCU\...\Run\NoiseDitch`), a `Local\NoiseDitch_SingleInstance` Win32 mutex, and `scripts/setup-sound-names.ps1` to brand Windows Sound endpoints as **`Noise Ditch`** / **`Noise Ditch Microphone`**.

### Phase 3 (Experimental) — Pure-Rust Windows Audio Processing Object (`apo/` → `noise_ditch_apo.dll`)

The tray installer ships the VB-CABLE path. Windows 11 Intel SST endpoints have shown APO activation error `0x80040154`. Use the APO install and rollback scripts only for engineering checks on an isolated Windows machine.
- The intended audio path processes the capture endpoint directly, without a virtual cable.
- Implemented as a panic-free (`catch_unwind`), zero-allocation Rust `cdylib` COM DLL (`CLSID {7E4A9D12-5B3C-4F8A-9C1E-2D6B8A4F10E3}`) implementing `IAudioProcessingObject`, `IAudioProcessingObjectConfiguration`, `IAudioProcessingObjectRT`, and `IAudioSystemEffects2`.
- Runs in-place inside `audiodg.exe` (`NT AUTHORITY\LOCAL SERVICE`) at **~20 ms algorithmic latency** with no dual-clock drift, loading shared settings from `C:\ProgramData\NoiseDitch\settings.ini` (automatically mirrored by `noise-ditch.exe` when saving tray settings).
- In the lab, `scripts/install-apo.ps1` backs up endpoint `FxProperties` to `C:\ProgramData\NoiseDitch\apo-backup.json`, sets the capture effects, and restarts Windows Audio. Use `scripts/uninstall-apo.ps1` to roll back.
- Verified via PE inspection (`objdump -p`): exports `DllCanUnloadNow`, `DllGetClassObject`, `DllRegisterServer`, `DllUnregisterServer` and imports **only built-in Windows OS DLLs** (zero MinGW/VC++ runtime dependencies).
- **Operational Risks & Mitigations**:
  - *Audio engine stability*: Zero heap allocations in `APOProcess` + `catch_unwind` prevents panics from crashing `audiodg.exe`.
  - *USB port changes / major Windows updates*: Re-run `scripts/install-apo.ps1` if a new USB port creates a new endpoint GUID.
  - *Enterprise AppLocker / WDAC*: Whitelist `C:\Program Files\NoiseDitch\noise_ditch_apo.dll` via GPO or sign with an internal corporate cert.

---

## 9. Complete Tech Stack

### Core Language & Runtime
| Layer | Technology | Version / Details | Why Chosen |
| :--- | :--- | :--- | :--- |
| **Language** | **Rust** (Edition 2021) | `rustc 1.100.1` (`stable`) | Native C-level speed, memory safety without garbage collection pauses on real-time audio threads, single standalone `.exe` |
| **Build Toolchain** | **Rustup + WinLibs MinGW-w64** | `stable-x86_64-pc-windows-gnu` + `BrechtSanders.WinLibs.POSIX.MSVCRT` (`16.2.0`) | Self-contained Windows x64 compilation without requiring the 6 GB Visual Studio C++ Build Tools (MSVC toolchain also supported) |
| **Release Optimization** | Cargo `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true` | Stripped Windows x64 binary | Keeps the native app small. The earlier ~0.64% single-core figure was an offline DSP benchmark. |

### Direct Crate Dependencies (`Cargo.toml` — 6 Pure-Rust Crates)
| Crate | Version | License | Role in Project |
| :--- | :---: | :---: | :--- |
| **`cpal`** | `0.15.3` | Apache-2.0 | Low-level cross-platform audio I/O; talks directly to **Windows WASAPI** for capture & playback |
| **`nnnoiseless`** | `0.5.2` | BSD-3-Clause | 100% pure-Rust port of Xiph's **RNNoise** neural denoiser (48 kHz, 480-sample / 10 ms frames + built-in VAD) — zero C build dependencies |
| **`ringbuf`** | `0.4.8` | MIT / Apache-2.0 | Lock-free Single-Producer Single-Consumer (SPSC) ring buffers (`HeapRb<f32>`) connecting audio callbacks and DSP thread without mutexes |
| **`hound`** | `3.5.1` | Apache-2.0 | Pure-Rust WAV reader/writer for offline Jabra recording tests and Real-Time Factor (CPU %) benchmarking |
| **`ctrlc`** | `3.5.3` | MIT / Apache-2.0 | Graceful `Ctrl+C` signal handling for clean WASAPI stream shutdown |
| **`windows-sys`** | `0.61.2` | MIT / Apache-2.0 | Raw Win32 bindings (Windows-only) for `Shell_NotifyIconW` tray UI, GDI icons, `CreateMutexW` single-instance lock, and `HKCU\...\Run` autostart |

### In-House DSP & Concurrency Stack (Zero Extra Crates)
| Component | Implementation | Location |
| :--- | :--- | :--- |
| **CLI Parser** | Custom zero-dependency argument parser | `src/config.rs` |
| **High-Pass Filter** | 2nd-order Butterworth biquad (Direct Form II Transposed, 85 Hz) | `src/dsp.rs` |
| **BPO Near-Field Voice Gate** | Dual RMS + RNNoise VAD trigger, 6 dB hysteresis, 180 ms hold, 10 ms lookahead, exponential attack/release | `src/dsp.rs` |
| **Soft Peak Limiter** | Transparent linear region below `-1 dBFS` + `tanh` knee up to `0.99` | `src/dsp.rs` |
| **Streaming Resampler** | 4-point Catmull-Rom cubic interpolation + cascaded 4th-order Butterworth LPF (`-24 dB/oct`), zero-cost passthrough at `48 kHz` | `src/resample.rs` |
| **Live Telemetry** | Lock-free `AtomicU32` / `AtomicBool` shared metrics + `thread::park` / `unpark` wakeup | `src/audio.rs` |

### OS, Driver & Hardware Stack
| Layer | Technology | Role |
| :--- | :--- | :--- |
| **Host OS** | **Windows 10 / 11 (64-bit x64)** | Target BPO workstation platform |
| **OS Audio Engine** | **Windows WASAPI** (Shared Mode) | Low-latency capture from headset and playback into virtual audio cable |
| **Virtual Microphone Layer (Phase 1)** | **VB-Cable** (`VBCABLE_Driver_Pack46.zip`) | Signed Windows WDM virtual audio cable routing `CABLE Input` → `CABLE Output` for softphones |
| **Target Headset** | **Jabra Evolve 20 MS** (USB) | Close-talking boom-mic call-center headset |
| **Compatible Softphones** | **Microsoft Teams, Genesys Cloud, Five9, Avaya, Zoom, Discord** | Any Windows app that lets you choose `CABLE Output` as its microphone |

### Build & Verification Commands
```powershell
cargo test --workspace
cargo build --release --workspace
```

---

## 10. Repository Governance & Related Docs
- **Protected Branch (`main`)**: Requires Pull Requests with **2 approving reviews** and dismisses stale approvals on new commits (`cargo test --workspace` and `cargo build --release --workspace` must pass with 0 warnings before review).
- **Related Docs**: [README.md](../README.md) · [PRD.md](PRD.md) · [DELIVERABLES.md](DELIVERABLES.md)

