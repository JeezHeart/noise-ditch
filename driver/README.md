# Phase 3: Noise Ditch Custom Virtual Audio Driver (Windows SysVAD Scaffold)

This directory scaffolds the **Phase 3 custom Windows Virtual Microphone Driver** that completely replaces VB-Cable so Windows **System → Sound** and VoIP softphones natively display:

- **Input (Microphone)**: `Noise Ditch Microphone (Noise Ditch Virtual Audio)`
- **Output (Speaker list)**: *Hidden / clean* — the user-mode `noise-ditch.exe` engine feeds cleaned 48 kHz mono PCM directly into the kernel driver over `IOCTL_NOISEDITCH_WRITE_PCM` (defined in `include/shared_protocol.h`), just like Krisp.

---

## Why This Is Phase 3 (Signing Requirement)
Windows 10/11 x64 enforces Kernel-Mode Code Signing (KMCS) for `.sys` audio drivers:
- **Local Development / Lab Testing**: Free — install the **Windows Driver Kit (WDK)** and enable Test Signing (`bcdedit /set testsigning on`) with a self-signed dev cert.
- **Production BPO Fleet Rollout**: Requires an **EV Code Signing Certificate** + **Microsoft Partner Center WHQL Attestation Signing** (~$300–$500/yr) so the driver installs silently on corporate Windows 10/11 workstations without Test Signing mode.

Until a signed production `.sys` is built, Phase 1–2 uses signed **VB-Cable** + `scripts/setup-sound-names.ps1` to display **`Noise Ditch`** and **`Noise Ditch Microphone`** in Windows Sound Settings immediately at zero cost.

---

## Architecture

```text
[Jabra Evolve 20 MS Mic]
        │  WASAPI Capture (48 kHz)
        ▼
[noise-ditch.exe (User-Mode Rust DSP + Tray UI)]
        │  DeviceIoControl(IOCTL_NOISEDITCH_WRITE_PCM) -> 480-sample (10 ms) mono PCM frames
        ▼
[NoiseDitchVAD.sys (Kernel-Mode PortCls / SysVAD WaveRT Miniport)]
        │  Ring Buffer -> WaveRT Capture Pin (48 kHz, 16-bit / 32-bit float mono)
        ▼
[Windows Audio Engine] -> "Noise Ditch Microphone (Noise Ditch Virtual Audio)"
        │
        ▼
[Teams / Genesys Cloud / Five9 / Avaya / Zoom]
```

---

## Included Files
- `NoiseDitchVAD.inf` — Windows 10/11 x64 installation INF registering `ROOT\NoiseDitchVAD` and friendly device names (`Noise Ditch Virtual Audio` / `Noise Ditch Microphone`).
- `include/shared_protocol.h` — Shared C/Rust IOCTL & PCM frame contract between `noise-ditch.exe` and `NoiseDitchVAD.sys`.

---

## How to Build the Driver (When Ready for Phase 3)
1. Install **Visual Studio 2022** ("Desktop development with C++" + Spectre-mitigated libs) and the matching **Windows 11 SDK + WDK**.
2. Clone Microsoft's official MIT-licensed **SysVAD** reference sample:
   ```powershell
   git clone https://github.com/microsoft/Windows-driver-samples.git
   ```
   Use `audio/sysvad/TabletAudioSample` as the PortCls WaveRT miniport base, keeping only the Microphone Array / Capture WaveRT pin and replacing the sine-wave test generator with a ring buffer fed by `include/shared_protocol.h` (`IOCTL_NOISEDITCH_WRITE_PCM`).
3. Replace the sample INF with `driver/NoiseDitchVAD.inf`, build `x64 Release` to produce `NoiseDitchVAD.sys`.
4. **Local Test Install (Dev PC only)**:
   ```powershell
   bcdedit /set testsigning on
   # Reboot, then install via devcon (included in WDK):
   devcon install NoiseDitchVAD.inf ROOT\NoiseDitchVAD
   ```
5. **Production Release**: Submit the EV-signed CAB package to the **Microsoft Hardware Dev Center (WHQL Attestation Signing)**, then distribute the Microsoft-signed `.cat` + `.sys` + `.inf` via MSI/GPO.
