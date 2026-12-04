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
| **D5** | Persistent User Configuration (`%APPDATA%\OpenNoiseBlocker\settings.ini`) | `src/settings.rs` | Complete |
| **D6** | Zero-Dependency CLI Parser, Device Listing, Live Terminal Meter & Offline WAV Benchmark Tool | `src/config.rs`, `src/wav.rs`, `src/main.rs` | Complete |
| **D7** | Standalone Optimized Windows x64 Release Binary (`noise-ditch.exe`, `1.78 MB`, CPU-only, Zero GPU/Runtime Deps) | `target/release/noise-ditch.exe` | Complete |
| **D8** | Automated Unit, WAV & COM ABI Test Suite (`cargo test --workspace`) | `noise-ditch` lib (7), bin (8), `noise-ditch-apo` COM & aggregation tests (2) — **All PASS** | Complete |
| **D9** | Product Requirements Document (PRD) | `docs/PRD.md` | Complete |
| **D10** | System Design & Full Tech Stack Specification | `docs/SYSTEMDESIGN.md` | Complete |
| **D11** | User & IT Setup Guide (OS/Hardware Requirements, Step-by-Step Run, Tuning & Troubleshooting) | `README.md` | Complete |
| **D12** | Deliverables & Acceptance Checklist | `docs/DELIVERABLES.md` | Complete |
| **D13** | GitHub Repository Publishing & Branch Protection (2 PR Approvals Required on `main`) | `JeezHeart/noise-ditch` (`main`) | Complete |
| **D14** | 1-Click Windows Sound Endpoint Branding Script (`CABLE Input` → `Noise Ditch`, `CABLE Output` → `Noise Ditch Microphone`) | `scripts/setup-sound-names.ps1` | Complete |
| **D15** | Pure-Rust Windows Capture APO COM DLL (`2.01 MB`, OS-DLL-only imports, Zero-VB-Cable, In-Place Jabra Denoising inside `audiodg.exe`, Panic-Free & Zero-Alloc) | `apo/` → `target/release/noise_ditch_apo.dll` | Complete |
| **D16** | 1-Click Windows APO Installer & Clean Uninstaller (Intel SST + Standard USB Detection, Automatic `FxProperties` Backup & Restore, Zero Reboot) | `scripts/install-apo.ps1`, `scripts/uninstall-apo.ps1` | Complete |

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
- **Live Hardware Verification**: Verified on Windows 11 x64 (Intel Smart Sound Technology USB offload) with **Jabra EVOLVE 20 MS** — both Mode A (1-click Windows APO attached directly to `Headset Microphone (Jabra EVOLVE 20 MS)` with zero VB-Cable) and Mode B (`noise-ditch.exe` + VB-Cable Pack 46).
- **PE Export/Import Verification**: `noise_ditch_apo.dll` (`2.01 MB`) exports `DllCanUnloadNow`, `DllGetClassObject`, `DllRegisterServer`, `DllUnregisterServer` and imports only built-in Windows OS DLLs (zero external MinGW/VC++ runtime DLLs).

---

## 3. Handoff & Deployment Checklist (For BPO Rollout)
- [x] Source code, `Cargo.lock`, `.gitignore`, and documentation committed to `main` on GitHub.
- [x] Branch protection enabled on `main` requiring **2 approving Pull Request reviews**.
- [x] Standalone `open-noise-blocker.exe` built and verified for Windows 10/11 64-bit.
- [x] Windows APO (`noise_ditch_apo.dll`) + 1-click installer/uninstaller (`scripts/install-apo.ps1`, `scripts/uninstall-apo.ps1`) built and COM-tested (zero VB-Cable, zero reboot, $0 signing cost).
- [ ] *(IT Rollout)* Deploy `noise_ditch_apo.dll` + `scripts/install-apo.ps1` via GPO/SCCM across pilot BPO floor seats.

---

## 4. Collaborator Workflow & PR Policy
- **Repository**: `https://github.com/JeezHeart/noise-ditch` (default branch: `main`)
- **Required Reviews**: **2 approving Pull Request reviews** required before merging into `main` (stale approvals are automatically dismissed when new commits are pushed; force-pushes and branch deletion are blocked).
- **Pre-PR Checklist**:
  1. Create a feature branch off `main` (`feat/...`, `fix/...`, `docs/...`).
  2. Run `cargo test --workspace` (all tests passing) and `cargo build --release --workspace` (`0` warnings).
  3. Update [README.md](../README.md), [PRD.md](PRD.md), [SYSTEMDESIGN.md](SYSTEMDESIGN.md), and [DELIVERABLES.md](DELIVERABLES.md) when user-facing behavior or architecture changes.
