use crate::color::{ColorFormat, Rgb};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorActivationAction {
    OpenEditorOnly,
    PickAndOpenEditor,
    PickOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindMouseActivation {
    DoubleLeftCtrl,
    ShakeMouse,
    ShortcutOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AwakeMode {
    Off,
    Indefinite,
    TimedMinutes(u32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub minimize_to_tray: bool,

    // 1. Color Picker (v2.1 parity)
    pub color_picker_enabled: bool,
    pub color_picker_default_format: ColorFormat,
    pub color_picker_hex_with_hash: bool,
    pub color_picker_activation: ColorActivationAction,
    pub color_picker_visible_formats: Vec<ColorFormat>,
    pub color_history: Vec<[u8; 3]>,
    pub color_history_limit: usize,

    // 2. Find My Mouse (v1.1 parity)
    pub find_my_mouse_enabled: bool,
    pub find_my_mouse_activation: FindMouseActivation,
    pub find_my_mouse_radius: u32,
    pub find_my_mouse_opacity_pct: u8, // 0..100 (PowerToys default = 50)
    pub find_my_mouse_anim_ms: u64,    // PowerToys default = 500
    pub find_my_mouse_initial_zoom: f32, // PowerToys default = 9.0
    pub find_my_mouse_double_tap_ms: u64,

    // 3. Text Extractor
    pub text_extractor_enabled: bool,
    pub text_extractor_single_line: bool,

    // 4. Always On Top (snapshotted: Win+~, #CC1C4C, thickness 2)
    pub always_on_top_enabled: bool,
    pub always_on_top_border: bool,
    pub always_on_top_color: [u8; 3],
    pub always_on_top_sound: bool,

    // 5. Awake
    pub awake_mode: AwakeMode,
    pub awake_keep_display_on: bool,

    // 6. Light Switch
    pub light_switch_enabled: bool,

    // 7. Screen Ruler (Measure Tool: PixelTolerance=30, #FF4500)
    pub screen_ruler_enabled: bool,
    pub screen_ruler_tolerance: u8,

    // 8-11. Mouse Crosshairs, Highlighter, Cursor Wrap, Shortcut Guide, Paste Plain
    pub mouse_crosshairs_enabled: bool,
    pub mouse_highlighter_enabled: bool,
    pub cursor_wrap_enabled: bool,
    pub shortcut_guide_enabled: bool,
    pub paste_plain_enabled: bool,

    // 12-17. File & System Utilities
    pub file_locksmith_enabled: bool,
    pub image_resizer_enabled: bool,
    pub power_rename_enabled: bool,
    pub hosts_editor_enabled: bool,
    pub env_vars_enabled: bool,
    pub registry_preview_enabled: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut history = load_local_powertoys_color_history();
        if history.is_empty() {
            history = vec![
                [41, 158, 222],
                [244, 147, 90],
                [183, 216, 148],
                [191, 148, 255],
                [208, 135, 0],
                [40, 44, 52],
            ];
        }
        Self {
            minimize_to_tray: true,
            color_picker_enabled: true,
            color_picker_default_format: ColorFormat::Hex,
            color_picker_hex_with_hash: true,
            color_picker_activation: ColorActivationAction::PickAndOpenEditor,
            color_picker_visible_formats: ColorFormat::ALL
                .into_iter()
                .filter(|f| f.default_enabled())
                .collect(),
            color_history: history,
            color_history_limit: 20,

            find_my_mouse_enabled: true,
            find_my_mouse_activation: FindMouseActivation::DoubleLeftCtrl,
            find_my_mouse_radius: 100,
            find_my_mouse_opacity_pct: 50,
            find_my_mouse_anim_ms: 500,
            find_my_mouse_initial_zoom: 9.0,
            find_my_mouse_double_tap_ms: 400,

            text_extractor_enabled: true,
            text_extractor_single_line: false,

            always_on_top_enabled: true,
            always_on_top_border: true,
            always_on_top_color: [0xCC, 0x1C, 0x4C],
            always_on_top_sound: true,

            awake_mode: AwakeMode::Off,
            awake_keep_display_on: false,

            light_switch_enabled: true,
            screen_ruler_enabled: true,
            screen_ruler_tolerance: 30,

            mouse_crosshairs_enabled: false,
            mouse_highlighter_enabled: false,
            cursor_wrap_enabled: false,
            shortcut_guide_enabled: true,
            paste_plain_enabled: true,

            file_locksmith_enabled: true,
            image_resizer_enabled: true,
            power_rename_enabled: true,
            hosts_editor_enabled: true,
            env_vars_enabled: true,
            registry_preview_enabled: true,
        }
    }
}

/// Imports the user's existing PowerToys `ColorPicker\colorHistory.json` seamlessly!
fn load_local_powertoys_color_history() -> Vec<[u8; 3]> {
    let Ok(local_appdata) = std::env::var("LOCALAPPDATA") else {
        return Vec::new();
    };
    let path = PathBuf::from(local_appdata)
        .join("Microsoft")
        .join("PowerToys")
        .join("ColorPicker")
        .join("colorHistory.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    // Simple zero-extra-dep parser for `["255|7|7|8", ...]`
    raw.split('"')
        .filter(|tok| tok.contains('|'))
        .filter_map(Rgb::from_powertoys_pipe)
        .map(Rgb::to_array)
        .take(20)
        .collect()
}

impl AppConfig {
    pub fn with_recorded_color(&self, rgb: [u8; 3]) -> Self {
        let mut next = self.clone();
        next.color_history.retain(|&c| c != rgb);
        next.color_history.insert(0, rgb);
        next.color_history.truncate(next.color_history_limit.max(4));
        next
    }

    pub fn is_format_visible(&self, fmt: ColorFormat) -> bool {
        self.color_picker_visible_formats.contains(&fmt)
    }

    pub fn toggle_format_visible(&mut self, fmt: ColorFormat) {
        if let Some(pos) = self.color_picker_visible_formats.iter().position(|&f| f == fmt) {
            if self.color_picker_visible_formats.len() > 1 {
                self.color_picker_visible_formats.remove(pos);
            }
        } else {
            self.color_picker_visible_formats.push(fmt);
        }
    }

    pub fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("dev", "zazw27", "rustytoys")
            .map(|dirs| dirs.config_dir().join("config_v2.toml"))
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
    fn history_deduplicates_and_respects_limit() {
        let mut cfg = AppConfig::default();
        cfg.color_history_limit = 8;
        for i in 0..12u8 {
            cfg = cfg.with_recorded_color([i, i, i]);
        }
        assert_eq!(cfg.color_history.len(), 8);
        assert_eq!(cfg.color_history[0], [11, 11, 11]);
    }
}
