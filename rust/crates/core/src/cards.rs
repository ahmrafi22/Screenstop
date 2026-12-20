//! Preview-card button layout and the saved preset libraries.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{app_dir, write_atomic, BackgroundSettings, Rgba, StyleKind, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardAction {
    Copy,
    Compress,
    Save,
    Annotate,
    View,
    Delete,
    Close,
    Pin,
    CopyText,
}

impl CardAction {
    pub const ALL: [Self; 9] = [
        Self::Copy, Self::Compress, Self::Save, Self::Annotate, Self::View,
        Self::Delete, Self::Close, Self::Pin, Self::CopyText,
    ];
    pub fn title(self) -> &'static str {
        ["Copy", "Compress", "Save", "Annotate", "View", "Delete", "Dismiss", "Pin", "Copy Text"][self as usize]
    }
    pub fn help(self) -> &'static str {
        [
            "Copy to clipboard",
            "Copy a compressed JPG",
            "Save to disk",
            "Annotate screenshot",
            "Open in Explorer",
            "Delete screenshot",
            "Dismiss preview",
            "Pin on top of other windows",
            "Recognize text and copy it",
        ][self as usize]
    }
    /// Segoe Fluent Icons code point.
    pub fn glyph(self) -> char {
        ['\u{E8C8}', '\u{E73F}', '\u{E74E}', '\u{E70F}', '\u{E890}', '\u{E74D}', '\u{E711}', '\u{E718}', '\u{E8D2}'][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct CardLayout {
    pub top_leading: Option<CardAction>,
    pub top_trailing: Option<CardAction>,
    pub bottom_leading: Option<CardAction>,
    pub bottom_trailing: Option<CardAction>,
    pub center: Vec<CardAction>,
    pub hidden: Vec<CardAction>,
}

impl Default for CardLayout {
    fn default() -> Self {
        Self {
            top_leading: Some(CardAction::Delete),
            top_trailing: Some(CardAction::Close),
            bottom_leading: Some(CardAction::Annotate),
            bottom_trailing: Some(CardAction::View),
            center: vec![CardAction::Copy, CardAction::Save, CardAction::Pin],
            hidden: vec![CardAction::Compress, CardAction::CopyText],
        }
    }
}

impl CardLayout {
    fn path() -> PathBuf {
        app_dir().join("overlay-card-layout.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .map(Self::sanitize)
            .unwrap_or_default()
    }

    pub fn store(&mut self) {
        *self = std::mem::take(self).sanitize();
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&Self::path(), text.as_bytes());
        }
    }

    /// Slots 0..4 are the corners, 4..7 the centre pills.
    pub fn slot(&self, index: usize) -> Option<CardAction> {
        match index {
            0 => self.top_leading,
            1 => self.top_trailing,
            2 => self.bottom_leading,
            3 => self.bottom_trailing,
            n => self.center.get(n - 4).copied(),
        }
    }

    /// Puts an action in a slot, removing it from wherever it was.
    pub fn assign(&mut self, index: usize, action: Option<CardAction>) {
        let mut slots: Vec<Option<CardAction>> = (0..7).map(|i| self.slot(i)).collect();
        if action.is_some() {
            for slot in &mut slots {
                if *slot == action {
                    *slot = None;
                }
            }
        }
        slots[index] = action;
        self.top_leading = slots[0];
        self.top_trailing = slots[1];
        self.bottom_leading = slots[2];
        self.bottom_trailing = slots[3];
        self.center = slots[4..].iter().flatten().copied().collect();
        let used: Vec<CardAction> = slots.iter().flatten().copied().collect();
        self.hidden = CardAction::ALL.into_iter().filter(|a| !used.contains(a)).collect();
    }

    fn sanitize(self) -> Self {
        let mut seen: Vec<CardAction> = Vec::new();
        let mut take = |action: Option<CardAction>| {
            let action = action.filter(|a| !seen.contains(a))?;
            seen.push(action);
            Some(action)
        };
        let top_leading = take(self.top_leading);
        let top_trailing = take(self.top_trailing);
        let bottom_leading = take(self.bottom_leading);
        let bottom_trailing = take(self.bottom_trailing);
        let mut center = Vec::new();
        for action in self.center {
            if center.len() < 3 {
                center.extend(take(Some(action)));
            }
        }
        let mut hidden: Vec<CardAction> = self.hidden.into_iter().filter_map(|a| take(Some(a))).collect();
        hidden.extend(CardAction::ALL.into_iter().filter(|a| !seen.contains(a)));
        Self { top_leading, top_trailing, bottom_leading, bottom_trailing, center, hidden }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AnnotationPreset {
    pub name: String,
    /// Numeric tool value, as the C# preset file stores it.
    pub tool: u8,
    pub color_index: i32,
    pub stroke_width: f64,
    pub density: f64,
}

impl Default for AnnotationPreset {
    fn default() -> Self {
        Self { name: String::new(), tool: 1, color_index: -1, stroke_width: -1.0, density: 0.23 }
    }
}

impl AnnotationPreset {
    pub const CURRENT: &'static str = "Current Settings";
    pub const DEFAULT: &'static str = "Default Preset";

    pub fn tool(&self) -> Tool {
        Tool::BY_VALUE.get(self.tool as usize).copied().unwrap_or_default()
    }

    fn path() -> PathBuf {
        app_dir().join("annotation-presets.json")
    }

    /// Built-ins plus the saved presets.
    pub fn load_all() -> Vec<Self> {
        let saved: Vec<Self> = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let mut list = vec![Self { name: Self::CURRENT.into(), ..Self::default() }];
        list.extend(Self::sanitize(saved));
        list.push(Self { name: Self::DEFAULT.into(), color_index: 1, ..Self::default() });
        list
    }

    pub fn save_all(list: &[Self]) {
        let saved = Self::sanitize(list.to_vec());
        if let Ok(text) = serde_json::to_string_pretty(&saved) {
            let _ = write_atomic(&Self::path(), text.as_bytes());
        }
    }

    fn sanitize(list: Vec<Self>) -> Vec<Self> {
        let mut names: Vec<String> = Vec::new();
        let mut result = Vec::new();
        for mut preset in list {
            preset.name = preset.name.trim().chars().take(48).collect();
            let lower = preset.name.to_lowercase();
            if preset.name.is_empty() || preset.name == Self::CURRENT || preset.name == Self::DEFAULT || names.contains(&lower) {
                continue;
            }
            names.push(lower);
            preset.color_index = preset.color_index.clamp(-1, Rgba::PALETTE.len() as i32 - 1);
            if preset.stroke_width >= 0.0 {
                preset.stroke_width = preset.stroke_width.clamp(0.002, 0.02);
            }
            if preset.density >= 0.0 {
                preset.density = preset.density.clamp(0.02, 1.0);
            }
            result.push(preset);
        }
        result
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BackgroundPreset {
    pub id: String,
    pub name: String,
    pub background: BackgroundSettings,
}

impl BackgroundPreset {
    pub fn matches(&self, candidate: &BackgroundSettings) -> bool {
        comparable(&self.background) == comparable(candidate)
    }

    pub fn missing_wallpaper(&self) -> bool {
        self.background.style.kind == StyleKind::Wallpaper
            && self.background.style.wallpaper_path.as_ref().is_some_and(|p| !std::path::Path::new(p).is_file())
    }
}

fn comparable(settings: &BackgroundSettings) -> BackgroundSettings {
    let mut copy = settings.clone();
    if !copy.progressive_blur.is_enabled {
        copy.progressive_blur = Default::default();
    }
    if !copy.border.is_enabled {
        copy.border = Default::default();
    }
    copy
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BackgroundLibrary {
    pub version: u32,
    pub presets: Vec<BackgroundPreset>,
    pub default_preset_id: Option<String>,
}

impl Default for BackgroundLibrary {
    fn default() -> Self {
        Self { version: 1, presets: Vec::new(), default_preset_id: None }
    }
}

impl BackgroundLibrary {
    fn path() -> PathBuf {
        app_dir().join("background-presets.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|library| library.version == 1)
            .unwrap_or_default()
    }

    /// Returns false when the name is empty or already used.
    pub fn save_preset(&mut self, raw_name: &str, background: &BackgroundSettings) -> bool {
        let name: String = raw_name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect();
        if name.is_empty() || self.presets.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            return false;
        }
        self.presets.push(BackgroundPreset { id: crate::new_guid(), name, background: background.clone() });
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&Self::path(), text.as_bytes());
        }
        true
    }
}
