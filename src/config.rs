use crate::color::{ColorFormat, Rgb};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HighlighterStyle {
    FilledCircle,
    SoftSpotlight,
    ExpandingRing,
}

impl HighlighterStyle {
    pub const ALL: [HighlighterStyle; 3] = [
        HighlighterStyle::FilledCircle,
        HighlighterStyle::SoftSpotlight,
        HighlighterStyle::ExpandingRing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HighlighterStyle::FilledCircle => "Filled Disc",
            HighlighterStyle::SoftSpotlight => "Soft Feathered Glow",
            HighlighterStyle::ExpandingRing => "Expanding Ripple Ring",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    // 1. Color Picker (v2.1 parity)
    pub color_picker_enabled: bool,
    pub color_picker_default_format: ColorFormat,
    pub color_picker_hex_with_hash: bool,
    pub color_picker_activation: ColorActivationAction,
    pub color_picker_visible_formats: Vec<ColorFormat>,
    pub color_history: Vec<[u8; 3]>,
    pub color_history_limit: usize,

    // 2. Find My Mouse (144Hz dirty-rect fast spotlight)
    pub find_my_mouse_enabled: bool,
    pub find_my_mouse_activation: FindMouseActivation,
    pub find_my_mouse_radius: u32,
    pub find_my_mouse_opacity_pct: u8,
    pub find_my_mouse_anim_ms: u64,
    pub find_my_mouse_initial_zoom: f32,
    pub find_my_mouse_double_tap_ms: u64,

    // 3. Mouse Highlighter (rich customization)
    pub mouse_highlighter_enabled: bool,
    pub highlighter_left_color: [u8; 3],
    pub highlighter_right_color: [u8; 3],
    pub highlighter_opacity_pct: u8,
    pub highlighter_radius: u32,
    pub highlighter_fade_ms: u64,
    pub highlighter_smoothness: u8, // 1=Linear, 2=Quadratic, 3=Cubic, 4=Quintic
    pub highlighter_style: HighlighterStyle,

    // 4. Text Extractor
    pub text_extractor_enabled: bool,
    pub text_extractor_single_line: bool,

    // 5. Always On Top (exact PowerToys WAV sounds + configurable border thickness)
    pub always_on_top_enabled: bool,
    pub always_on_top_border: bool,
    pub always_on_top_thickness: u32, // 1..=16 px
    pub always_on_top_color: [u8; 3],
    pub always_on_top_opacity_pct: u8,
    pub always_on_top_sound: bool,

    // 6. Awake
    pub awake_mode: AwakeMode,
    pub awake_keep_display_on: bool,

    // 7. Light Switch, Screen Ruler, Shortcut Guide, Paste Plain
    pub light_switch_enabled: bool,
    pub screen_ruler_enabled: bool,
    pub screen_ruler_tolerance: u8,
    pub shortcut_guide_enabled: bool,
    pub paste_plain_enabled: bool,

    // 8. File utilities
    pub file_locksmith_enabled: bool,
    pub image_resizer_enabled: bool,
    pub power_rename_enabled: bool,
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
            find_my_mouse_anim_ms: 180,
            find_my_mouse_initial_zoom: 3.5,
            find_my_mouse_double_tap_ms: 380,

            mouse_highlighter_enabled: true,
            highlighter_left_color: [255, 210, 0],
            highlighter_right_color: [64, 175, 255],
            highlighter_opacity_pct: 68,
            highlighter_radius: 26,
            highlighter_fade_ms: 480,
            highlighter_smoothness: 3,
            highlighter_style: HighlighterStyle::SoftSpotlight,

            text_extractor_enabled: true,
            text_extractor_single_line: false,

            always_on_top_enabled: true,
            always_on_top_border: true,
            always_on_top_thickness: 3,
            always_on_top_color: [0xCC, 0x1C, 0x4C],
            always_on_top_opacity_pct: 88,
            always_on_top_sound: true,

            awake_mode: AwakeMode::Off,
            awake_keep_display_on: false,

            light_switch_enabled: true,
            screen_ruler_enabled: true,
            screen_ruler_tolerance: 30,
            shortcut_guide_enabled: true,
            paste_plain_enabled: true,

            file_locksmith_enabled: true,
            image_resizer_enabled: true,
            power_rename_enabled: true,
        }
    }
}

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
            .map(|dirs| dirs.config_dir().join("config_v3.toml"))
    }

    pub fn config_mtime() -> Option<SystemTime> {
        Self::config_path()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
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
