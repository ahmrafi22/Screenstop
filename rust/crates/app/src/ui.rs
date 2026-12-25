//! A small immediate-mode toolkit. All coordinates are device-independent
//! pixels (DIPs), so layouts read like the WPF ones.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Instant;

use screenstop_render::tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, Pattern, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};
use screenstop_render::{drop_shadow, rounded_path, solid, Face, Typeface};

use crate::theme::{Rgb, Theme};

pub const WHITE: Rgb = [255, 255, 255, 255];
pub const CLEAR: Rgb = [0, 0, 0, 0];

pub fn alpha(color: Rgb, a: u8) -> Rgb {
    [color[0], color[1], color[2], a]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn inset(self, n: f32) -> Self {
        Self::new(self.x + n, self.y + n, (self.w - n * 2.0).max(0.0), (self.h - n * 2.0).max(0.0))
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub double: bool,
    pub right: bool,
    pub middle: bool,
    pub middle_down: bool,
    pub wheel: f32,
    pub press_x: f32,
    pub press_y: f32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub space: bool,
    pub text: String,
    pub keys: Vec<u32>,
}

impl Input {
    pub fn end_frame(&mut self) {
        self.pressed = false;
        self.released = false;
        self.double = false;
        self.right = false;
        self.middle = false;
        self.wheel = 0.0;
        self.text.clear();
        self.keys.clear();
    }
}

/// Widget state that outlives a frame.
#[derive(Default)]
pub struct UiState {
    pub active: Option<u64>,
    pub focus: Option<u64>,
    pub picked: Option<(u64, usize)>,
    pub scroll: HashMap<u64, f32>,
    pub collapsed: HashSet<u64>,
    caret: usize,
    select_all: bool,
    hover: Option<(u64, Instant)>,
    pub tooltip_waiting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Normal,
    Accent,
    Ghost,
    Link,
}

/// A combo or context menu the frame asked for.
pub struct Popup {
    pub id: u64,
    pub anchor: Rect,
    pub items: Vec<(String, bool)>,
}

pub struct Ui<'a> {
    pub px: &'a mut Pixmap,
    pub fonts: Rc<Typeface>,
    pub theme: Theme,
    pub input: &'a Input,
    pub state: &'a mut UiState,
    pub scale: f32,
    pub w: f32,
    pub h: f32,
    pub popup: Option<Popup>,
    clip: Option<(Rect, Mask)>,
    tooltip: Option<(Rect, String)>,
    hovered_this_frame: bool,
    /// Set when a widget changed something, so the window paints once more.
    pub changed: bool,
    pub hand: bool,
}

pub fn id(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl<'a> Ui<'a> {
    pub fn new(px: &'a mut Pixmap, fonts: Rc<Typeface>, theme: Theme, input: &'a Input, state: &'a mut UiState, scale: f32) -> Self {
        let (w, h) = (px.width() as f32 / scale, px.height() as f32 / scale);
        state.tooltip_waiting = false;
        Self {
            px, fonts, theme, input, state, scale, w, h,
            popup: None, clip: None, tooltip: None, hovered_this_frame: false, changed: false, hand: false,
        }
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn clear(&mut self, color: Rgb) {
        self.px.fill(screenstop_render::tiny_skia::Color::from_rgba8(color[0], color[1], color[2], color[3]));
    }

    /// Restricts drawing and hit testing to `rect` until `unclip`.
    pub fn clip(&mut self, rect: Rect) {
        let Some(mut mask) = Mask::new(self.px.width(), self.px.height()) else { return };
        if let Some(path) = rounded_path(rect.x, rect.y, rect.w, rect.h, [0.0; 4]) {
            mask.fill_path(&path, FillRule::Winding, true, self.transform());
        }
        self.clip = Some((rect, mask));
    }

    pub fn unclip(&mut self) {
        self.clip = None;
    }

    pub fn path(&mut self, path: &Path, color: Rgb) {
        let t = self.transform();
        self.px.fill_path(path, &solid(color), FillRule::Winding, t, self.clip.as_ref().map(|c| &c.1));
    }

    pub fn stroke_path(&mut self, path: &Path, width: f32, color: Rgb, dash: Option<f32>) {
        let t = self.transform();
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: dash.and_then(|d| screenstop_render::tiny_skia::StrokeDash::new(vec![d, d * 0.8], 0.0)),
            ..Stroke::default()
        };
        self.px.stroke_path(path, &solid(color), &stroke, t, self.clip.as_ref().map(|c| &c.1));
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: Rgb) {
        if color[3] == 0 {
            return;
        }
        if let Some(path) = rounded_path(r.x, r.y, r.w, r.h, [radius; 4]) {
            self.path(&path, color);
        }
    }

    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, color: Rgb) {
        if let Some(path) = rounded_path(r.x, r.y, r.w, r.h, [radius; 4]) {
            self.stroke_path(&path, width, color, None);
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgb) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
            self.path(&path, color);
        }
    }

    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, width: f32, color: Rgb) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
            self.stroke_path(&path, width, color, None);
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: Rgb) {
        let mut p = PathBuilder::new();
        p.move_to(a.0, a.1);
        p.line_to(b.0, b.1);
        if let Some(path) = p.finish() {
            self.stroke_path(&path, width, color, None);
        }
    }

    pub fn hline(&mut self, x: f32, y: f32, w: f32) {
        let color = self.theme.border_soft;
        self.fill(Rect::new(x, y, w, 1.0), 0.0, color);
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, dy: f32, opacity: f32) {
        let s = self.scale;
        if let Some(path) = rounded_path(r.x * s, r.y * s, r.w * s, r.h * s, [radius * s; 4]) {
            let hole = rounded_path(r.x * s, r.y * s, r.w * s, r.h * s, [radius * s; 4]);
            let clip = self.clip.as_ref().map(|c| &c.1);
            drop_shadow(self.px, &path, dy * s, blur * s * 0.5, opacity, hole.as_ref(), clip);
        }
    }

    pub fn gradient(&mut self, r: Rect, radius: f32, start: (f32, f32), end: (f32, f32), colors: &[Rgb]) {
        let last = (colors.len().max(2) - 1) as f32;
        let stops = colors
            .iter()
            .enumerate()
            .map(|(i, c)| GradientStop::new(i as f32 / last, screenstop_render::tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3])))
            .collect();
        let from = Point::from_xy(r.x + start.0 * r.w, r.y + start.1 * r.h);
        let to = Point::from_xy(r.x + end.0 * r.w, r.y + end.1 * r.h);
        let Some(shader) = LinearGradient::new(from, to, stops, SpreadMode::Pad, Transform::identity()) else { return };
        let Some(path) = rounded_path(r.x, r.y, r.w, r.h, [radius; 4]) else { return };
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        let t = self.transform();
        self.px.fill_path(&path, &paint, FillRule::Winding, t, self.clip.as_ref().map(|c| &c.1));
    }

    /// Draws `image` to cover `r` (cropping) with rounded corners.
    pub fn image_cover(&mut self, image: &Pixmap, r: Rect, radius: f32) {
        let s = (r.w / image.width() as f32).max(r.h / image.height() as f32);
        let x = r.cx() - image.width() as f32 * s / 2.0;
        let y = r.cy() - image.height() as f32 * s / 2.0;
        self.image_at(image, r, radius, Transform::from_row(s, 0.0, 0.0, s, x, y));
    }

    /// Draws `image` letterboxed inside `r` and returns where it landed.
    pub fn image_fit(&mut self, image: &Pixmap, r: Rect, radius: f32) -> Rect {
        let s = (r.w / image.width() as f32).min(r.h / image.height() as f32);
        let (w, h) = (image.width() as f32 * s, image.height() as f32 * s);
        let dest = Rect::new(r.cx() - w / 2.0, r.cy() - h / 2.0, w, h);
        self.image_at(image, dest, radius, Transform::from_row(s, 0.0, 0.0, s, dest.x, dest.y));
        dest
    }

    fn image_at(&mut self, image: &Pixmap, r: Rect, radius: f32, place: Transform) {
        let Some(path) = rounded_path(r.x, r.y, r.w, r.h, [radius; 4]) else { return };
        let shader = Pattern::new(image.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, place);
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        let t = self.transform();
        self.px.fill_path(&path, &paint, FillRule::Winding, t, self.clip.as_ref().map(|c| &c.1));
    }

    pub fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        self.fonts.width(text, size * self.scale, face) / self.scale
    }

    /// `y` is the vertical center of the line.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, color: Rgb, face: Face) {
        let s = self.scale;
        let fonts = self.fonts.clone();
        fonts.draw(self.px, text, x * s, y * s, size * s, color, face, self.clip.as_ref().map(|c| &c.1));
    }

    pub fn label(&mut self, text: &str, x: f32, y: f32, size: f32, color: Rgb) {
        self.text(text, x, y, size, color, Face::Regular);
    }

    pub fn text_center(&mut self, text: &str, r: Rect, size: f32, color: Rgb, face: Face) {
        let w = self.width(text, size, face);
        self.text(text, r.cx() - w / 2.0, r.cy(), size, color, face);
    }

    pub fn text_right(&mut self, text: &str, right: f32, y: f32, size: f32, color: Rgb, face: Face) {
        let w = self.width(text, size, face);
        self.text(text, right - w, y, size, color, face);
    }

    /// Shortens from the front with an ellipsis so paths keep their tail.
    pub fn elide_front(&self, text: &str, max: f32, size: f32) -> String {
        if self.width(text, size, Face::Regular) <= max {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.remove(0);
            let candidate: String = std::iter::once('\u{2026}').chain(chars.iter().copied()).collect();
            if self.width(&candidate, size, Face::Regular) <= max {
                return candidate;
            }
        }
        String::new()
    }

    pub fn icon(&mut self, glyph: char, cx: f32, cy: f32, size: f32, color: Rgb) {
        let s = self.scale;
        let fonts = self.fonts.clone();
        fonts.draw_icon(self.px, glyph, cx * s, cy * s, size * s, color, self.clip.as_ref().map(|c| &c.1));
    }

    pub fn hovering(&self, r: Rect) -> bool {
        let inside_clip = self.clip.as_ref().is_none_or(|(clip, _)| clip.contains(self.input.x, self.input.y));
        inside_clip && r.contains(self.input.x, self.input.y)
    }

    /// Press-and-release inside `r`.
    pub fn click(&mut self, key: u64, r: Rect) -> bool {
        let hot = self.hovering(r);
        if hot {
            self.hand = true;
        }
        if self.input.pressed && hot {
            self.state.active = Some(key);
        }
        if self.input.released && self.state.active == Some(key) {
            self.state.active = None;
            if hot {
                self.changed = true;
                return true;
            }
        }
        false
    }

    fn held(&self, key: u64, r: Rect) -> bool {
        self.state.active == Some(key) && self.input.down && self.hovering(r)
    }

    pub fn tooltip(&mut self, r: Rect, text: &str) {
        if !self.hovering(r) || self.input.down || text.is_empty() {
            return;
        }
        let key = id((text, r.x as i32, r.y as i32));
        self.hovered_this_frame = true;
        match self.state.hover {
            Some((current, since)) if current == key => {
                if since.elapsed().as_millis() >= 450 {
                    self.tooltip = Some((r, text.to_string()));
                } else {
                    self.state.tooltip_waiting = true;
                }
            }
            _ => {
                self.state.hover = Some((key, Instant::now()));
                self.state.tooltip_waiting = true;
            }
        }
    }

    /// Draws the tooltip over everything else. Call once, last.
    pub fn finish(&mut self) {
        self.unclip();
        if !self.hovered_this_frame {
            self.state.hover = None;
        }
        if let Some((anchor, text)) = self.tooltip.take() {
            let w = self.width(&text, 12.0, Face::Regular) + 18.0;
            let h = 26.0;
            let x = (anchor.cx() - w / 2.0).clamp(4.0, (self.w - w - 4.0).max(4.0));
            let mut y = anchor.bottom() + 6.0;
            if y + h > self.h - 2.0 {
                y = anchor.y - h - 6.0;
            }
            let r = Rect::new(x, y.max(2.0), w, h);
            self.shadow(r, 8.0, 10.0, 2.0, 0.22);
            let (menu, border, ink) = (self.theme.menu, self.theme.border_soft, self.theme.text);
            self.fill(r, 8.0, menu);
            self.stroke(r, 8.0, 1.0, border);
            self.text_center(&text, r, 12.0, ink, Face::Regular);
        }
    }

    pub fn button(&mut self, r: Rect, label: &str, style: Style) -> bool {
        let key = id(("button", label, r.x as i32, r.y as i32));
        let clicked = self.click(key, r);
        let (hot, down) = (self.hovering(r), self.held(key, r));
        let t = self.theme;
        let (bg, fg) = match style {
            Style::Accent => (if down { t.accent_pressed } else if hot { t.accent_hover } else { t.accent }, WHITE),
            Style::Normal => (if down { t.panel_pressed } else if hot { t.panel_hover } else { t.panel }, t.text),
            Style::Ghost => (if down { t.panel_pressed } else if hot { t.panel } else { CLEAR }, t.muted),
            Style::Link => (CLEAR, if down { t.accent_pressed } else if hot { t.accent_hover } else { t.accent }),
        };
        self.fill(r, 8.0, bg);
        let face = if style == Style::Accent { Face::Semibold } else { Face::Regular };
        self.text_center(label, r, 12.5, fg, face);
        clicked
    }

    /// Round glyph button; `checked` paints it in the accent color.
    pub fn icon_button(&mut self, r: Rect, glyph: char, tip: &str, enabled: bool, checked: bool) -> bool {
        let key = id(("icon", tip, r.x as i32, r.y as i32));
        let clicked = enabled && self.click(key, r);
        let t = self.theme;
        let bg = if checked {
            t.accent
        } else if enabled && self.held(key, r) {
            t.panel_pressed
        } else if enabled && self.hovering(r) {
            t.panel_hover
        } else {
            CLEAR
        };
        self.fill(r, r.h / 2.0, bg);
        let fg = if checked { WHITE } else if enabled { t.text } else { alpha(t.muted, 90) };
        self.icon(glyph, r.cx(), r.cy(), 15.0, fg);
        self.tooltip(r, tip);
        clicked
    }

    /// iOS switch, 44×26. Returns the new state when clicked.
    pub fn switch(&mut self, x: f32, cy: f32, on: bool, key: u64) -> Option<bool> {
        let r = Rect::new(x, cy - 13.0, 44.0, 26.0);
        let clicked = self.click(key, r);
        let track = if on { self.theme.green } else { self.theme.groove };
        self.fill(r, 13.0, track);
        let knob = Rect::new(if on { r.x + 20.0 } else { r.x + 2.0 }, r.y + 2.0, 22.0, 22.0);
        self.shadow(knob, 11.0, 5.0, 1.5, 0.22);
        self.fill(knob, 11.0, WHITE);
        clicked.then_some(!on)
    }

    pub fn segmented(&mut self, r: Rect, labels: &[&str], selected: Option<usize>, key: u64) -> Option<usize> {
        let field = self.theme.field;
        self.fill(r, 9.0, field);
        let cell = (r.w - 4.0) / labels.len().max(1) as f32;
        let mut picked = None;
        for (i, label) in labels.iter().enumerate() {
            let c = Rect::new(r.x + 2.0 + cell * i as f32, r.y + 2.0, cell, r.h - 4.0);
            if self.click(id((key, i)), c) && selected != Some(i) {
                picked = Some(i);
            }
            let on = selected == Some(i);
            let (tile, ink) = (self.theme.segment, self.theme.text);
            if on {
                let tile_rect = Rect::new(c.x + 1.0, c.y, c.w - 2.0, c.h);
                self.shadow(tile_rect, 7.0, 5.0, 1.5, 0.14);
                self.fill(tile_rect, 7.0, tile);
            }
            self.text_center(label, c, 12.0, ink, if on { Face::Semibold } else { Face::Regular });
        }
        picked
    }

    /// Pop-up selector. Returns the new index after the menu is used.
    pub fn combo(&mut self, r: Rect, items: &[&str], selected: usize, key: u64) -> Option<usize> {
        if self.click(key, r) {
            self.popup = Some(Popup {
                id: key,
                anchor: r,
                items: items.iter().enumerate().map(|(i, s)| (s.to_string(), i == selected)).collect(),
            });
        }
        let t = self.theme;
        let bg = if self.hovering(r) { t.field_hover } else { t.field };
        self.fill(r, 8.0, bg);
        let label = items.get(selected).copied().unwrap_or("");
        let shown = self.elide_front(label, r.w - 34.0, 12.5);
        self.label(&shown, r.x + 10.0, r.cy(), 12.5, t.text);
        self.icon('\u{E8CB}', r.right() - 13.0, r.cy(), 10.0, t.muted);
        match self.state.picked {
            Some((owner, index)) if owner == key => {
                self.state.picked = None;
                self.changed = true;
                Some(index)
            }
            _ => None,
        }
    }

    /// Bare slider: 4px groove, white 18px thumb.
    pub fn slider(&mut self, r: Rect, value: f64, min: f64, max: f64, key: u64) -> Option<f64> {
        if self.input.pressed && self.hovering(r) {
            self.state.active = Some(key);
        }
        let mut result = None;
        let usable = (r.w - 18.0).max(1.0);
        if self.state.active == Some(key) {
            if self.input.down || self.input.released {
                let t = ((self.input.x - r.x - 9.0) / usable).clamp(0.0, 1.0) as f64;
                let next = min + t * (max - min);
                if (next - value).abs() > f64::EPSILON {
                    result = Some(next);
                    self.changed = true;
                }
            }
            if self.input.released {
                self.state.active = None;
            }
        }
        let shown = result.unwrap_or(value);
        let t = (((shown - min) / (max - min).max(1e-9)) as f32).clamp(0.0, 1.0);
        let (groove, accent, border) = (self.theme.groove, self.theme.accent, self.theme.border_soft);
        let track = Rect::new(r.x + 2.0, r.cy() - 2.0, r.w - 4.0, 4.0);
        self.fill(track, 2.0, groove);
        let cx = r.x + 9.0 + usable * t;
        self.fill(Rect::new(track.x, track.y, (cx - track.x).max(0.0), 4.0), 2.0, accent);
        let thumb = Rect::new(cx - 9.0, r.cy() - 9.0, 18.0, 18.0);
        self.shadow(thumb, 9.0, 5.0, 1.5, 0.28);
        self.fill(thumb, 9.0, WHITE);
        self.ring(cx, r.cy(), 9.0, 0.5, border);
        result
    }

    /// Labelled slider pill plus a value pill, 32 tall.
    pub fn slider_row(&mut self, r: Rect, label: &str, value: f64, min: f64, max: f64, shown: &str) -> Option<f64> {
        let key = id(("slider", label, r.x as i32));
        let pill = Rect::new(r.x, r.y + 2.0, r.w - 54.0, r.h - 4.0);
        let (field, ink) = (self.theme.field, self.theme.text);
        self.fill(pill, 8.0, field);
        self.label(label, pill.x + 11.0, pill.cy(), 11.5, ink);
        let start = pill.x + 14.0 + self.width(label, 11.5, Face::Regular).max(40.0);
        let next = self.slider(Rect::new(start, pill.y, pill.right() - start - 4.0, pill.h), value, min, max, key);
        let value_box = Rect::new(r.right() - 46.0, pill.y, 46.0, pill.h);
        self.fill(value_box, 8.0, field);
        self.text_center(shown, value_box, 11.5, ink, Face::Regular);
        next
    }

    /// Single-line editor. Returns true when the text changed.
    pub fn text_field(&mut self, r: Rect, value: &mut String, placeholder: &str, key: u64) -> bool {
        let hot = self.hovering(r);
        if self.input.pressed {
            if hot {
                if self.state.focus != Some(key) {
                    self.state.caret = value.chars().count();
                }
                self.state.focus = Some(key);
                self.state.select_all = self.input.double;
                self.changed = true;
            } else if self.state.focus == Some(key) {
                self.state.focus = None;
                self.changed = true;
            }
        }
        let focused = self.state.focus == Some(key);
        let mut changed = false;
        if focused {
            changed = edit_text(value, &mut self.state.caret, &mut self.state.select_all, self.input, false);
            if self.input.keys.iter().any(|&k| k == 0x0D || k == 0x1B) {
                self.state.focus = None;
            }
        }
        let t = self.theme;
        self.fill(r, 8.0, if hot || focused { t.field_hover } else { t.field });
        if focused {
            self.stroke(r, 8.0, 1.5, t.accent);
        }
        let x = r.x + 10.0;
        if value.is_empty() && !focused {
            self.label(placeholder, x, r.cy(), 12.5, t.muted);
        } else {
            let shown = self.elide_front(value, r.w - 20.0, 12.5);
            if focused && self.state.select_all && !value.is_empty() {
                let w = self.width(&shown, 12.5, Face::Regular);
                self.fill(Rect::new(x - 2.0, r.cy() - 9.0, w + 4.0, 18.0), 3.0, t.accent_soft);
            }
            self.label(&shown, x, r.cy(), 12.5, t.text);
            if focused {
                let hidden = value.chars().count().saturating_sub(shown.chars().count());
                let before: String = shown.chars().take(self.state.caret.saturating_sub(hidden)).collect();
                let caret_x = x + self.width(&before, 12.5, Face::Regular);
                self.fill(Rect::new(caret_x, r.cy() - 8.0, 1.5, 16.0), 0.0, t.accent);
            }
        }
        changed
    }

    /// Titled, collapsible inspector card. The caller draws the body when this
    /// returns true, then fills the card behind it with `card_back`.
    pub fn section_header(&mut self, x: f32, y: f32, w: f32, title: &str, chevron_space: f32) -> bool {
        let key = id(("section", title));
        let head = Rect::new(x, y, w - chevron_space, 34.0);
        if self.click(key, head) {
            if !self.state.collapsed.remove(&key) {
                self.state.collapsed.insert(key);
            }
        }
        let open = !self.state.collapsed.contains(&key);
        let (ink, muted) = (self.theme.text, self.theme.muted);
        self.text(title, x + 12.0, y + 19.0, 13.0, ink, Face::Semibold);
        self.icon(if open { '\u{E70D}' } else { '\u{E76C}' }, x + w - 17.0, y + 18.0, 10.0, muted);
        open
    }
}

/// Applies typed characters and editing keys. Returns true when `value` changed.
pub fn edit_text(value: &mut String, caret: &mut usize, select_all: &mut bool, input: &Input, multiline: bool) -> bool {
    let mut chars: Vec<char> = value.chars().collect();
    let before = value.clone();
    *caret = (*caret).min(chars.len());
    let insert = |chars: &mut Vec<char>, caret: &mut usize, select_all: &mut bool, text: &str| {
        if *select_all {
            chars.clear();
            *caret = 0;
            *select_all = false;
        }
        for ch in text.chars() {
            if !ch.is_control() || (multiline && ch == '\n') {
                chars.insert(*caret, ch);
                *caret += 1;
            }
        }
    };
    for &key in &input.keys {
        match key {
            0x08 | 0x2E if *select_all => {
                chars.clear();
                *caret = 0;
                *select_all = false;
            }
            0x08 if *caret > 0 => {
                *caret -= 1;
                chars.remove(*caret);
            }
            0x2E if *caret < chars.len() => {
                chars.remove(*caret);
            }
            0x25 => {
                *caret = caret.saturating_sub(1);
                *select_all = false;
            }
            0x27 => {
                *caret = (*caret + 1).min(chars.len());
                *select_all = false;
            }
            0x24 => *caret = 0,
            0x23 => *caret = chars.len(),
            0x41 if input.ctrl => *select_all = true,
            0x43 if input.ctrl => {
                let _ = screenstop_capture::copy_text(value);
            }
            0x56 if input.ctrl => {
                if let Some(text) = screenstop_capture::paste_text() {
                    let text = text.replace("\r\n", "\n");
                    insert(&mut chars, caret, select_all, &text);
                }
            }
            0x0D if multiline => insert(&mut chars, caret, select_all, "\n"),
            _ => {}
        }
    }
    if !input.ctrl || input.alt {
        insert(&mut chars, caret, select_all, &input.text);
    }
    *value = chars.into_iter().collect();
    *value != before
}
