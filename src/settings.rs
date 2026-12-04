use std::fs;
use std::path::{Path, PathBuf};

use crate::config::DspConfig;

/// Persistent user preferences stored in `%APPDATA%\NoiseDitch\settings.ini`.
#[derive(Debug, Clone)]
pub struct SavedSettings {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub dashboard_dark: bool,
    pub dsp: DspConfig,
}

impl Default for SavedSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            dashboard_dark: true,
            dsp: DspConfig::default(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("NoiseDitch")
    } else if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home).join(".noise-ditch")
    } else {
        PathBuf::from(".")
    }
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.ini")
}

pub fn program_data_settings_path() -> PathBuf {
    if let Ok(pd) = std::env::var("ProgramData") {
        PathBuf::from(pd).join("NoiseDitch").join("settings.ini")
    } else {
        PathBuf::from("C:\\ProgramData\\NoiseDitch\\settings.ini")
    }
}

pub fn load_settings() -> SavedSettings {
    if let Ok(s) = load_from_path(&settings_path()) {
        return s;
    }
    // Check shared machine-wide APO config (used by audiodg.exe / LOCAL SERVICE)
    if let Ok(s) = load_from_path(&program_data_settings_path()) {
        return s;
    }
    // Seamless fallback migration from v0.1 OpenNoiseBlocker folder if present
    if let Ok(appdata) = std::env::var("APPDATA") {
        let legacy = PathBuf::from(appdata)
            .join("OpenNoiseBlocker")
            .join("settings.ini");
        if let Ok(s) = load_from_path(&legacy) {
            return s;
        }
    }
    SavedSettings::default()
}

#[allow(dead_code)]
pub fn load_apo_settings() -> SavedSettings {
    // audiodg.exe runs as NT AUTHORITY\LOCAL SERVICE, so read ProgramData first.
    if let Ok(s) = load_from_path(&program_data_settings_path()) {
        return s;
    }
    SavedSettings::default()
}

pub fn save_user_settings(settings: &SavedSettings) -> Result<(), String> {
    let dir = config_dir();
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create config dir '{}': {e}", dir.display()))?;
    save_to_path(&settings_path(), settings)
}

pub fn save_settings(settings: &SavedSettings) -> Result<(), String> {
    save_user_settings(settings)?;

    // Also mirror settings into C:\ProgramData\NoiseDitch\settings.ini if writable
    // so the Windows APO running inside audiodg.exe picks up tray changes automatically.
    let pd_path = program_data_settings_path();
    if let Some(parent) = pd_path.parent() {
        if fs::create_dir_all(parent).is_ok() {
            let _ = save_to_path(&pd_path, settings);
        }
    }
    Ok(())
}

pub fn load_from_path(path: &Path) -> Result<SavedSettings, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Read failed: {e}"))?;
    let mut s = SavedSettings::default();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "input_device" if !val.is_empty() => s.input_device = Some(val.to_string()),
            "output_device" if !val.is_empty() => s.output_device = Some(val.to_string()),
            "dashboard_dark" => s.dashboard_dark = val == "true",
            "bypass" => {
                if let Ok(b) = val.parse::<bool>() {
                    s.dsp.bypass = b;
                }
            }
            "gate_enabled" => {
                if let Ok(b) = val.parse::<bool>() {
                    s.dsp.gate_enabled = b;
                }
            }
            "suppression_strength" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.suppression_strength = n.clamp(0.0, 1.0);
                }
            }
            "gate_open_db" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.gate_open_db = n.clamp(-80.0, -3.0);
                }
            }
            "gate_floor_db" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.gate_floor_db = n.clamp(-96.0, 0.0);
                }
            }
            "gate_hold_ms" => {
                if let Ok(n) = val.parse::<u32>() {
                    s.dsp.gate_hold_ms = n.clamp(0, 2000);
                }
            }
            "vad_threshold" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.vad_threshold = n.clamp(0.0, 1.0);
                }
            }
            "hpf_cutoff_hz" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.hpf_cutoff_hz = n.clamp(0.0, 400.0);
                }
            }
            "makeup_gain_db" => {
                if let Ok(n) = val.parse::<f32>() {
                    s.dsp.makeup_gain_db = n.clamp(-24.0, 24.0);
                }
            }
            _ => {}
        }
    }

    Ok(s)
}

pub fn save_to_path(path: &Path, s: &SavedSettings) -> Result<(), String> {
    let content = format!(
        "# Noise Ditch — Persistent Settings\n\
         input_device={}\n\
         output_device={}\n\
         dashboard_dark={}\n\
         bypass={}\n\
         gate_enabled={}\n\
         suppression_strength={:.2}\n\
         gate_open_db={:.1}\n\
         gate_floor_db={:.1}\n\
         gate_hold_ms={}\n\
         vad_threshold={:.2}\n\
         hpf_cutoff_hz={:.1}\n\
         makeup_gain_db={:.1}\n",
        s.input_device.as_deref().unwrap_or(""),
        s.output_device.as_deref().unwrap_or(""),
        s.dashboard_dark,
        s.dsp.bypass,
        s.dsp.gate_enabled,
        s.dsp.suppression_strength,
        s.dsp.gate_open_db,
        s.dsp.gate_floor_db,
        s.dsp.gate_hold_ms,
        s.dsp.vad_threshold,
        s.dsp.hpf_cutoff_hz,
        s.dsp.makeup_gain_db,
    );
    fs::write(path, content)
        .map_err(|e| format!("Failed writing settings '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_preserves_values() {
        let path = std::env::temp_dir().join("open_noise_blocker_settings_test.ini");
        let mut s = SavedSettings::default();
        s.input_device = Some("Jabra EVOLVE 20 MS".to_string());
        s.output_device = Some("CABLE Input".to_string());
        s.dsp.bypass = true;
        s.dsp.gate_enabled = false;
        s.dsp.suppression_strength = 0.70;
        s.dsp.gate_open_db = -28.5;
        s.dsp.gate_floor_db = -48.0;
        s.dsp.gate_hold_ms = 220;

        save_to_path(&path, &s).unwrap();
        let loaded = load_from_path(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(loaded.input_device.as_deref(), Some("Jabra EVOLVE 20 MS"));
        assert_eq!(loaded.output_device.as_deref(), Some("CABLE Input"));
        assert!(loaded.dsp.bypass);
        assert!(!loaded.dsp.gate_enabled);
        assert!((loaded.dsp.suppression_strength - 0.70).abs() < 0.001);
        assert!((loaded.dsp.gate_open_db - (-28.5)).abs() < 0.05);
        assert!((loaded.dsp.gate_floor_db - (-48.0)).abs() < 0.05);
        assert_eq!(loaded.dsp.gate_hold_ms, 220);
    }
}
