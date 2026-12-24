use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Cmyk,
}

impl ColorFormat {
    pub const ALL: [ColorFormat; 5] = [
        ColorFormat::Hex,
        ColorFormat::Rgb,
        ColorFormat::Hsl,
        ColorFormat::Hsv,
        ColorFormat::Cmyk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorFormat::Hex => "HEX",
            ColorFormat::Rgb => "RGB",
            ColorFormat::Hsl => "HSL",
            ColorFormat::Hsv => "HSV",
            ColorFormat::Cmyk => "CMYK",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub color_picker_enabled: bool,
    pub color_picker_default_format: ColorFormat,
    pub color_picker_open_editor_on_pick: bool,
    pub color_history: Vec<[u8; 3]>,

    pub find_my_mouse_enabled: bool,
    pub find_my_mouse_radius: u32,
    pub find_my_mouse_opacity: u8,
    pub find_my_mouse_double_tap_ms: u64,

    pub text_extractor_enabled: bool,
    pub file_locksmith_enabled: bool,
    pub image_resizer_enabled: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            color_picker_enabled: true,
            color_picker_default_format: ColorFormat::Hex,
            color_picker_open_editor_on_pick: true,
            color_history: vec![
                [0x00, 0x78, 0xD4],
                [0xFF, 0x57, 0x33],
                [0x2E, 0xCC, 0x71],
                [0x9B, 0x59, 0xB6],
            ],
            find_my_mouse_enabled: true,
            find_my_mouse_radius: 120,
            find_my_mouse_opacity: 175,
            find_my_mouse_double_tap_ms: 400,
            text_extractor_enabled: true,
            file_locksmith_enabled: true,
            image_resizer_enabled: true,
        }
    }
}

impl AppConfig {
    /// Purely returns a new config with `rgb` prepended to `color_history` (deduped, max 16).
    pub fn with_recorded_color(&self, rgb: [u8; 3]) -> Self {
        let mut next = self.clone();
        next.color_history.retain(|&c| c != rgb);
        next.color_history.insert(0, rgb);
        next.color_history.truncate(16);
        next
    }

    pub fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("dev", "zazw27", "rustytoys")
            .map(|dirs| dirs.config_dir().join("config.toml"))
    }

    pub fn load() -> Self {
        Self::config_path()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|raw| toml::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::config_path() else {
            return Err("Could not determine config directory".into());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let encoded = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, encoded).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_deduplicates_and_caps_at_16() {
        let mut cfg = AppConfig::default();
        for i in 0..20u8 {
            cfg = cfg.with_recorded_color([i, i, i]);
        }
        assert_eq!(cfg.color_history.len(), 16);
        assert_eq!(cfg.color_history[0], [19, 19, 19]);

        cfg = cfg.with_recorded_color([10, 10, 10]);
        assert_eq!(cfg.color_history[0], [10, 10, 10]);
        assert_eq!(cfg.color_history.iter().filter(|&&c| c == [10, 10, 10]).count(), 1);
    }
}
