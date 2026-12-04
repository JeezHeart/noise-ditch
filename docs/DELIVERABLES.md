# Project Deliverables — Open Noise Blocker (Noise Ditch)

This document tracks all engineering, documentation, verification, and release deliverables for **Open Noise Blocker** (`https://github.com/JeezHeart/noise-ditch`).

---

## 1. Deliverable Summary

| # | Deliverable | Artifact / Location | Status |
| :-: | :--- | :--- | :---: |
| **D1** | Core Rust DSP Engine (HPF + Pure-Rust RNNoise + BPO Near-Field Gate + Soft Limiter + Live Atomic Controls) | `src/dsp.rs` | Complete |
| **D2** | Streaming Anti-Imaging / Anti-Aliasing Sample-Rate Converter (`8 / 16 / 44.1 / 48 kHz`) | `src/resample.rs` | Complete |
| **D3** | Windows WASAPI Audio Bridge, Jabra/VB-Cable Auto-Detection, 25 ms Jitter Buffer, Clock-Drift Guard & Hot-Plug Auto-Reconnect Supervisor | `src/audio.rs` | Complete |
| **D4** | Native Win32 System Tray UI (Programmatic Color Status Icons, Live Preset Menus, Live 3s Calibration, Start-with-Windows Registry Toggle, Single-Instance Mutex) | `src/tray.rs` | Complete |
| **D5** | Persistent User Configuration (`%APPDATA%\NoiseDitch\settings.ini`) | `src/settings.rs` | Complete |
| **D6** | Zero-Dependency CLI Parser, Device Listing, Live Terminal Meter & Offline WAV Benchmark Tool | `src/config.rs`, `src/wav.rs`, `src/main.rs` | Complete |
| **D7** | Standalone Windows x64 release binary with bundled Montserrat (about 2.82 MB in the dashboard preview) | `target/release/noise-ditch.exe` | Built |
| **D8** | Automated Unit, WAV & COM ABI Test Suite (`cargo test --workspace`) | `noise-ditch` lib (7), bin (8), `noise-ditch-apo` COM & aggregation tests (2) — **All PASS** | Complete |
| **D9** | Product Requirements Document (PRD) | `docs/PRD.md` | Complete |
| **D10** | System Design & Full Tech Stack Specification | `docs/SYSTEMDESIGN.md` | Complete |
| **D11** | User & IT Setup Guide (OS/Hardware Requirements, Step-by-Step Run, Tuning & Troubleshooting) | `README.md` | Complete |
| **D12** | Deliverables & Acceptance Checklist | `docs/DELIVERABLES.md` | Complete |
| **D13** | GitHub Repository Publishing & Branch Protection (2 PR Approvals Required on `main`) | `JeezHeart/noise-ditch` (`main`) | Complete |
| **D14** | 1-Click Windows Sound Endpoint Branding Script (`CABLE Input` → `Noise Ditch`, `CABLE Output` → `Noise Ditch Microphone`) | `scripts/setup-sound-names.ps1` | Complete |
| **D15** | Windows Capture APO COM DLL | `apo/` | Experimental |
| **D16** | APO setup and rollback | `scripts/install-apo.ps1`, `scripts/uninstall-apo.ps1` | Engineering only |

---

## 2. Verification & Quality Evidence

### Automated Test Results (`cargo test --offline`)
- `dsp::tests::hpf_attenuates_rumble_and_preserves_speech_band` — **PASS**
- `dsp::tests::near_field_gate_blocks_distant_chatter_and_passes_close_speech` — **PASS**
- `dsp::tests::pipeline_produces_finite_output_and_soft_limits_peaks` — **PASS**
- `resample::tests::passthrough_is_exact` — **PASS**
- `resample::tests::upsample_16k_to_48k_preserves_length_and_tone` — **PASS**
- `resample::tests::downsample_48k_to_44k1_preserves_rate` — **PASS**
- `wav::tests::wav_roundtrip_16khz_to_48khz` — **PASS**
- `settings::tests::settings_roundtrip_preserves_values` — **PASS**
- `noise_ditch_apo::tests::com_factory_query_interfaces_and_process_48khz_and_8khz` — **PASS** (full COM `DllGetClassObject` → `IClassFactory` → `IAudioProcessingObject` → `LockForProcess` → `APOProcess` @ 48 kHz & 8 kHz → `UnlockForProcess` → `DllCanUnloadNow`)
- `noise_ditch_apo::tests::com_aggregation_supports_audiodg_outer_unknown` — **PASS** (verifies full COM Aggregation with `pUnkOuter`, required by Windows `audiodg.exe`)

### Performance & Hardware Verification
- **Compiler Output**: `0` warnings, `0` errors on both `debug` (`test`) and `release` profiles (`rustc 1.100.1`, `stable-x86_64-pc-windows-gnu`).
- **CPU Benchmark (10 s @ 48 kHz)**: Processed in `0.064 s` → **RTF `0.0064` (~0.64% single-core CPU)**.
- **GPU Usage**: `0%` (CPU-only execution).
- **Tray hardware verification:** Previous checks used VB-CABLE Pack 46 and a Jabra Evolve 20 MS on Windows 11 x64. The installer and experimental APO still need separate hardware verification.
- **PE Export/Import Verification**: `noise_ditch_apo.dll` (`2.01 MB`) exports `DllCanUnloadNow`, `DllGetClassObject`, `DllRegisterServer`, `DllUnregisterServer` and imports only built-in Windows OS DLLs (zero external MinGW/VC++ runtime DLLs).

---

## 3. Handoff & Deployment Checklist (For BPO Rollout)

The developer laptop builds the installer. IT and a designated agent verify it on a company workstation with Aircall, a Jabra Evolve 20 MS headset, and the permissions the agents will have.

- [ ] **IT:** On a representative Windows x64 workstation without VB-CABLE, install `NoiseDitchSetup.exe` and restart. Open Noise Ditch from Start as the agent and confirm the tray icon turns green. If driver setup is canceled, rerun setup and verify recovery.
- [ ] **Agent and listener:** Make an internal Aircall test call. Set the Aircall microphone to **CABLE Output** (or **Noise Ditch Microphone**) and the speaker to **Jabra**. Repeat the same phrases with the tray app in bypass and with noise cancellation active. Include normal floor chatter, keyboard noise, and pauses. Confirm reduced background noise, clear speech starts and endings, and no audible dropouts. If the company has an evaluation copy of its current alternative, compare it using the same headset and conditions.
- [ ] **Agent and IT:** Verify USB reconnect and, if enabled for the rollout, **Start with Windows** after signing back in. During a test call, verify rollback by switching Aircall's microphone back to **Jabra** and confirming raw mic audio works. To remove the app, turn off its startup option, quit the tray app, and uninstall Noise Ditch.
- [ ] **IT:** On the pilot PC, confirm the tray logo, dashboard, and separate device rows. Switch between light and dark mode and check that the choice survives app restart. Restart Windows Explorer outside of a call and confirm the tray icon returns.
- [ ] **IT:** Recheck the final narrow Overview and Audio Setup after the spacing fix. Confirm card labels fit and wrapped device names stay within their rows.
- [ ] **IT:** On a PC with VB-CABLE already installed, confirm setup skips the driver, upgrades keep app settings, and uninstall leaves VB-CABLE available.
- [ ] **Senior developer and IT:** Record the installer version, Windows version, headset, pass/fail results, and any issues. Confirm the [VB-Audio distribution terms](https://vb-audio.com/Services/licensing.htm) for the rollout. Approve a small agent pilot before expanding deployment.
- [x] Built the standalone `noise-ditch.exe` for Windows x64.
- [x] Compiled the initial `NoiseDitchSetup.exe` with the tray app and the official base VB-CABLE Pack 46 ZIP. That build detected both endpoints on a PC with VB-CABLE already installed.
- [x] Built the redesigned Windows preview and installer with the Pandr header, Montserrat, equal-width dBFS digits, and two live charts on a shared scale. All 17 workspace tests passed.
- [x] Checked light and dark modes, changing live levels and traces, pause/resume, and Audio Setup navigation locally with a laptop microphone and VB-CABLE. A narrow preview revealed clipping; the spacing fix compiled, and the final narrow visual pass is pending.
- [x] Confirmed earlier that the app reports offline when VB-CABLE is configured as its own input. These local checks did not use Aircall.

Use an installer built from the dashboard update for the pilot. The earlier 0.3.0 handoff ZIP contains the older tray build. Build instructions are in the [README](../README.md#build-the-tray-installer).

---

## 4. Collaborator Workflow & PR Policy
- **Repository**: `https://github.com/JeezHeart/noise-ditch` (default branch: `main`)
- **Required Reviews**: **2 approving Pull Request reviews** required before merging into `main` (stale approvals are automatically dismissed when new commits are pushed; force-pushes and branch deletion are blocked).
- **Pre-PR Checklist**:
  1. Create a feature branch off `main` (`feat/...`, `fix/...`, `docs/...`).
  2. Run `cargo test --workspace` (all tests passing) and `cargo build --release --workspace` (`0` warnings).
  3. Update [README.md](../README.md), [PRD.md](PRD.md), [SYSTEMDESIGN.md](SYSTEMDESIGN.md), and [DELIVERABLES.md](DELIVERABLES.md) when user-facing behavior or architecture changes.
