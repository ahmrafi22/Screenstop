//! Background, camera, blur, border, and watermark settings (C# JSON names).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StyleKind {
    #[default]
    None,
    Solid,
    Gradient,
    Wallpaper,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BackgroundStyle {
    pub kind: StyleKind,
    pub color_id: Option<String>,
    pub gradient_id: Option<String>,
    pub wallpaper_path: Option<String>,
}

impl BackgroundStyle {
    pub fn solid(id: &str) -> Self {
        Self { kind: StyleKind::Solid, color_id: Some(id.into()), ..Self::default() }
    }
    pub fn gradient(id: &str) -> Self {
        Self { kind: StyleKind::Gradient, gradient_id: Some(id.into()), ..Self::default() }
    }
    pub fn wallpaper(path: &str) -> Self {
        Self { kind: StyleKind::Wallpaper, wallpaper_path: Some(path.into()), ..Self::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShadowStyle {
    #[default]
    Soft,
    Long,
    Glow,
    Crisp,
}

#[derive(Clone, Copy, Debug)]
pub struct ShadowLayer {
    pub y_offset: f64,
    pub radius: f64,
    pub alpha: f64,
}

impl ShadowStyle {
    pub const ALL: [Self; 4] = [Self::Soft, Self::Long, Self::Glow, Self::Crisp];

    pub fn title(self) -> &'static str {
        ["Soft", "Long", "Glow", "Crisp"][self as usize]
    }

    pub fn layer(self, strength: f64, reference_edge: f64) -> Option<ShadowLayer> {
        let strength = strength.clamp(0.0, 1.0);
        if strength <= 0.0 || reference_edge <= 0.0 {
            return None;
        }
        let (radius_scale, y_scale, opacity_scale) = match self {
            Self::Soft => (1.0, 0.3, 1.0),
            Self::Long => (1.2, 0.9, 0.85),
            Self::Glow => (1.6, 0.0, 0.7),
            Self::Crisp => (0.8, 0.2, 1.1),
        };
        let radius = reference_edge * 0.17 * strength * radius_scale;
        let alpha = f64::min(0.5, f64::min(0.35, 0.08 + strength * 1.35) * opacity_scale);
        Some(ShadowLayer { y_offset: radius * y_scale, radius, alpha })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    #[default]
    Auto,
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
}

impl AspectRatio {
    pub const ALL: [Self; 5] = [Self::Auto, Self::Square, Self::FourThree, Self::ThreeTwo, Self::SixteenNine];
    pub fn title(self) -> &'static str {
        ["Auto", "1:1", "4:3", "3:2", "16:9"][self as usize]
    }
    pub fn value(self) -> Option<f64> {
        [None, Some(1.0), Some(4.0 / 3.0), Some(1.5), Some(16.0 / 9.0)][self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alignment {
    TopLeading,
    Top,
    TopTrailing,
    Leading,
    #[default]
    Center,
    Trailing,
    BottomLeading,
    Bottom,
    BottomTrailing,
}

impl Alignment {
    pub const ALL: [Self; 9] = [
        Self::TopLeading, Self::Top, Self::TopTrailing,
        Self::Leading, Self::Center, Self::Trailing,
        Self::BottomLeading, Self::Bottom, Self::BottomTrailing,
    ];
    pub fn title(self) -> &'static str {
        ["Top left", "Top", "Top right", "Left", "Center", "Right", "Bottom left", "Bottom", "Bottom right"][self as usize]
    }
    pub fn x_factor(self) -> f64 {
        (self as usize % 3) as f64 * 0.5
    }
    pub fn y_factor(self) -> f64 {
        (self as usize / 3) as f64 * 0.5
    }
    pub fn sticks_top(self) -> bool {
        self as usize / 3 == 0
    }
    pub fn sticks_bottom(self) -> bool {
        self as usize / 3 == 2
    }
    pub fn sticks_leading(self) -> bool {
        self as usize % 3 == 0
    }
    pub fn sticks_trailing(self) -> bool {
        self as usize % 3 == 2
    }
    /// Top-left, top-right, bottom-left, bottom-right.
    pub fn corner_multipliers(self) -> [f64; 4] {
        match self {
            Self::Center => [1.0, 1.0, 1.0, 1.0],
            Self::Top => [0.0, 0.0, 1.0, 1.0],
            Self::Bottom => [1.0, 1.0, 0.0, 0.0],
            Self::Leading => [0.0, 1.0, 0.0, 1.0],
            Self::Trailing => [1.0, 0.0, 1.0, 0.0],
            Self::TopLeading => [0.0, 0.0, 0.0, 1.0],
            Self::TopTrailing => [0.0, 0.0, 1.0, 0.0],
            Self::BottomLeading => [0.0, 1.0, 0.0, 0.0],
            Self::BottomTrailing => [1.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct CameraSettings {
    pub pan_x: f64,
    pub pan_y: f64,
    pub tilt_x_degrees: f64,
    pub tilt_y_degrees: f64,
    pub rotation_x_degrees: f64,
    pub rotation_y_degrees: f64,
    pub roll_degrees: f64,
    pub field_of_view_degrees: f64,
    pub zoom: f64,
    pub projection_version: u32,
}

impl Default for CameraSettings {
    fn default() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            tilt_x_degrees: 0.0,
            tilt_y_degrees: 0.0,
            rotation_x_degrees: 0.0,
            rotation_y_degrees: 0.0,
            roll_degrees: 0.0,
            field_of_view_degrees: 24.0,
            zoom: 1.0,
            projection_version: 2,
        }
    }
}

impl CameraSettings {
    pub fn has_effect(&self) -> bool {
        [
            self.pan_x,
            self.pan_y,
            self.tilt_x_degrees,
            self.tilt_y_degrees,
            self.rotation_x_degrees,
            self.rotation_y_degrees,
            self.roll_degrees,
            self.zoom - 1.0,
        ]
        .iter()
        .any(|value| value.abs() > 0.0001)
    }

    pub fn upgrade_projection(&mut self) {
        if self.projection_version >= 2 {
            return;
        }
        self.projection_version = 2;
        if (self.field_of_view_degrees - 45.0).abs() <= 0.0001 {
            self.field_of_view_degrees = 24.0;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurMode {
    #[default]
    Radial,
    Directional,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurEdgeMode {
    Clipped,
    #[default]
    Bleed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ProgressiveBlur {
    pub is_enabled: bool,
    pub edge_mode: BlurEdgeMode,
    pub mode: BlurMode,
    pub strength: f64,
    pub falloff: f64,
    pub focus_size: f64,
    pub focus_x: f64,
    pub focus_y: f64,
    pub direction_degrees: f64,
}

impl Default for ProgressiveBlur {
    fn default() -> Self {
        Self {
            is_enabled: false,
            edge_mode: BlurEdgeMode::Bleed,
            mode: BlurMode::Radial,
            strength: 18.0,
            falloff: 0.55,
            focus_size: 0.45,
            focus_x: 0.5,
            focus_y: 0.5,
            direction_degrees: 0.0,
        }
    }
}

impl ProgressiveBlur {
    pub fn is_active(&self) -> bool {
        self.is_enabled && self.strength > 0.01
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Color {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

impl Color {
    pub const fn new(red: f64, green: f64, blue: f64) -> Self {
        Self { red, green, blue, alpha: 1.0 }
    }
    pub fn bytes(self) -> [u8; 4] {
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0) as u8;
        [byte(self.red), byte(self.green), byte(self.blue), byte(self.alpha)]
    }
    pub fn close_to(self, other: Self) -> bool {
        (self.red - other.red).abs() < 0.01 && (self.green - other.green).abs() < 0.01 && (self.blue - other.blue).abs() < 0.01
    }
}

pub const SWATCHES: [(&str, &str, Color); 10] = [
    ("black", "Black", Color::new(0.02, 0.02, 0.024)),
    ("red", "Red", Color::new(0.97, 0.22, 0.20)),
    ("orange", "Orange", Color::new(1.0, 0.53, 0.08)),
    ("yellow", "Yellow", Color::new(1.0, 0.82, 0.18)),
    ("green", "Green", Color::new(0.18, 0.72, 0.36)),
    ("turquoise", "Turquoise", Color::new(0.20, 0.77, 0.72)),
    ("blue", "Blue", Color::new(0.18, 0.48, 1.0)),
    ("purple", "Purple", Color::new(0.55, 0.30, 0.95)),
    ("pink", "Pink", Color::new(1.0, 0.18, 0.43)),
    ("white", "White", Color::new(0.96, 0.96, 0.96)),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BorderStyle {
    #[default]
    Solid,
    Glass,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Border {
    pub is_enabled: bool,
    pub style: BorderStyle,
    pub color: Color,
    pub thickness: f64,
    pub opacity: f64,
}

impl Default for Border {
    fn default() -> Self {
        Self { is_enabled: false, style: BorderStyle::Solid, color: Color::new(0.96, 0.96, 0.96), thickness: 0.012, opacity: 1.0 }
    }
}

impl Border {
    pub fn is_visible(&self) -> bool {
        self.is_enabled && self.thickness > 0.0001 && self.opacity > 0.0001
    }
    pub fn pixel_thickness(&self, width: f64, height: f64) -> f64 {
        if !self.is_visible() || width <= 0.0 || height <= 0.0 {
            return 0.0;
        }
        self.thickness.max(0.0) * width.min(height)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Watermark {
    pub is_enabled: bool,
    pub text: String,
    pub density: f64,
    pub font_size: f64,
    pub rotation_degrees: f64,
    pub opacity: f64,
    pub color: Color,
}

impl Default for Watermark {
    fn default() -> Self {
        Self {
            is_enabled: false,
            text: String::new(),
            density: 4.0,
            font_size: 72.0,
            rotation_degrees: 45.0,
            opacity: 0.18,
            color: Color::new(0.90, 0.90, 0.90),
        }
    }
}

impl Watermark {
    pub fn is_visible(&self) -> bool {
        !self.text.trim().is_empty() && self.opacity > 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BackgroundSettings {
    pub style: BackgroundStyle,
    pub padding: f64,
    pub corner_radius: f64,
    pub shadow: f64,
    pub shadow_style: ShadowStyle,
    pub border: Border,
    pub aspect_ratio: AspectRatio,
    pub alignment: Alignment,
    pub camera: CameraSettings,
    pub progressive_blur: ProgressiveBlur,
    pub watermark: Watermark,
}

impl Default for BackgroundSettings {
    fn default() -> Self {
        Self {
            style: BackgroundStyle::default(),
            padding: 0.08,
            corner_radius: 0.018,
            shadow: 0.36,
            shadow_style: ShadowStyle::Soft,
            border: Border::default(),
            aspect_ratio: AspectRatio::Auto,
            alignment: Alignment::Center,
            camera: CameraSettings::default(),
            progressive_blur: ProgressiveBlur::default(),
            watermark: Watermark::default(),
        }
    }
}

impl BackgroundSettings {
    pub fn is_enabled(&self) -> bool {
        self.style.kind != StyleKind::None
    }
    pub fn uses_canvas_layout(&self) -> bool {
        self.is_enabled()
            || self.camera.has_effect()
            || (self.progressive_blur.is_active() && self.progressive_blur.edge_mode == BlurEdgeMode::Bleed)
    }
    pub fn requires_canvas_layout(&self) -> bool {
        self.uses_canvas_layout() || self.border.is_visible()
    }
    pub fn effective_alignment(&self) -> Alignment {
        if self.camera.has_effect() || !self.uses_canvas_layout() {
            Alignment::Center
        } else {
            self.alignment
        }
    }
    pub fn has_renderable_content(&self) -> bool {
        self.is_enabled()
            || self.camera.has_effect()
            || self.progressive_blur.is_active()
            || self.border.is_visible()
            || self.watermark.is_visible()
    }
}

pub struct SolidPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub rgb: [f64; 3],
}

macro_rules! solids {
    ($(($id:literal, $title:literal, $r:literal, $g:literal, $b:literal)),+ $(,)?) => {
        &[$(SolidPreset { id: $id, title: $title, rgb: [$r, $g, $b] }),+]
    };
}

pub const SOLIDS: &[SolidPreset] = solids![
    ("black", "Black", 0.02, 0.02, 0.024),
    ("white", "White", 0.96, 0.96, 0.94),
    ("graphite", "Graphite", 0.17, 0.18, 0.21),
    ("red", "Red", 0.94, 0.23, 0.28),
    ("orange", "Orange", 0.97, 0.52, 0.16),
    ("yellow", "Yellow", 0.96, 0.73, 0.23),
    ("green", "Green", 0.23, 0.61, 0.36),
    ("blue", "Blue", 0.16, 0.50, 0.88),
    ("purple", "Purple", 0.48, 0.26, 0.91),
    ("blush", "Blush", 0.93, 0.66, 0.62),
    ("mint", "Mint", 0.66, 0.90, 0.73),
    ("sky", "Sky", 0.63, 0.79, 0.94),
    ("lavender", "Lavender", 0.80, 0.76, 0.92),
    ("peach", "Peach", 0.98, 0.80, 0.69),
    ("sage", "Sage", 0.74, 0.82, 0.70),
    ("sand", "Sand", 0.91, 0.87, 0.76),
];

pub struct Gradient {
    pub id: &'static str,
    pub title: &'static str,
    pub stops: [[f64; 3]; 3],
    pub start: (f64, f64),
    pub end: (f64, f64),
}

const TOP: (f64, f64) = (0.5, 0.0);
const BOTTOM: (f64, f64) = (0.5, 1.0);
const TL: (f64, f64) = (0.0, 0.0);
const TR: (f64, f64) = (1.0, 0.0);
const BL: (f64, f64) = (0.0, 1.0);
const BR: (f64, f64) = (1.0, 1.0);

macro_rules! gradients {
    ($(($id:literal, $title:literal, $a:expr, $b:expr, $c:expr, $s:expr, $e:expr)),+ $(,)?) => {
        &[$(Gradient { id: $id, title: $title, stops: [$a, $b, $c], start: $s, end: $e }),+]
    };
}

pub const GRADIENTS: &[Gradient] = gradients![
    ("serene", "Serene Skies", [0.45, 0.68, 0.94], [0.66, 0.84, 0.97], [0.92, 0.96, 0.99], TOP, BOTTOM),
    ("frost", "Frosted Glass", [0.93, 0.97, 0.98], [0.72, 0.88, 0.93], [0.52, 0.71, 0.88], TL, BR),
    ("aurora", "Aurora", [0.98, 0.31, 0.58], [0.40, 0.32, 0.95], [0.29, 0.84, 0.80], TL, BR),
    ("cobalt", "Cobalt", [0.04, 0.05, 0.50], [0.26, 0.19, 0.93], [0.42, 0.67, 0.98], TOP, BR),
    ("peach", "Peach", [0.98, 0.38, 0.36], [0.99, 0.71, 0.36], [0.90, 0.33, 0.65], TL, BR),
    ("glass", "Glass", [0.87, 0.95, 0.94], [0.46, 0.77, 0.86], [0.25, 0.53, 0.93], TL, BR),
    ("plasma", "Plasma", [0.08, 0.02, 0.22], [0.35, 0.12, 0.84], [0.95, 0.26, 0.42], TR, BL),
    ("mango", "Mango", [0.99, 0.75, 0.20], [0.96, 0.33, 0.21], [0.67, 0.19, 0.89], TL, BR),
    ("mist", "Mist", [0.94, 0.94, 0.92], [0.80, 0.88, 0.94], [0.95, 0.76, 0.70], TL, BR),
    ("lagoon", "Lagoon", [0.08, 0.30, 0.54], [0.25, 0.64, 0.72], [0.70, 0.92, 0.78], BL, TR),
    ("ember", "Ember", [0.18, 0.03, 0.08], [0.86, 0.17, 0.18], [1.00, 0.67, 0.25], TL, BR),
    ("violet", "Violet", [0.24, 0.08, 0.51], [0.59, 0.22, 0.94], [0.96, 0.42, 0.74], TOP, BR),
    ("seaglass", "Sea Glass", [0.43, 0.86, 0.75], [0.25, 0.62, 0.80], [0.22, 0.35, 0.75], TL, BR),
    ("citrus", "Citrus", [0.99, 0.91, 0.30], [0.44, 0.78, 0.29], [0.12, 0.58, 0.42], TR, BL),
    ("amethyst", "Amethyst", [0.10, 0.08, 0.28], [0.35, 0.15, 0.65], [0.76, 0.39, 0.95], BL, TR),
    ("sorbet", "Sorbet", [1.00, 0.49, 0.51], [1.00, 0.74, 0.48], [0.56, 0.78, 0.98], TL, BR),
    ("mineral", "Mineral", [0.93, 0.96, 0.95], [0.64, 0.72, 0.82], [0.33, 0.42, 0.55], TL, BR),
    ("dawn", "Dawn", [0.98, 0.62, 0.77], [0.98, 0.82, 0.47], [0.42, 0.71, 0.96], BL, TR),
];
