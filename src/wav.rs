use std::path::Path;
use std::time::Instant;

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

use crate::config::{DspConfig, FRAME_SIZE, INTERNAL_SAMPLE_RATE};
use crate::dsp::NoiseBlockerPipeline;
use crate::resample::StreamingResampler;

/// Offline WAV processor and CPU benchmark.
/// Useful for testing BPO Jabra recordings without a virtual cable and measuring
/// single-core CPU utilization (Real-Time Factor).
pub fn process_wav_file(
    input_path: &Path,
    output_path: &Path,
    dsp_cfg: DspConfig,
) -> Result<(), String> {
    let mut reader = WavReader::open(input_path)
        .map_err(|e| format!("Failed to open '{}': {e}", input_path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if channels == 0 {
        return Err("Input WAV has 0 channels.".to_string());
    }

    // Read interleaved samples and mix down to mono f32 [-1.0, 1.0]
    let mono_in = read_mono_f32(&mut reader, spec)?;
    let duration_secs = mono_in.len() as f64 / spec.sample_rate as f64;

    println!(
        "Processing '{}' ({:.2}s, {} Hz, {} ch) -> '{}'",
        input_path.display(),
        duration_secs,
        spec.sample_rate,
        spec.channels,
        output_path.display()
    );

    let mut resampler = StreamingResampler::new(spec.sample_rate, INTERNAL_SAMPLE_RATE);
    let mut mono_48k = Vec::with_capacity(
        ((mono_in.len() as u64 * INTERNAL_SAMPLE_RATE as u64) / spec.sample_rate as u64) as usize
            + FRAME_SIZE,
    );
    resampler.process(&mono_in, &mut mono_48k);

    // Pad final partial frame with zeros
    let rem = mono_48k.len() % FRAME_SIZE;
    if rem != 0 {
        mono_48k.resize(mono_48k.len() + (FRAME_SIZE - rem), 0.0);
    }

    let mut pipeline = NoiseBlockerPipeline::new(dsp_cfg);
    let mut cleaned = Vec::with_capacity(mono_48k.len());
    let mut frame_in = [0.0f32; FRAME_SIZE];
    let mut frame_out = [0.0f32; FRAME_SIZE];

    let mut open_frames: usize = 0;
    let total_frames = mono_48k.len() / FRAME_SIZE;

    let t0 = Instant::now();
    for chunk in mono_48k.chunks_exact(FRAME_SIZE) {
        frame_in.copy_from_slice(chunk);
        let m = pipeline.process_frame(&frame_in, &mut frame_out);
        if m.gate_open {
            open_frames += 1;
        }
        cleaned.extend_from_slice(&frame_out);
    }
    let elapsed = t0.elapsed();

    let out_spec = WavSpec {
        channels: 1,
        sample_rate: INTERNAL_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(output_path, out_spec)
        .map_err(|e| format!("Failed to create '{}': {e}", output_path.display()))?;
    for &s in &cleaned {
        let pcm = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer
            .write_sample(pcm)
            .map_err(|e| format!("Failed writing WAV sample: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("Failed finalizing WAV file: {e}"))?;

    let elapsed_s = elapsed.as_secs_f64();
    let rtf = if duration_secs > 0.0 {
        elapsed_s / duration_secs
    } else {
        0.0
    };
    let gate_pct = if total_frames > 0 {
        (open_frames as f64 / total_frames as f64) * 100.0
    } else {
        0.0
    };

    println!(
        "Done in {:.3}s | RTF: {:.4} (~{:.2}% single-core CPU) | Gate open: {:.1}% of frames",
        elapsed_s,
        rtf,
        rtf * 100.0,
        gate_pct
    );

    Ok(())
}

fn read_mono_f32<R: std::io::Read>(
    reader: &mut WavReader<R>,
    spec: WavSpec,
) -> Result<Vec<f32>, String> {
    let ch = spec.channels as usize;
    let inv_ch = 1.0 / (ch as f32);

    let interleaved: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader
            .samples::<f32>()
            .map(|r| r.map_err(|e| format!("WAV read error: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        SampleFormat::Int => {
            let max_val = ((1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32).max(1.0);
            reader
                .samples::<i32>()
                .map(|r| {
                    r.map(|s| (s as f32) / max_val)
                        .map_err(|e| format!("WAV read error: {e}"))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };

    let mut mono = Vec::with_capacity(interleaved.len() / ch);
    for frame in interleaved.chunks_exact(ch) {
        let avg = frame.iter().copied().sum::<f32>() * inv_ch;
        mono.push(avg);
    }
    Ok(mono)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn wav_roundtrip_16khz_to_48khz() {
        let dir = std::env::temp_dir();
        let in_path = dir.join("open_noise_blocker_test_in.wav");
        let out_path = dir.join("open_noise_blocker_test_out.wav");

        let spec = WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        {
            let mut writer = WavWriter::create(&in_path, spec).unwrap();
            for i in 0..3200 {
                let s = (2.0 * PI * 440.0 * (i as f32) / 16_000.0).sin() * 0.25;
                writer.write_sample((s * 32767.0) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        process_wav_file(&in_path, &out_path, DspConfig::default()).unwrap();

        let reader = WavReader::open(&out_path).unwrap();
        assert_eq!(reader.spec().sample_rate, INTERNAL_SAMPLE_RATE);
        assert_eq!(reader.spec().channels, 1);
        assert!(reader.len() >= 9000);

        let _ = std::fs::remove_file(in_path);
        let _ = std::fs::remove_file(out_path);
    }
}
