![Noise Ditch, CPU-only microphone noise cancellation for Windows and call center teams](docs/noise-ditch-banner.svg)

# Noise Ditch (BPO Noise Blocker)

Lightweight, CPU-only, open-source noise cancellation software built in pure Rust for call-center / BPO workstations using **Jabra Evolve 20 MS** headsets.

Noise Ditch sends cleaned microphone audio to your softphone through VB-CABLE. It runs on the CPU and needs no Python or Electron runtime.

**Pilot status:** Light and dark modes, live levels, pause/resume, and Audio Setup were checked locally using a laptop microphone and VB-CABLE. Final narrow-window visuals, a clean install, and a Jabra test call in Aircall are still pending.

---

## System Requirements

### Operating System Requirements
| Component | Requirement |
| :--- | :--- |
| **OS** | Windows 10 (64-bit, 1903+) or Windows 11 (64-bit) |
| **Audio Subsystem** | Windows WASAPI / Windows Audio Engine (`audiodg.exe`) |
| **Virtual microphone** | [VB-CABLE](https://vb-audio.com/Cable/), bundled with `NoiseDitchSetup.exe` |
| **App runtime** | Standalone native Windows app |
| **Privileges** | Administrator rights for setup and uninstall. Daily use runs with standard user rights. |

### Hardware Requirements
| Resource | Minimum (BPO Thin/Office PC) | Recommended |
| :--- | :--- | :--- |
| **CPU** | Any 64-bit x86_64 dual-core CPU (Intel Celeron / Core i3 / AMD Ryzen 3+) | Intel Core i3 / i5 or AMD Ryzen 3 / 5+ |
| **GPU** | **None required** (100% CPU-based DSP + neural denoiser) | None required |
| **RAM** | 32 MB free RAM (app uses ~10–15 MB at runtime) | 64 MB free RAM |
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
[CABLE Input]  ->  [CABLE Output (virtual microphone)]  ->  [Softphone]
```

---

## How to Run (Step-by-Step)

### 1. Install Noise Ditch

1. Open `NoiseDitchSetup.exe` and approve the administrator prompt.
2. If VB-Audio Setup opens, select **Install Driver**. Restart Windows after Noise Ditch Setup finishes. If you canceled driver setup, rerun Noise Ditch Setup.
3. In **Settings → System → Sound**, confirm your Jabra headset is the Windows output device.

The [release checklist](docs/DELIVERABLES.md#3-handoff--deployment-checklist-for-bpo-rollout) tracks installer verification.

### 2. One-Time Jabra Headset Setup
1. Plug in your **Jabra Evolve 20 MS** via USB.
2. Open **Control Panel → Sound → Recording** → double-click **`Headset Microphone (Jabra EVOLVE 20 MS)`**:
   - **Levels tab**: Set slider to **`0.0 dB`** (center tick mark; avoid `+6.0 dB` boost on noisy floors).
   - **Advanced tab**: Select the highest sample rate available (**`48000 Hz`** or **`16000 Hz`**).
     - Uncheck **Enable audio enhancements** if Windows exposes that option.
   - Click **Apply → OK**.
3. Position the boom mic **~2 cm from the corner of your mouth** so your voice is much louder than neighboring agents.

### 3. Run Noise Ditch
Open **Noise Ditch** from Start to see the dashboard. Leave the app running during calls.
- Runs silently in the **Windows System Tray** (notification area near the clock) with no black console window:
  - **Green badge:** Ready. Noise cancellation is on.
  - **Amber badge:** Calibrating or paused. When paused, microphone audio passes through unfiltered.
  - **Red badge:** Connecting or audio offline. Check your headset and VB-CABLE if red persists.
- Click the tray logo to open the dashboard. **Overview** shows the call status, noise cancellation control, and two five-second charts on the same −96 to 0 dBFS scale. The cards stack in a narrow window, and **Signal Route** keeps the connected devices visible. Open **Audio Setup** for the device choices in Aircall.
- Light and dark mode are available from the button at the top right. New installations default to dark, and Noise Ditch remembers your choice.
- The dashboard bundles Montserrat Regular and Bold and uses equal-width digits for the live dBFS readings. The font is loaded only for Noise Ditch. [Montserrat font license](assets/fonts/montserrat/OFL.txt)
- Right-click the tray logo for quick controls, strength and gate presets, room calibration, **Start with Windows**, and **Quit**. Closing the dashboard returns Noise Ditch to the tray so it can keep processing the call.
- If the logo is missing, check **Show hidden icons** near the clock. Noise Ditch attempts to restore its icon when Windows recreates the taskbar.
- Settings are automatically saved to `%APPDATA%\NoiseDitch\settings.ini`, and a single-instance guard prevents accidentally launching duplicate copies.

**Terminal diagnostics:** Close the tray app first. From the project folder, run:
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
In **Aircall** or your softphone:
1. Set **Microphone** to **`CABLE Output (VB-Audio Virtual Cable)`** or **`Noise Ditch Microphone`** if the device was renamed.
2. Set **Speaker** to **`Headset Earphone (Jabra EVOLVE 20 MS)`**.
3. Set the softphone's own built-in noise suppression to **Low** or **Off** to avoid over-processing.

### 5. Stop or uninstall

Right-click the tray icon and choose **Quit**. To uninstall, turn off **Start with Windows** in the tray menu first if you enabled it, quit the app, then remove **Noise Ditch** from **Installed apps**. Uninstall leaves VB-CABLE and your saved Noise Ditch settings on the PC.

---

## Tuning Guide & CLI Options

| Flag | Default | Purpose |
| :--- | :--- | :--- |
| `--tray` | off | Start Noise Ditch in the tray with the dashboard closed |
| `--dashboard` | auto on double-click | Open the dashboard, or bring it forward if Noise Ditch is already running |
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

## Deploying to BPO workstations

Use `NoiseDitchSetup.exe` for the tray app and VB-CABLE. For IT-managed setup, preinstall VB-CABLE and restart before running Noise Ditch Setup silently. Agents can enable **Start with Windows** from the tray once setup is complete.

VB-CABLE is donationware from [VB-Audio](https://vb-audio.com/Cable/). Confirm the [VB-Audio distribution terms](https://vb-audio.com/Services/licensing.htm) for your deployment before distributing the bundled installer. For a commercial build, use an [Inno Setup commercial license](https://jrsoftware.org/isorder.php).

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
- `target\release\noise_ditch_apo.dll` — Experimental Windows Audio Processing Object for engineering builds
- `target\release\noise-ditch.exe` — Standalone System Tray & CLI app

---

### Build the tray installer

With [Inno Setup 6.7.3 or later](https://jrsoftware.org/inno-setup/downloads) and the official, unchanged [base VB-CABLE Pack 46 ZIP](https://vb-audio.com/Cable/), run from the repo root:

```powershell
.\scripts\build-installer.ps1 -InnoCompiler 'C:\path\to\ISCC.exe' -CableZip 'C:\path\to\VBCABLE_Driver_Pack46.zip'
```

The output is `target\installer\NoiseDitchSetup.exe`. Pass `-RustTarget x86_64-pc-windows-msvc` if you build with MSVC. The installer bundles the vendor package for offline use and opens the vendor's interactive driver setup when needed. It packages the tray app and leaves APO deployment separate.

## Troubleshooting
- **Audio offline when VB-CABLE is the Windows default input**: Plug in the Jabra or select a physical microphone in **Settings → System → Sound → Input**. Keep **CABLE Output** selected as the microphone inside Aircall. Noise Ditch rejects VB-CABLE as its own input to prevent an audio loop.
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
├── installer/                  # Windows tray installer definition
├── src/                        # Shared DSP library + System Tray & CLI app (noise-ditch.exe)
├── apo/                        # Pure-Rust Windows Capture APO COM DLL (noise_ditch_apo.dll)
└── scripts/
    ├── build-installer.ps1     # Build NoiseDitchSetup.exe
    ├── install-apo.ps1         # Experimental APO setup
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
- **Experimental APO:** Direct microphone processing is in development. See the [engineering notes](docs/SYSTEMDESIGN.md).
