# Product Requirements Document (PRD) — Open Noise Blocker (Noise Ditch)

## 1. Executive Summary
**Open Noise Blocker** (repository: `noise-ditch`) is an open-source, CPU-only, ultra-lightweight Windows noise cancellation application designed specifically for **BPO / call-center environments** using **Jabra Evolve 20 MS** headsets.

It provides a **Krisp-style virtual microphone workflow** that removes background floor noise (HVAC, keyboards, mouse clicks, static) and suppresses nearby coworkers' voices between utterances—without requiring a GPU, Electron/WebView runtimes, or per-seat SaaS subscription fees.

---

## 2. Problem Statement
BPO operations face three recurring audio pain points:
1. **Background human chatter**: Agents sit 1–2 meters apart on open call-center floors, causing neighboring voices to bleed into customer calls.
2. **High per-seat SaaS costs & heavy footprints**: Commercial noise-canceling apps (e.g., Krisp, NVIDIA Broadcast) either charge recurring per-agent licenses or require dedicated GPUs / heavy Electron runtimes that slow down low-spec BPO desktops running CRMs and softphones.
3. **Headset audio quirks**: USB headsets such as the **Jabra Evolve 20 MS** frequently get unplugged during breaks, default to narrowband sample rates (`8 kHz`) or excessive Windows mic boost (`+6 dB`), and need a zero-friction, always-on solution for non-technical agents.

---

## 3. Target Users & Personas
- **BPO Call-Center Agents (Primary Users)**: Non-technical Windows 10/11 users taking live VoIP calls for 8–12 hour shifts on Teams, Genesys Cloud, Five9, Avaya, or Zoom. Need a "set-and-forget" tray icon with one-click toggle and zero lag.
- **BPO IT Administrators / Operations Leads**: Deploy software across dozens or hundreds of low-to-mid-spec workstations. Need tiny standalone executables, zero runtime dependencies, predictable CPU/RAM usage, and scriptable configuration.
- **Open-Source Contributors**: Audio/Rust developers extending the DSP pipeline, tray UI, or Windows APO/SysVAD virtual audio layer.

---

## 4. Functional Requirements

### FR-1: Real-Time Audio Capture and Virtual Microphone Routing
- Capture microphone audio via Windows WASAPI, automatically detect Jabra headsets, and send cleaned audio to VB-CABLE. The softphone selects `CABLE Output` as its microphone. Noise Ditch must never fall back to physical speakers.
- Detect active VB-CABLE endpoints during setup and open the vendor installer when the cable is missing.
- Process supported input rates of 8, 16, 44.1, and 48 kHz through the 48 kHz internal DSP.
- Reject VB-CABLE as the app's microphone even when Windows selects it as the default. Show an offline status with instructions to connect or select a physical microphone.
- Direct microphone processing through the Windows APO remains experimental.

### FR-2: BPO-Tuned Noise Cancellation Pipeline
- **High-Pass Filter (`85 Hz`)**: Remove AC hum, desk bumps, and boom-mic breath plosives.
- **Neural Denoiser (`nnnoiseless` / RNNoise)**: Suppress keyboards, clicks, fans, and hiss in 10 ms frames with configurable wet/dry vocal blend (default `85%` for natural voice harmonics).
- **BPO Near-Field Voice Gate**: Combine RNNoise VAD probability + close-mic RMS energy threshold + hysteresis (`6 dB`) + hold timer (`180 ms`) + 1-frame (`10 ms`) lookahead + smooth attack/release envelope to attenuate distant coworkers (`-36 dB` to `-60 dB`) without clipping word starts or endings.
- **Soft Peak Limiter**: Prevent hard clipping into VoIP encoders.

### FR-3: Ambient Floor Auto-Calibration
- Provide a 3-second ambient calibration mode (`--calibrate`, `--auto-calibrate`, and one-click Tray **Auto-Calibrate Room Floor**) that measures post-HPF ambient floor (`p95 + 6 dB`) and automatically applies and saves an optimal gate threshold.

### FR-4: Native Windows System Tray UI (Phase 2)
- Open the dashboard when launched from Start or double-clicked in Explorer. Autostart and `--tray` launch it with the dashboard closed.
- Display the Noise Ditch logo and a text status (**Green** = Ready, **Amber** = Paused/Calibrating, **Red** = Connecting/Offline).
- Restore the icon after Windows recreates the taskbar. Present the call status, noise cancellation toggle, and input and output readings in Overview. Use the same −96 to 0 dBFS scale for both five-second charts. Show a dash when audio is unavailable.
- Keep the signal route visible when the Overview cards stack. Let long device names wrap on separate rows. Audio Setup adds the microphone and speaker selections for Aircall.
- Use bundled Montserrat, fixed-width digits in the readings, and a saved per-user light or dark preference. Respect Windows High Contrast colors.
- Allow instant, lock-free live adjustments without restarting audio streams:
  - Toggle Noise Cancellation (ON / Bypass)
  - Toggle Near-Field BPO Gate (ON / OFF)
  - Select Suppression Strength (`70%`, `85%`, `100%`)
  - Select Gate Threshold (`-40`, `-34`, `-28`, `-24 dB`) and Closed Gate Floor (`-24`, `-36`, `-48`, `-60 dB`)
  - Trigger live 3-second room calibration
  - Toggle **Start with Windows** (`HKCU\...\Run`) and open settings folder

### FR-5: Shift Resilience & Single-Instance Safety
- **USB Hot-Plug Auto-Reconnect**: Automatically detect headset disconnection and reconnect seamlessly when plugged back in.
- **Single-Instance Guard**: Prevent duplicate copies from feeding the virtual cable simultaneously via a per-session Windows mutex (`Local\NoiseDitch_SingleInstance`).
- **Persistent Settings**: Automatically load and save preferences in `%APPDATA%\NoiseDitch\settings.ini`.

### FR-6: Diagnostics & Offline Benchmarking
- `--list`: Enumerate WASAPI input/output devices and supported sample rates.
- `--meter`: Display real-time terminal meter (`IN`, `OUT`, `VAD`, `GATE`, `xrun`).
- `--wav-in <IN> --wav-out <OUT>`: Offline WAV processing and Real-Time Factor (single-core CPU %) benchmarking.

---

## 5. Non-Functional Requirements
| Requirement | Target |
| :--- | :--- |
| **CPU Usage** | < 2% of a single core on standard x86_64 office CPUs (measured: ~0.64%) |
| **GPU Usage** | 0% (no GPU required) |
| **RAM Usage** | < 32 MB at runtime |
| **Binary Size** | < 3 MB per standalone Windows binary. The Windows x64 dashboard preview is about 2.82 MB, including both Montserrat fonts. |
| **Added Latency** | < 60 ms end-to-end (20 ms DSP + 25 ms jitter buffer + ~10 ms OS packet) |
| **Shift Stability** | 8–12 hours continuous operation with zero memory leaks and bounded clock drift (≤ 70 ms) |
| **Zero Agent Runtime Deps** | Runs on clean Windows 10/11 64-bit PCs with VB-Cable installed (no Python, .NET, Electron, or VC++ redistributable) |

---

## 6. Out of Scope (Current Release — Future Roadmap)
- Kernel-mode SysVAD virtual microphone driver (replaced by the $0 Windows APO architecture in `apo/`).
- Incoming call (far-end speaker) denoising.
- Multi-speaker voice enrollment / target speaker extraction (neural speaker diarization).
- macOS / Linux tray implementations.

---

## 7. Success Criteria
1. Agents on a noisy BPO floor using **Jabra Evolve 20 MS** headsets report clear, natural voice quality with background chatter and keyboard noise suppressed.
2. CPU utilization remains under 2% single-core during active calls with `0` steady-state audio dropouts (`xrun:0/0`).
3. Unplugging and replugging the USB headset recovers audio automatically within ~2–3 seconds without agent intervention.
4. All automated unit and integration tests pass with zero compiler warnings.

---

## 8. Governance & Related Documentation
- **Branch Protection (`main`)**: All collaborator changes must go through a Pull Request into `main` with **at least 2 approving reviews** (stale approvals dismissed on new pushes; force pushes blocked). Run `cargo test --workspace` and `cargo build --release --workspace` with `0` warnings before opening a PR.
- **Related Docs**: [README.md](../README.md) · [SYSTEMDESIGN.md](SYSTEMDESIGN.md) · [DELIVERABLES.md](DELIVERABLES.md)
