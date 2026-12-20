//! Annotations and their `.screenstop` sidecar, in the C# app's JSON shape.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{BackgroundSettings, NormPoint, NormRect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    Select,
    #[default]
    Rectangle,
    Ellipse,
    Arrow,
    Freehand,
    Text,
    NumberedCircle,
    Pixelate,
    Blur,
    Line,
    Highlight,
    FilledRectangle,
}

impl Tool {
    /// Toolbar order.
    pub const DRAW: [Tool; 12] = [
        Tool::Select,
        Tool::Rectangle,
        Tool::FilledRectangle,
        Tool::Ellipse,
        Tool::Line,
        Tool::Arrow,
        Tool::Freehand,
        Tool::NumberedCircle,
        Tool::Text,
        Tool::Highlight,
        Tool::Pixelate,
        Tool::Blur,
    ];

    /// Value order, as stored numerically by preset files.
    pub const BY_VALUE: [Tool; 12] = [
        Tool::Select,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Arrow,
        Tool::Freehand,
        Tool::Text,
        Tool::NumberedCircle,
        Tool::Pixelate,
        Tool::Blur,
        Tool::Line,
        Tool::Highlight,
        Tool::FilledRectangle,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Circle",
            Tool::Arrow => "Arrow",
            Tool::Freehand => "Freehand",
            Tool::Text => "Text",
            Tool::NumberedCircle => "Numbered circle",
            Tool::Pixelate => "Pixelate",
            Tool::Blur => "Blur",
            Tool::Line => "Line",
            Tool::Highlight => "Highlight",
            Tool::FilledRectangle => "Solid rectangle",
        }
    }

    pub fn key(self) -> char {
        match self {
            Tool::Select => 'H',
            Tool::Rectangle => 'R',
            Tool::FilledRectangle => 'F',
            Tool::Ellipse => 'O',
            Tool::Line => 'L',
            Tool::Arrow => 'A',
            Tool::Freehand => 'D',
            Tool::Text => 'T',
            Tool::Highlight => 'G',
            Tool::NumberedCircle => '1',
            Tool::Pixelate => 'P',
            Tool::Blur => 'B',
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Click an annotation to select it \u{b7} Del removes \u{b7} Ctrl+Z undoes",
            Tool::Rectangle => "Drag to draw a rectangle",
            Tool::FilledRectangle => "Drag to draw a solid rectangle",
            Tool::Ellipse => "Drag to draw an ellipse",
            Tool::Line => "Drag to draw a straight line",
            Tool::Arrow => "Drag to draw an arrow",
            Tool::Freehand => "Draw freely with the mouse",
            Tool::Highlight => "Drag over text to highlight it",
            Tool::Text => "Click where the text should start",
            Tool::NumberedCircle => "Click to place the next step marker",
            Tool::Pixelate => "Drag over an area to pixelate it",
            Tool::Blur => "Drag over an area to blur it",
        }
    }

    pub fn from_key(ch: char) -> Option<Self> {
        let ch = ch.to_ascii_uppercase();
        Self::DRAW.into_iter().find(|tool| tool.key() == ch)
    }

    pub fn uses_endpoints(self) -> bool {
        matches!(self, Tool::Arrow | Tool::Line)
    }

    pub fn is_redaction(self) -> bool {
        matches!(self, Tool::Pixelate | Tool::Blur)
    }

    pub fn supports_color(self) -> bool {
        !matches!(self, Tool::Select | Tool::Pixelate | Tool::Blur)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub fn to_bytes(self) -> [u8; 4] {
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [byte(self.r), byte(self.g), byte(self.b), byte(self.a)]
    }

    pub const PALETTE: [Self; 10] = [
        Self::new(0.02, 0.02, 0.024),
        Self::new(0.97, 0.22, 0.2),
        Self::new(1.0, 0.53, 0.08),
        Self::new(1.0, 0.82, 0.18),
        Self::new(0.18, 0.72, 0.36),
        Self::new(0.20, 0.77, 0.72),
        Self::new(0.18, 0.48, 1.0),
        Self::new(0.55, 0.30, 0.95),
        Self::new(1.0, 0.18, 0.43),
        Self::new(0.96, 0.96, 0.96),
    ];
    pub const RED: Self = Self::PALETTE[1];
}

impl Default for Rgba {
    fn default() -> Self {
        Self::RED
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Annotation {
    pub id: String,
    pub tool: Tool,
    pub color: Rgba,
    pub stroke_width: f64,
    pub rect: NormRect,
    pub start: NormPoint,
    pub end: NormPoint,
    pub points: Vec<NormPoint>,
    pub text: String,
    pub font_size: f64,
    pub number: i32,
    pub density: f64,
}

impl Default for Annotation {
    fn default() -> Self {
        Self {
            id: crate::new_guid(),
            tool: Tool::Rectangle,
            color: Rgba::RED,
            stroke_width: 0.006,
            rect: NormRect::new(0.0, 0.0, 0.0, 0.0),
            start: NormPoint::default(),
            end: NormPoint::default(),
            points: Vec::new(),
            text: String::new(),
            font_size: 0.03,
            number: 0,
            density: -1.0,
        }
    }
}

impl Annotation {
    pub fn new(tool: Tool) -> Self {
        Self { tool, ..Self::default() }
    }

    pub fn bounds(&self) -> NormRect {
        match self.tool {
            Tool::Arrow | Tool::Line => NormRect::from_points(self.start.x, self.start.y, self.end.x, self.end.y),
            Tool::Freehand => {
                if self.points.is_empty() {
                    return NormRect::new(0.0, 0.0, 0.0, 0.0);
                }
                let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for p in &self.points {
                    x0 = x0.min(p.x);
                    y0 = y0.min(p.y);
                    x1 = x1.max(p.x);
                    y1 = y1.max(p.y);
                }
                NormRect::from_points(x0, y0, x1, y1)
            }
            _ => self.rect,
        }
    }

    pub fn hit_test(&self, nx: f64, ny: f64, tolerance: f64) -> bool {
        match self.tool {
            Tool::Arrow | Tool::Line => distance_to_segment(nx, ny, self.start, self.end) <= tolerance.max(self.stroke_width),
            Tool::Freehand => {
                let limit = tolerance.max(self.stroke_width);
                self.points.windows(2).any(|pair| distance_to_segment(nx, ny, pair[0], pair[1]) <= limit)
                    || (self.points.len() == 1 && (self.points[0].x - nx).abs() <= limit && (self.points[0].y - ny).abs() <= limit)
            }
            _ => self.rect.inflate(tolerance).contains(nx, ny),
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        self.rect = self.rect.translate(dx, dy);
        self.start = self.start.translate(dx, dy);
        self.end = self.end.translate(dx, dy);
        for point in &mut self.points {
            *point = point.translate(dx, dy);
        }
    }
}

fn distance_to_segment(px: f64, py: f64, a: NormPoint, b: NormPoint) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f64::EPSILON {
        return (px - a.x).hypot(py - a.y);
    }
    let t = (((px - a.x) * dx + (py - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    (px - (a.x + t * dx)).hypot(py - (a.y + t * dy))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AnnotationDocument {
    pub version: u32,
    pub annotations: Vec<Annotation>,
    pub background: Option<BackgroundSettings>,
}

impl Default for AnnotationDocument {
    fn default() -> Self {
        Self { version: 1, annotations: Vec::new(), background: None }
    }
}

impl AnnotationDocument {
    pub fn sidecar_path(image: &Path) -> PathBuf {
        let mut path = image.as_os_str().to_owned();
        path.push(".screenstop");
        path.into()
    }

    pub fn load(image: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::sidecar_path(image)).ok()?;
        serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
    }

    pub fn save(&self, image: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        crate::write_atomic(&Self::sidecar_path(image), text.as_bytes()).map_err(|err| err.to_string())
    }

    pub fn has_content(&self) -> bool {
        !self.annotations.is_empty() || self.background.as_ref().is_some_and(BackgroundSettings::has_renderable_content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_round_trips_the_csharp_names() {
        let mut arrow = Annotation::new(Tool::Arrow);
        arrow.start = NormPoint::new(0.1, 0.2);
        arrow.end = NormPoint::new(0.5, 0.6);
        let document = AnnotationDocument { annotations: vec![arrow], ..Default::default() };
        let text = serde_json::to_string(&document).unwrap();
        for name in ["\"Annotations\"", "\"Tool\":\"Arrow\"", "\"StrokeWidth\"", "\"Start\":{\"X\":0.1", "\"R\":0.97"] {
            assert!(text.contains(name), "{name} missing in {text}");
        }
        assert_eq!(serde_json::from_str::<AnnotationDocument>(&text).unwrap(), document);
    }
}
