//! Persisted user settings for BitBar.
//! Stored separately from the Python client's config so neither app rewrites the other's keys.

use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(all(test, unix))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const EQ_LABELS: [&str; 5] = ["60", "230", "910", "3.6k", "14k"];
pub const EQ_PRESETS: [&str; 4] = ["flat", "bass", "vocal", "custom"];
pub const EQ_PRESET_LABELS: [&str; 4] = ["Flat", "Bass", "Vocal", "Custom"];
pub const PRESET_GAINS: [[i8; 5]; 4] = [
    [0, 0, 0, 0, 0],
    [6, 4, 1, -1, -2],
    [-2, 1, 4, 2, -1],
    [2, -2, 3, -3, 1],
];
pub const QUALITY_MODES: [&str; 3] = ["auto", "high", "low"];
pub const MAX_GAIN_DB: i8 = 12;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_quality")]
    pub quality: String,
    #[serde(default = "default_eq_preset")]
    pub eq_preset: String,
    #[serde(default)]
    pub eq_gains: [i8; 5],
    #[serde(default = "default_eq_gains")]
    pub eq_custom: [i8; 5],
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default = "default_autoplay")]
    pub autoplay: bool,
}

fn default_theme() -> String {
    "dark".into()
}
fn default_quality() -> String {
    "auto".into()
}
fn default_eq_preset() -> String {
    "flat".into()
}
fn default_eq_gains() -> [i8; 5] {
    PRESET_GAINS[3]
}
fn default_volume() -> u8 {
    100
}
fn default_autoplay() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            quality: default_quality(),
            eq_preset: default_eq_preset(),
            eq_gains: [0; 5],
            eq_custom: default_eq_gains(),
            volume: default_volume(),
            autoplay: default_autoplay(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Ok(path) = settings_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &PathBuf) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        serde_json::from_slice::<Settings>(&bytes)
            .map(Self::normalize)
            .unwrap_or_default()
    }

    pub fn normalize(mut self) -> Self {
        if !matches!(self.theme.as_str(), "dark" | "light" | "glass") {
            self.theme = default_theme();
        }
        if !QUALITY_MODES.contains(&self.quality.as_str()) {
            self.quality = default_quality();
        }
        for gain in self.eq_gains.iter_mut().chain(self.eq_custom.iter_mut()) {
            *gain = (*gain).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        }
        if !EQ_PRESETS.contains(&self.eq_preset.as_str()) {
            self.eq_preset = default_eq_preset();
            self.eq_gains = [0; 5];
        }
        if self.eq_preset == "custom" {
            self.eq_gains = self.eq_custom;
        }
        self.volume = self.volume.min(130);
        self
    }

    pub fn save(&self) -> Result<(), String> {
        let path = settings_path()?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|_| "could not encode settings".to_owned())?;
        crate::private_file::replace(path, &bytes).map_err(|_| "could not save settings".to_owned())
    }

    pub fn toggle_theme(&mut self) -> &'static str {
        let next = match self.theme.as_str() {
            "dark" => "light",
            "light" => "glass",
            _ => "dark",
        };
        self.theme = next.into();
        next
    }

    pub fn set_theme(&mut self, value: &str) -> Result<&'static str, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => {
                self.theme = "dark".into();
                Ok("dark")
            }
            "light" => {
                self.theme = "light".into();
                Ok("light")
            }
            "glass" | "liquid" | "liquid-glass" | "liquid_glass" => {
                self.theme = "glass".into();
                Ok("glass")
            }
            "toggle" | "next" | "cycle" | "" => Ok(self.toggle_theme()),
            _ => Err("theme must be dark, light, glass or toggle".into()),
        }
    }

    pub fn set_quality(&mut self, value: &str) -> Result<&'static str, String> {
        let wanted = value.trim().to_ascii_lowercase();
        let selected = match wanted.as_str() {
            "auto" | "high" | "low" => wanted,
            "cycle" | "next" | "" => {
                let index = QUALITY_MODES
                    .iter()
                    .position(|mode| *mode == self.quality)
                    .unwrap_or(0);
                QUALITY_MODES[(index + 1) % QUALITY_MODES.len()].to_owned()
            }
            _ => return Err("quality must be auto, high, low or cycle".into()),
        };
        self.quality = selected;
        Ok(QUALITY_MODES
            .iter()
            .find(|mode| **mode == self.quality)
            .copied()
            .unwrap_or("auto"))
    }

    pub fn preset_index(&self) -> usize {
        EQ_PRESETS
            .iter()
            .position(|preset| *preset == self.eq_preset)
            .unwrap_or(0)
    }

    pub fn preset_label(&self) -> &'static str {
        EQ_PRESET_LABELS[self.preset_index()]
    }

    pub fn set_eq_preset(&mut self, value: &str) -> Result<&'static str, String> {
        let index = match value.trim().to_ascii_lowercase().as_str() {
            "flat" => 0,
            "bass" => 1,
            "vocal" => 2,
            "custom" => 3,
            "cycle" | "next" | "" => (self.preset_index() + 1) % EQ_PRESETS.len(),
            _ => return Err("equalizer preset must be flat, bass, vocal, custom or cycle".into()),
        };
        self.eq_preset = EQ_PRESETS[index].into();
        self.eq_gains = if index == 3 {
            self.eq_custom
        } else {
            PRESET_GAINS[index]
        };
        Ok(EQ_PRESETS[index])
    }

    pub fn set_band(&mut self, band: usize, gain: i8) -> Result<(), String> {
        if band >= 5 {
            return Err("equalizer band is out of range".into());
        }
        let gain = gain.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        self.eq_custom = self.eq_gains;
        self.eq_custom[band] = gain;
        self.eq_gains = self.eq_custom;
        self.eq_preset = "custom".into();
        Ok(())
    }

    pub fn set_autoplay(&mut self, value: &str) -> Result<bool, String> {
        let next = match value.trim().to_ascii_lowercase().as_str() {
            "on" | "true" | "1" => true,
            "off" | "false" | "0" => false,
            "toggle" | "" => !self.autoplay,
            _ => return Err("autoplay must be on, off or toggle".into()),
        };
        self.autoplay = next;
        Ok(next)
    }
}

fn config_dir() -> PathBuf {
    crate::platform::config_base_dir().join("bitchord")
}

pub fn settings_path() -> Result<PathBuf, String> {
    Ok(config_dir().join("spotlight.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "bitchord-settings-{name}-{}.json",
            std::process::id()
        ))
    }

    #[test]
    fn defaults_are_valid_and_flat() {
        let settings = Settings::default();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.quality, "auto");
        assert_eq!(settings.eq_preset, "flat");
        assert_eq!(settings.eq_gains, [0; 5]);
        assert_eq!(settings.preset_label(), "Flat");
        assert!(settings.autoplay);
    }

    #[test]
    fn presets_and_custom_bands_stay_within_safe_range() {
        let mut settings = Settings::default();
        assert_eq!(settings.set_eq_preset("bass").unwrap(), "bass");
        assert_eq!(settings.eq_gains, PRESET_GAINS[1]);
        settings.set_band(0, 40).unwrap();
        assert_eq!(settings.eq_preset, "custom");
        assert_eq!(settings.eq_gains[0], MAX_GAIN_DB);
        settings.set_band(2, -40).unwrap();
        assert_eq!(settings.eq_gains[2], -MAX_GAIN_DB);
        assert!(settings.set_band(5, 0).is_err());
        assert!(settings.set_eq_preset("loud").is_err());
    }

    #[test]
    fn quality_and_theme_cycle_and_reject_unknown_values() {
        let mut settings = Settings::default();
        assert_eq!(settings.set_quality("cycle").unwrap(), "high");
        assert_eq!(settings.set_quality("cycle").unwrap(), "low");
        assert_eq!(settings.set_quality("auto").unwrap(), "auto");
        assert!(settings.set_quality("ultra").is_err());
        assert_eq!(settings.set_theme("toggle").unwrap(), "light");
        assert_eq!(settings.set_theme("toggle").unwrap(), "glass");
        assert_eq!(settings.set_theme("toggle").unwrap(), "dark");
        assert_eq!(settings.set_theme("liquid-glass").unwrap(), "glass");
        assert!(settings.set_theme("neon").is_err());
    }

    #[test]
    fn settings_persist_in_a_private_file_and_bad_values_are_reset() {
        let path = temp_path("persist");
        let mut settings = Settings::default();
        settings.set_theme("light").unwrap();
        settings.set_quality("high").unwrap();
        settings.set_eq_preset("vocal").unwrap();
        settings.save_to(&path).unwrap();
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(Settings::load_from(&path), settings);
        fs::write(
            &path,
            b"{\"theme\":\"neon\",\"quality\":\"ultra\",\"eq_preset\":\"loud\",\"volume\":250}",
        )
        .unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, "dark");
        assert_eq!(loaded.quality, "auto");
        assert_eq!(loaded.eq_preset, "flat");
        assert_eq!(loaded.volume, 130);
        fs::remove_file(path).unwrap();
    }
}
