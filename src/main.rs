mod audio;
mod config;
#[cfg(windows)]
mod dashboard;
mod dsp;
mod resample;
mod settings;
mod tray;
mod wav;

use std::process;

use config::Command;

fn main() {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-vb-cable")) {
        // Installer contract: 0 ready, 1 absent, 2 enumeration failed, 3 only one endpoint.
        let status = match audio::vb_cable_endpoints() {
            Ok((true, true)) => 0,
            Ok((false, false)) => 1,
            Err(_) => 2,
            Ok(_) => 3,
        };
        process::exit(status);
    }

    let cmd = match config::parse_args(tray::launched_from_explorer()) {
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
        Command::RunTray {
            input,
            output,
            dsp_override,
            hide_console,
            show_dashboard,
        } => {
            let saved = settings::load_settings();
            tray::run_tray_app(saved, input, output, dsp_override, hide_console, show_dashboard)
        }
        Command::RunLive {
            input,
            output,
            auto_calibrate,
            show_meter,
            dsp,
        } => {
            #[cfg(windows)]
            let _guard = match tray::acquire_single_instance() {
                Some(g) => g,
                None => {
                    eprintln!(
                        "Error: Noise Ditch is already running (check your system tray or close the other window)."
                    );
                    process::exit(1);
                }
            };
            audio::run_live_bridge(
                input.as_deref(),
                output.as_deref(),
                auto_calibrate,
                show_meter,
                dsp,
            )
        }
    };

    if let Err(err) = result {
        eprintln!("Error: {err}");
        process::exit(1);
    }
}
