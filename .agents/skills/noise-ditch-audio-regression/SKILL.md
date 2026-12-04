---
name: noise-ditch-audio-regression
description: Compare Noise Ditch DSP changes with repeatable offline WAV checks.
disable-model-invocation: true
---

# Audio regression checks

- Use the same short local WAV, machine, release profile, and DSP settings for baseline and candidate. Include speech starts and endings, room noise, and silence. Keep recordings and generated WAVs out of Git.
- Run each build with `--wav-in <input.wav> --wav-out <separate-output.wav>`. Keep input, baseline output, and candidate output at distinct paths. Change one tuning setting at a time when comparing presets.
- Compare speech cutoffs, residual noise, and audible distortion. If measuring, count samples at the PCM limit as a clipping indicator and record repeat-run RTF. RTF times the DSP loop. Measure latency separately with a known signal or a live loopback, depending on the question.
- Report the input, settings, and differences in a few lines. Use a live Windows check for hardware routing or dropouts.
