use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Hotkey;

/// Enums are stored as numbers, like System.Text.Json does for the C# app.
macro_rules! numeric_enum {
    ($name:ident { $($variant:ident = $value:literal),+ }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "u8", into = "u8")]
        pub enum $name { #[default] $($variant),+ }
        impl From<u8> for $name {
            fn from(value: u8) -> Self {
                match value { $($value => Self::$variant,)+ _ => Self::default() }
            }
        }
        impl From<$name> for u8 {
            fn from(value: $name) -> u8 {
                match value { $($name::$variant => $value),+ }
            }
        }
    };
}

numeric_enum!(ExportFormat { Png = 0, Jpeg = 1 });
numeric_enum!(AppearanceMode { System = 0, Light = 1, Dark = 2 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum PreviewPosition {
    Left,
    #[default]
    Right,
}

impl From<u8> for PreviewPosition {
    fn from(value: u8) -> Self {
        if value == 0 { Self::Left } else { Self::Right }
    }
}

impl From<PreviewPosition> for u8 {
    fn from(value: PreviewPosition) -> u8 {
        match value {
            PreviewPosition::Left => 0,
            PreviewPosition::Right => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    pub version: u32,
    pub auto_save: bool,
    pub auto_copy: bool,
    pub auto_compress: bool,
    pub compression_quality: f64,
    pub export_directory_path: String,
    pub file_name_pattern: String,
    pub launch_at_login: bool,
    pub fullscreen_hotkey: String,
    pub window_hotkey: String,
    pub area_hotkey: String,
    pub text_hotkey: String,
    pub appearance: AppearanceMode,
    pub play_sounds: bool,
    pub show_tray_icon: bool,
    pub include_app_windows_in_captures: bool,
    pub capture_delay_seconds: u32,
    pub preview_position: PreviewPosition,
    pub preview_auto_close_seconds: u32,
    pub preview_close_after_dragging: bool,
    pub low_resolution_editor_preview: bool,
    pub reveal_export_in_explorer: bool,
    pub export_format: ExportFormat,
    pub save_button_uses_folder: Option<bool>,
    pub after_capture_show_overlay: bool,
    pub after_capture_annotate: bool,
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            auto_save: false,
            auto_copy: false,
            auto_compress: false,
            compression_quality: 0.75,
            export_directory_path: String::new(),
            file_name_pattern: Self::DEFAULT_PATTERN.into(),
            launch_at_login: false,
            fullscreen_hotkey: Hotkey::FULLSCREEN.into(),
            window_hotkey: Hotkey::WINDOW.into(),
            area_hotkey: Hotkey::AREA.into(),
            text_hotkey: Hotkey::TEXT.into(),
            appearance: AppearanceMode::System,
            play_sounds: true,
            show_tray_icon: true,
            include_app_windows_in_captures: false,
            capture_delay_seconds: 0,
            preview_position: PreviewPosition::Right,
            preview_auto_close_seconds: 0,
            preview_close_after_dragging: true,
            low_resolution_editor_preview: true,
            reveal_export_in_explorer: true,
            export_format: ExportFormat::Png,
            save_button_uses_folder: None,
            after_capture_show_overlay: true,
            after_capture_annotate: false,
            welcomed: false,
        }
    }
}

impl Settings {
    pub const DEFAULT_PATTERN: &'static str = "Screenstop_{timestamp}";
    pub const DELAYS: [u32; 4] = [0, 3, 5, 10];
    pub const AUTO_CLOSE: [u32; 5] = [0, 5, 10, 30, 60];

    pub fn save_uses_folder(&self) -> bool {
        self.save_button_uses_folder.unwrap_or(self.auto_save)
    }

    pub fn normalize(&mut self) {
        self.version = self.version.max(1);
        self.compression_quality = self.compression_quality.clamp(0.1, 1.0);
        if self.file_name_pattern.trim().is_empty() {
            self.file_name_pattern = Self::DEFAULT_PATTERN.into();
        }
        self.capture_delay_seconds = snap(self.capture_delay_seconds, &Self::DELAYS);
        self.preview_auto_close_seconds = snap(self.preview_auto_close_seconds, &Self::AUTO_CLOSE);
        self.fullscreen_hotkey = normalize_hotkey(&self.fullscreen_hotkey, Hotkey::FULLSCREEN);
        self.window_hotkey = normalize_hotkey(&self.window_hotkey, Hotkey::WINDOW);
        self.area_hotkey = normalize_hotkey(&self.area_hotkey, Hotkey::AREA);
        if self.window_hotkey == self.fullscreen_hotkey {
            self.window_hotkey = Hotkey::WINDOW.into();
        }
        if self.area_hotkey == self.fullscreen_hotkey || self.area_hotkey == self.window_hotkey {
            self.area_hotkey = Hotkey::AREA.into();
        }
        self.text_hotkey = normalize_hotkey(&self.text_hotkey, Hotkey::TEXT);
        if [&self.fullscreen_hotkey, &self.window_hotkey, &self.area_hotkey].contains(&&self.text_hotkey) {
            self.text_hotkey = Hotkey::TEXT.into();
        }
    }

    pub fn path() -> PathBuf {
        app_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let mut settings = fs::read_to_string(Self::path()).ok().and_then(|text| Self::parse(&text)).unwrap_or_default();
        settings.normalize();
        settings
    }

    fn parse(text: &str) -> Option<Self> {
        let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
        upgrade_keys(&mut value);
        serde_json::from_value(value).ok()
    }

    pub fn store(&mut self) -> Result<(), String> {
        self.normalize();
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        crate::write_atomic(&Self::path(), text.as_bytes()).map_err(|err| err.to_string())
    }
}

/// Version 0.2 of the Rust app wrote snake_case keys and named enum values;
/// translate them so an upgrade keeps the user's settings.
fn upgrade_keys(value: &mut serde_json::Value) {
    use serde_json::Value;
    let Some(map) = value.as_object_mut() else { return };
    if !map.contains_key("fullscreen_hotkey") {
        return;
    }
    let old = std::mem::take(map);
    for (key, mut item) in old {
        let name = match key.as_str() {
            "export_directory" => "ExportDirectoryPath".to_string(),
            "include_app_windows" => "IncludeAppWindowsInCaptures".to_string(),
            "reveal_export" => "RevealExportInExplorer".to_string(),
            "preview_side" => "PreviewPosition".to_string(),
            other => other
                .split('_')
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
                })
                .collect(),
        };
        match item.as_str() {
            Some("Left" | "Png") if key == "preview_side" || key == "export_format" => item = Value::from(0),
            Some("Right" | "Jpeg") if key == "preview_side" || key == "export_format" => item = Value::from(1),
            _ => {}
        }
        map.insert(name, item);
    }
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Screenstop-rs")
}

fn normalize_hotkey(value: &str, fallback: &str) -> String {
    match Hotkey::parse(value) {
        Some(combo) if combo.has_modifier() => combo.format(),
        _ => fallback.to_string(),
    }
}

fn snap(value: u32, options: &[u32]) -> u32 {
    options.iter().copied().min_by_key(|option| option.abs_diff(value)).unwrap_or(options[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_hotkeys_fall_back() {
        let mut settings = Settings::default();
        settings.window_hotkey = settings.fullscreen_hotkey.clone();
        settings.area_hotkey = "nope".into();
        settings.text_hotkey = settings.fullscreen_hotkey.clone();
        settings.capture_delay_seconds = 4;
        settings.normalize();
        assert_eq!(settings.window_hotkey, Hotkey::WINDOW);
        assert_eq!(settings.area_hotkey, Hotkey::AREA);
        assert_eq!(settings.text_hotkey, Hotkey::TEXT);
        assert_eq!(settings.capture_delay_seconds, 3);
    }

    #[test]
    fn upgrades_settings_from_the_old_rust_app() {
        let text = r#"{"fullscreen_hotkey":"Ctrl+Shift+9","export_directory":"D:\\Shots","include_app_windows":true,"preview_side":"Left","export_format":"Jpeg","welcomed":true}"#;
        let settings = Settings::parse(text).unwrap();
        assert_eq!(settings.fullscreen_hotkey, "Ctrl+Shift+9");
        assert_eq!(settings.export_directory_path, "D:\\Shots");
        assert!(settings.include_app_windows_in_captures && settings.welcomed);
        assert_eq!(settings.preview_position, PreviewPosition::Left);
        assert_eq!(settings.export_format, ExportFormat::Jpeg);
    }

    #[test]
    fn reads_the_csharp_settings_shape() {
        let text = r#"{"AutoCopy":true,"PreviewPosition":0,"ExportFormat":1,"Appearance":2,"SaveButtonUsesFolder":null}"#;
        let settings: Settings = serde_json::from_str(text).unwrap();
        assert!(settings.auto_copy);
        assert_eq!(settings.preview_position, PreviewPosition::Left);
        assert_eq!(settings.export_format, ExportFormat::Jpeg);
        assert_eq!(settings.appearance, AppearanceMode::Dark);
    }
}
