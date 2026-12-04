---
name: noise-ditch-audio
description: Use when changing or reviewing Noise Ditch real-time audio capture, resampling, DSP, buffering, settings, CLI, or tray audio behavior in Rust.
---

# Noise Ditch Audio

- Read the touched code and relevant docs/SYSTEMDESIGN.md sections first; treat implementation as authoritative when docs disagree and report material drift.
- Preserve real-time safety: avoid allocation, blocking locks, file or console I/O, and unbounded work on audio callbacks. Keep buffering bounded and handle sample-rate/channel changes explicitly.
- Preserve the current pipeline and defaults unless the task requires a change. Do not claim denoising quality, latency, CPU, or dropout improvements without measurements.
- Add focused changes. Update README or design docs when user-visible behavior, flags, settings, or architecture changes.
- Verify only what the task requests; prefer the narrowest relevant cargo check/test target, then workspace checks when needed.
- Keep answers and tool context compact: inspect targeted symbols with rg, avoid dumping whole files, and summarize findings before expanding scope.
