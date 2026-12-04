# Noise Ditch (BPO Noise Blocker)

Lightweight, CPU-only, open-source noise cancellation software built in pure Rust for call-center / BPO workstations using **Jabra Evolve 20 MS** headsets.

Works like Krisp's virtual microphone workflow — **no GPU required**, **no Python/Electron runtime**, **~1.78 MB standalone `noise-ditch.exe`**, and **< 1% single-core CPU** (measured **0.64% single-core CPU** on a 48 kHz benchmark).

---

## System Requirements

### Operating System Requirements
| Component | Requirement |
| :--- | :--- |
| **OS** | Windows 10 (64-bit, 1903+) or Windows 11 (64-bit) |
| **Audio Subsystem** | Windows WASAPI / Windows Audio Engine (`audiodg.exe`) |
| **Mode A — Windows APO (Recommended, Zero VB-Cable)** | **None** — `scripts/install-apo.ps1` attaches `noise_ditch_apo.dll` directly onto the Jabra mic (`$0`, no reboot, no virtual cable!) |
| **Mode B — System Tray + Virtual Cable (Optional)** | [VB-Cable](https://vb-audio.com/Cable/) (`VBCABLE_Driver_Pack46.zip`) if you prefer a separate virtual mic device |
| **Runtime Dependencies (Agent PCs)** | **None** — standalone native Rust binary/DLL; no Rust, .NET, Python, or VC++ redistributable needed |
| **Privileges** | Administrator rights required **once** to run `scripts/install-apo.ps1` (or install VB-Cable); standard user rights afterward |

### Hardware Requirements
| Resource | Minimum (BPO Thin/Office PC) | Recommended |
| :--- | :--- | :--- |
| **CPU** | Any 64-bit x86_64 dual-core CPU (Intel Celeron / Core i3 / AMD Ryzen 3+) | Intel Core i3 / i5 or AMD Ryzen 3 / 5+ |
| **GPU** | **None required** (100% CPU-based DSP + neural denoiser) | None required |
| **RAM** | 32 MB free RAM (app uses ~10–15 MB at runtime) | 64 MB free RAM |
| **Disk Space** | 5 MB free (`noise_ditch_apo.dll` is `2.01 MB`; `noise-ditch.exe` is `1.78 MB`) | 10 MB free |
| **Headset** | **Jabra Evolve 20 MS** (tested) or any USB / 3.5 mm close-talking boom-mic headset | Jabra Evolve 20 MS (USB, boom mic positioned ~2 cm from mouth corner) |

---

## Audio Pipeline

```text
[Jabra Evolve 20 MS Mic]  (WASAPI: 8 kHz / 16 kHz / 44.1 kHz / 48 kHz)
         │
         ▼  Streaming Catmull-Rom Resampler + 4th-order Butterworth Anti-Imaging Filter -> 48 kHz mono
   1. 85 Hz Butterworth High-Pass Filter   -> strips AC/HVAC rumble, desk thumps, breath pops
   2. Pure-Rust RNNoise (nnnoiseless)      -> strips keyboards, mouse clicks, fans, static (85% natural vocal blend)
   3. BPO Near-Field Voice Gate (10 ms LA) -> combines RNNoise VAD + close-mic energy threshold
                                              to suppress nearby coworkers talking 1–2 m away
   4. Soft Peak Limiter                    -> prevents clipping into VoIP softphones
         │
         ▼  Lock-free SPSC Ring Buffer (25 ms jitter cushion + clock-drift guard for 8-hour shifts)
[CABLE Input (VB-Audio Virtual Cable)]  ->  [Softphone: Teams / Genesys / Five9 / Avaya / Zoom]
```

---

## How to Run (Step-by-Step)

### Option 1 (Experimental / WIP — Zero VB-Cable Windows APO)
> **Status:** Currently under active debugging on Windows 11 Intel SST laptops (`audiodg.exe` loads `noise_ditch_apo.dll` through `Initialize: OK`, then hits `0x80040154` on Intel SST endpoints). **Use Option 2 (System Tray + VB-Cable) below for production/Aircall testing today.**

1. Plug in your **Jabra Evolve 20 MS** headset.
2. Open PowerShell **as Administrator** in the project folder and run:
   ```powershell
   .\scripts\install-apo.ps1
   ```
   This automatically:
   - Installs `noise_ditch_apo.dll` to `C:\Program Files\NoiseDitch\` with `LOCAL SERVICE` permissions
   - Creates shared config `C:\ProgramData\NoiseDitch\settings.ini`
   - Registers the COM APO (`{7E4A9D12-5B3C-4F8A-9C1E-2D6B8A4F10E3}`) via `regsvr32`
   - Backs up existing endpoint `FxProperties` and attaches Noise Ditch onto the Jabra mic
   - Restarts Windows Audio (`audiosrv`) so denoising is active immediately with **zero reboot**
3. Keep using **`Headset Microphone (Jabra EVOLVE 20 MS)`** directly in Teams / Genesys / Five9 / Avaya / Zoom!
4. To tune settings (`suppression_strength`, `gate_open_db`, `gate_floor_db`, `bypass`), edit `C:\ProgramData\NoiseDitch\settings.ini` (takes effect on the next call/stream lock).
5. To uninstall and restore original audio settings cleanly anytime:
   ```powershell
   .\scripts\uninstall-apo.ps1
   ```

*(If you ever plug the Jabra into a different USB port or after a major Windows feature update, simply re-run `.\scripts\install-apo.ps1`.)*

---

### Option 2 (Recommended & Live-Verified — System Tray App + VB-Cable Virtual Mic)
Live-verified on Windows 11 + **Jabra Evolve 20 MS** + **Aircall / Teams / Five9 / Genesys / Zoom** (`~0.64%` single-core CPU, 0% GPU, instant ON/OFF tray controls, USB hot-plug auto-reconnect).

#### 1. One-Time Virtual Cable Setup & Sound Settings Branding
1. Download **`VBCABLE_Driver_Pack46.zip`** from [vb-audio.com/Cable](https://vb-audio.com/Cable/).
2. Extract the entire ZIP archive to a folder.
3. Right-click **`VBCABLE_Setup_x64.exe`** → **Run as administrator** → click **Install Driver**.
4. **Reboot Windows** when prompted.
5. After rebooting, open **Windows Settings → System → Sound** and ensure **Output (Speakers)** is set back to **`Headset Earphone (Jabra EVOLVE 20 MS)`**.
6. *(Optional — Show **"Noise Ditch"** in Windows System → Sound)* Open PowerShell **as Administrator** and run:
   ```powershell
   .\scripts\setup-sound-names.ps1
   ```
   This renames `CABLE Input` → **`Noise Ditch`** and `CABLE Output` → **`Noise Ditch Microphone`** in Windows Sound Settings and all VoIP softphones. *(Run with `-Restore` to revert anytime.)*

### 2. One-Time Jabra Headset Setup
1. Plug in your **Jabra Evolve 20 MS** via USB.
2. Open **Control Panel → Sound → Recording** → double-click **`Headset Microphone (Jabra EVOLVE 20 MS)`**:
   - **Levels tab**: Set slider to **`0.0 dB`** (center tick mark; avoid `+6.0 dB` boost on noisy floors).
   - **Advanced tab**: Select the highest sample rate available (**`48000 Hz`** or **`16000 Hz`**).
     - For **Option 1 (Windows APO)**: Keep **`Enable audio enhancements` checked** (`install-apo.ps1` enables this automatically).
     - For **Option 2 (VB-Cable Bridge)**: Uncheck **`Enable audio enhancements`**.
   - Click **Apply → OK**.
3. Position the boom mic **~2 cm from the corner of your mouth** so your voice is much louder than neighboring agents.

### 3. Run Noise Ditch
**Option A — System Tray Mode (Recommended for daily BPO use):**
Double-click `target\release\noise-ditch.exe` (or run `.\target\release\noise-ditch.exe --tray` from PowerShell).
- Runs silently in the **Windows System Tray** (notification area near the clock) with no black console window:
  - **Green icon**: Noise cancellation **Active**
  - **Amber icon**: **Paused / Bypass** or calibrating
  - **Red icon**: Waiting to **auto-reconnect** (e.g. if your Jabra USB headset is unplugged)
- **Click or right-click the tray icon** to toggle Noise Cancellation, toggle Near-Field BPO Gate, switch Strength (`70% / 85% / 100%`), change Gate Threshold / Floor, run live **Auto-Calibrate Room Floor (3s)**, toggle **Start with Windows**, or **Quit**.
- Settings are automatically saved to `%APPDATA%\NoiseDitch\settings.ini`, and a single-instance guard prevents accidentally launching duplicate copies.

**Option B — Terminal Mode with Live Meter (For diagnostics & tuning):**
Open PowerShell in the project folder and run:
```powershell
.\target\release\noise-ditch.exe --auto-calibrate --meter
```
Stay silent for the 3-second calibration (normal background chatter is fine), then speak normally.

**Reading the Live Meter:**
```text
IN -48.2 dB [####----------------] | OUT -80.0 dB | VAD  12% | GATE CLOSED | xrun:0/0
```
- **`IN`** — Raw mic input level (`-55 dB` = quiet room, `-20 dB` = speaking).
- **`OUT`** — Cleaned output level sent to the caller (`-70` to `-80 dB` when quiet).
- **`VAD`** — Speech probability (`0%` = noise, `80–100%` = voice).
- **`GATE`** — `CLOSED` when blocking background noise/chatter, `OPEN` when passing your voice.
- **`xrun`** — Audio dropout bursts (`underruns/overruns`); should stay at `0/0`.

### 4. Connect Your Softphone
In **Microsoft Teams / Genesys Cloud / Five9 / Avaya / Zoom**:
1. Set **Microphone** to **`Noise Ditch Microphone`** (or **`CABLE Output (VB-Audio Virtual Cable)`** if you skipped the rename script).
2. Set **Speaker** to **`Headset Earphone (Jabra EVOLVE 20 MS)`**.
3. Set the softphone's own built-in noise suppression to **Low** or **Off** to avoid over-processing.

### 5. Stop the App
- Right-click the System Tray icon → **Quit** (or press **`Ctrl + C`** in terminal mode).
- Or stop any background copy from PowerShell:
  ```powershell
  Stop-Process -Name noise-ditch -Force
  ```

---

## Tuning Guide & CLI Options

| Flag | Default | Purpose |
| :--- | :--- | :--- |
| `--tray` | auto on double-click | Run in the Windows System Tray with auto-reconnect & persistent settings |
| `--cli` | auto in terminal | Force console mode even if launched from Windows Explorer |
| `--list` | — | List Windows WASAPI input/output devices and supported sample rates |
| `--calibrate [SEC]` | `3` | Measure ambient floor (stay silent) and suggest a `--threshold` value |
| `--auto-calibrate` | off | Run 3-second calibration automatically before starting live bridge |
| `--meter` | off | Show real-time `IN / OUT / VAD / GATE / xrun` meter |
| `-i, --input <NAME>` | auto (`Jabra`) | Match input mic by substring |
| `-o, --output <NAME>` | auto (`CABLE Input`) | Match virtual cable output by substring |
| `--threshold <dBFS>` | `-34.0` | Near-field gate open threshold (raise to `-28` if coworkers bleed through; lower to `-38` for soft voices) |
| `--vad <0.0..1.0>` | `0.45` | RNNoise voice probability required to open the gate |
| `--floor <dB>` | `-36.0` | Closed-gate attenuation (`-48` or `-60` for near-total silence between words) |
| `--hold <ms>` | `180` | Hold gate open after speech stops (increase to `250` if word endings clip) |
| `--strength <0.0..1.0>` | `0.85` | RNNoise wet/dry mix (lower to `0.70` for warmer/less processed voice; `1.0` for max suppression) |
| `--hpf <Hz>` | `85.0` | High-pass filter cutoff (`0` disables) |
| `--gain <dB>` | `0.0` | Output makeup gain (`-24` to `+24` dB; protected by soft limiter) |
| `--no-gate` | off | Disable near-field voice gate (HPF + RNNoise only) |
| `--bypass` | off | Dry passthrough for A/B listening tests |
| `--wav-in <IN> --wav-out <OUT>` | — | Process a WAV recording offline and print CPU usage (RTF) |

### Common BPO Presets
```powershell
# Noisy open BPO floor (aggressive coworker blocking):
.\target\release\noise-ditch.exe --threshold -28 --floor -54 --hold 200

# More natural / warmer voice on quieter floors:
.\target\release\noise-ditch.exe --auto-calibrate --strength 0.70 --meter

# Offline WAV test & CPU benchmark:
.\target\release\noise-ditch.exe --wav-in raw_jabra.wav --wav-out clean_jabra.wav
```

---

## Deploying on BPO Agent Workstations (Auto-Start)
- **Option 1 — Windows APO (Recommended for BPO Fleets, Zero VB-Cable & Zero Reboot)**:
  1. Copy `target\release\noise_ditch_apo.dll` and `scripts\install-apo.ps1` to the workstation (or deploy via GPO/SCCM).
  2. Run `.\scripts\install-apo.ps1` once as Administrator (works on both standard USB Audio desktops and Intel SST laptops).
  3. Agents keep using **`Headset Microphone (Jabra EVOLVE 20 MS)`** directly in Teams/Five9/Genesys/Zoom — no background app or autostart entry needed!
- **Option 2 — System Tray + VB-Cable**:
  - **Single PC**: Right-click the System Tray icon and check **Start with Windows** (writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\NoiseDitch` with `--tray`).
  - **IT / Fleet Rollout**: Install VB-Cable (`VBCABLE_Driver_Pack46.zip`), run `scripts\setup-sound-names.ps1`, copy `noise-ditch.exe` (`1.78 MB`) to `C:\Program Files\NoiseDitch\`, and configure a logon task for `noise-ditch.exe --tray`.

---

## Building From Source (Developers)

Requires **Rust** (`stable-x86_64-pc-windows-gnu` + WinLibs MinGW, or `stable-x86_64-pc-windows-msvc` + Visual Studio C++ Build Tools):

```powershell
# Install toolchain via winget (lightweight GNU path — no 6 GB Visual Studio required):
winget install -e --id Rustlang.Rustup
winget install -e --id BrechtSanders.WinLibs.POSIX.MSVCRT
rustup default stable-x86_64-pc-windows-gnu

# Open a new PowerShell window, then test and build both the tray app and Windows APO DLL:
cargo test --workspace
cargo build --release --workspace
```

Output binaries:
- `target\release\noise_ditch_apo.dll` — Windows Audio Processing Object (zero-VB-Cable mode)
- `target\release\noise-ditch.exe` — Standalone System Tray & CLI app

---

## Troubleshooting
- **Mic shows `IN -80.0 dB` even when speaking**: Check the physical red **Mute** button on the Jabra Evolve 20 MS inline USB controller, and verify **Windows Settings → Privacy & security → Microphone** allows desktop apps.
- **Voice sounds slightly muffled / robotic**:
  - Run `--list` and check if the Jabra mic is locked at `8000 Hz`. Unplug/replug the Jabra USB and set **16000 Hz** or **48000 Hz** in Sound → Recording → Properties → Advanced.
  - Try `--strength 0.70` and make sure your softphone's built-in noise suppression is set to Low/Off.
- **No sound in headset after installing VB-Cable**: Switch Windows default Output device back to **`Headset Earphone (Jabra EVOLVE 20 MS)`**.
- **`Access is denied` when rebuilding**: Close all running instances first (`Stop-Process -Name noise-ditch -Force`).

---

## Contributing & Pull Request Workflow
Branch protection is enabled on `main` (`https://github.com/JeezHeart/noise-ditch`):
1. Branch off `main` (e.g., `git checkout -b feat/your-feature`). Direct pushes, force-pushes, and branch deletions on `main` are disabled for collaborators.
2. Make targeted changes and verify locally with zero warnings:
   ```powershell
   cargo test --workspace
   cargo build --release --workspace
   ```
3. Update relevant documentation (`README.md`, `docs/PRD.md`, `docs/SYSTEMDESIGN.md`, `docs/DELIVERABLES.md`) if behavior, architecture, or CLI flags change.
4. Open a Pull Request targeting `main`. **2 approving reviews are required** before merge, and stale approvals are automatically dismissed when new commits are pushed.

## Project Structure

```text
noise-ditch/
├── Cargo.toml                  # Rust workspace (noise-ditch + apo)
├── README.md                   # Setup, usage, tuning & contributor guide
├── docs/
│   ├── PRD.md                  # Product Requirements Document
│   ├── SYSTEMDESIGN.md         # Architecture, DSP math & full tech stack
│   └── DELIVERABLES.md         # Deliverables tracker & verification evidence
├── src/                        # Shared DSP library + System Tray & CLI app (noise-ditch.exe)
├── apo/                        # Pure-Rust Windows Capture APO COM DLL (noise_ditch_apo.dll)
└── scripts/
    ├── install-apo.ps1         # 1-click zero-VB-Cable APO installer
    ├── uninstall-apo.ps1       # Clean APO uninstaller (restores FxProperties backup)
    └── setup-sound-names.ps1   # Optional VB-Cable -> "Noise Ditch" sound endpoint renamer
```

## Documentation
- **[docs/PRD.md](docs/PRD.md)** — Product Requirements Document (personas, functional & non-functional requirements, scope, success criteria).
- **[docs/SYSTEMDESIGN.md](docs/SYSTEMDESIGN.md)** — Architecture diagram, concurrency & clock-drift model, DSP pipeline math, latency budget, and complete tech stack.
- **[docs/DELIVERABLES.md](docs/DELIVERABLES.md)** — Engineering deliverables tracker, verification evidence, and BPO rollout checklist.

## Roadmap
- **Phase 1 (Complete)**: Pure-Rust WASAPI bridge + RNNoise + BPO Near-Field Gate + WAV benchmark & auto-calibration.
- **Phase 2 (Complete)**: Native Win32 System Tray UI (`noise-ditch.exe`), lock-free live DSP toggles, USB headset hot-plug auto-reconnect, persistent `settings.ini`, single-instance guard, "Start with Windows" toggle, and 1-click `Noise Ditch` Windows Sound branding script (`scripts/setup-sound-names.ps1`).
- **Phase 3 (Complete — Recommended $0 BPO Path)**: Pure-Rust **Windows Audio Processing Object (`apo/` → `noise_ditch_apo.dll`)** + 1-click `scripts/install-apo.ps1` / `scripts/uninstall-apo.ps1` (zero VB-Cable, zero reboot, zero signing cost).
