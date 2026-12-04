mod audio;
mod config;
mod dsp;
mod resample;
mod wav;

use std::process;

use config::Command;

fn main() {
    let cmd = match config::parse_args() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Error: {err}");
            process::exit(2);
        }
    };

    let result = match cmd {
        Command::Help => {
            config::print_usage();
            Ok(())
        }
        Command::ListDevices => audio::list_devices(),
        Command::Calibrate { input, seconds } => {
            audio::calibrate_noise_floor(input.as_deref(), seconds).map(|_| ())
        }
        Command::ProcessWav {
            input_path,
            output_path,
            dsp,
        } => wav::process_wav_file(&input_path, &output_path, dsp),
        Command::RunLive {
            input,
            output,
            auto_calibrate,
            show_meter,
            dsp,
        } => audio::run_live_bridge(
            input.as_deref(),
            output.as_deref(),
            auto_calibrate,
            show_meter,
            dsp,
        ),
    };

    if let Err(err) = result {
        eprintln!("Error: {err}");
        process::exit(1);
    }
}
