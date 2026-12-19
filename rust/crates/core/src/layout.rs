//! Canvas layout, frame corners, camera projection, and focus-blur geometry.

use crate::{BackgroundSettings, BlurMode, CameraSettings, ProgressiveBlur};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectD {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectD {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn max_x(self) -> f64 {
        self.x + self.w
    }
    pub fn max_y(self) -> f64 {
        self.y + self.h
    }
    pub fn mid_x(self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn mid_y(self) -> f64 {
        self.y + self.h / 2.0
    }
    pub fn inset(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w - dx * 2.0, self.h - dy * 2.0)
    }
    pub fn scaled(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.w * s, self.h * s)
    }
    pub fn intersect(self, other: Self) -> Self {
        let (x0, y0) = (self.x.max(other.x), self.y.max(other.y));
        let (x1, y1) = (self.max_x().min(other.max_x()), self.max_y().min(other.max_y()));
        if x1 <= x0 || y1 <= y0 {
            return Self::new(self.mid_x(), self.mid_y(), 0.0, 0.0);
        }
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }
    pub fn corners(self) -> [(f64, f64); 4] {
        [(self.x, self.y), (self.max_x(), self.y), (self.max_x(), self.max_y()), (self.x, self.max_y())]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub canvas_w: f64,
    pub canvas_h: f64,
    pub card: RectD,
    pub image: RectD,
    pub padding: f64,
}

impl Layout {
    pub fn make(width: f64, height: f64, settings: &BackgroundSettings) -> Self {
        let content = RectD::new(0.0, 0.0, width.max(0.0), height.max(0.0));
        if width <= 0.0 || height <= 0.0 || !settings.requires_canvas_layout() {
            return Self { canvas_w: content.w, canvas_h: content.h, card: content, image: content, padding: 0.0 };
        }
        let alignment = settings.effective_alignment();
        let shortest = width.min(height);
        let border = settings.border.pixel_thickness(width, height);
        let (card_w, card_h) = (width + border * 2.0, height + border * 2.0);
        let normalized = if settings.is_enabled() {
            settings.padding
        } else if settings.uses_canvas_layout() {
            settings.padding.max(0.18)
        } else {
            0.0
        };
        let padding = (shortest * normalized).max(0.0);
        let side = |sticks: bool| if sticks { 0.0 } else { padding };
        let top = side(alignment.sticks_top());
        let bottom = side(alignment.sticks_bottom());
        let leading = side(alignment.sticks_leading());
        let trailing = side(alignment.sticks_trailing());
        let (mut canvas_w, mut canvas_h) = (card_w + leading + trailing, card_h + top + bottom);
        let aspect = if settings.uses_canvas_layout() { settings.aspect_ratio.value() } else { None };
        if let Some(ratio) = aspect {
            if canvas_w / canvas_h < ratio {
                canvas_w = canvas_h * ratio;
            } else {
                canvas_h = canvas_w / ratio;
            }
        }
        let available_w = canvas_w - leading - trailing;
        let available_h = canvas_h - top - bottom;
        let card = RectD::new(
            leading + (available_w - card_w).max(0.0) * alignment.x_factor(),
            top + (available_h - card_h).max(0.0) * alignment.y_factor(),
            card_w,
            card_h,
        );
        let mut layout = Self { canvas_w, canvas_h, card, image: card.inset(border, border), padding };
        layout.fit_camera(border, settings);
        layout
    }

    /// Grows the canvas until the projected card and its breathing room fit.
    fn fit_camera(&mut self, border: f64, settings: &BackgroundSettings) {
        if !settings.camera.has_effect() || self.canvas_w <= 0.0 || self.canvas_h <= 0.0 {
            return;
        }
        let shadow = settings
            .shadow_style
            .layer(settings.shadow, self.card.w.min(self.card.h))
            .map_or(0.0, |layer| layer.radius + layer.y_offset.abs());
        let breathing = self.padding.max(shadow);
        for _ in 0..2 {
            let projected = Projection::new(self.card, self.image, self.canvas_w, self.canvas_h, &settings.camera);
            let bounds = projected.quad_bounds();
            let need_w = bounds.w + breathing * 2.0;
            let need_h = bounds.h + breathing * 2.0;
            let grow_w = need_w > self.canvas_w;
            let grow_h = need_h > self.canvas_h;
            if !grow_w && !grow_h {
                break;
            }
            if grow_w {
                self.canvas_w = need_w.ceil();
            }
            if grow_h {
                self.canvas_h = need_h.ceil();
            }
            self.card = RectD::new(
                ((self.canvas_w - self.card.w) / 2.0).round(),
                ((self.canvas_h - self.card.h) / 2.0).round(),
                self.card.w,
                self.card.h,
            );
            self.image = self.card.inset(border, border);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FrameGeometry {
    pub image: RectD,
    pub card: RectD,
    /// Top-left, top-right, bottom-left, bottom-right.
    pub image_radii: [f64; 4],
    pub card_radii: [f64; 4],
    pub border_width: f64,
}

impl FrameGeometry {
    pub fn new(image: RectD, card: RectD, settings: &BackgroundSettings) -> Self {
        let horizontal = ((card.w - image.w) / 2.0).max(0.0);
        let vertical = ((card.h - image.h) / 2.0).max(0.0);
        let border_width = if settings.border.is_visible() { horizontal.min(vertical) } else { 0.0 };
        let base = if settings.requires_canvas_layout() {
            settings.corner_radius.max(0.0) * image.w.min(image.h)
        } else {
            0.0
        };
        let multipliers = settings.effective_alignment().corner_multipliers();
        let card_base = if base > 0.0 { base + border_width } else { 0.0 };
        Self {
            image,
            card,
            image_radii: multipliers.map(|m| base * m),
            card_radii: multipliers.map(|m| card_base * m),
            border_width,
        }
    }

    pub fn outset(radii: [f64; 4], amount: f64) -> [f64; 4] {
        radii.map(|r| if r > 0.0 { (r + amount).max(0.0) } else { 0.0 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [f64; 9]);

impl Homography {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    pub fn mapping(source: RectD, quad: [(f64, f64); 4]) -> Option<Self> {
        if source.w <= 0.0 || source.h <= 0.0 {
            return None;
        }
        let [p0, p1, p2, p3] = quad;
        let (dx1, dx2, dx3) = (p1.0 - p2.0, p3.0 - p2.0, p0.0 - p1.0 + p2.0 - p3.0);
        let (dy1, dy2, dy3) = (p1.1 - p2.1, p3.1 - p2.1, p0.1 - p1.1 + p2.1 - p3.1);
        let unit = if dx3.abs() < 0.000001 && dy3.abs() < 0.000001 {
            [p1.0 - p0.0, p3.0 - p0.0, p0.0, p1.1 - p0.1, p3.1 - p0.1, p0.1, 0.0, 0.0, 1.0]
        } else {
            let denominator = dx1 * dy2 - dx2 * dy1;
            if denominator.abs() <= 0.000001 {
                return None;
            }
            let g = (dx3 * dy2 - dx2 * dy3) / denominator;
            let h = (dx1 * dy3 - dx3 * dy1) / denominator;
            [
                p1.0 - p0.0 + g * p1.0,
                p3.0 - p0.0 + h * p3.0,
                p0.0,
                p1.1 - p0.1 + g * p1.1,
                p3.1 - p0.1 + h * p3.1,
                p0.1,
                g,
                h,
                1.0,
            ]
        };
        let [a, b, c, d, e, f, g, h, i] = unit;
        let (iw, ih) = (1.0 / source.w, 1.0 / source.h);
        Some(Self([
            a * iw,
            b * ih,
            c - a * source.x * iw - b * source.y * ih,
            d * iw,
            e * ih,
            f - d * source.x * iw - e * source.y * ih,
            g * iw,
            h * ih,
            i - g * source.x * iw - h * source.y * ih,
        ]))
    }

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        let w = g * x + h * y + i;
        if w.abs() <= 0.000001 {
            return (x, y);
        }
        ((a * x + b * y + c) / w, (d * x + e * y + f) / w)
    }

    pub fn inverted(&self) -> Option<Self> {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if det.abs() <= 0.000001 {
            return None;
        }
        let r = 1.0 / det;
        Some(Self([
            (e * i - f * h) * r,
            (c * h - b * i) * r,
            (b * f - c * e) * r,
            (f * g - d * i) * r,
            (a * i - c * g) * r,
            (c * d - a * f) * r,
            (d * h - e * g) * r,
            (b * g - a * h) * r,
            (a * e - b * d) * r,
        ]))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub quad: [(f64, f64); 4],
    pub forward: Homography,
    pub inverse: Homography,
}

impl Projection {
    pub fn identity(source: RectD) -> Self {
        Self { quad: source.corners(), forward: Homography::IDENTITY, inverse: Homography::IDENTITY }
    }

    pub fn new(source: RectD, image: RectD, canvas_w: f64, canvas_h: f64, camera: &CameraSettings) -> Self {
        if source.w <= 0.0 || source.h <= 0.0 || image.w <= 0.0 || image.h <= 0.0 {
            return Self::identity(source);
        }
        let pivot = (image.mid_x(), image.mid_y());
        let mut scale = camera.zoom.clamp(0.4, 2.5);
        if camera.projection_version < 2 {
            let raw = image.corners().map(|p| project_point(p, pivot, image, camera));
            let bounds = bounding(&raw);
            let fit = 1.0f64.min((image.w / bounds.w.max(1.0)).min(image.h / bounds.h.max(1.0)));
            scale *= fit;
        }
        let (pan_w, pan_h) = (camera.pan_x * canvas_w, camera.pan_y * canvas_h);
        let quad = source.corners().map(|p| {
            let raw = project_point(p, pivot, image, camera);
            (pivot.0 + (raw.0 - pivot.0) * scale + pan_w, pivot.1 + (raw.1 - pivot.1) * scale + pan_h)
        });
        match Homography::mapping(source, quad).and_then(|forward| forward.inverted().map(|inverse| (forward, inverse))) {
            Some((forward, inverse)) => Self { quad, forward, inverse },
            None => Self::identity(source),
        }
    }

    pub fn quad_bounds(&self) -> RectD {
        bounding(&self.quad)
    }
}

pub fn bounding(points: &[(f64, f64)]) -> RectD {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in points {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    RectD::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn project_point(point: (f64, f64), pivot: (f64, f64), image: RectD, camera: &CameraSettings) -> (f64, f64) {
    let mut v = [point.0 - pivot.0, point.1 - pivot.1, 0.0];
    v = rotate_x(v, camera.rotation_x_degrees.to_radians());
    v = rotate_y(v, camera.rotation_y_degrees.to_radians());
    if camera.projection_version < 2 {
        let tx = camera.tilt_x_degrees.to_radians().tan() * 0.42;
        let ty = camera.tilt_y_degrees.to_radians().tan() * 0.42;
        v = [v[0] + v[1] * ty, v[1] + v[0] * tx, v[2]];
    } else {
        v = rotate_y(v, -camera.tilt_x_degrees.to_radians());
        v = rotate_x(v, -camera.tilt_y_degrees.to_radians());
    }
    let fov = camera.field_of_view_degrees.clamp(18.0, 80.0);
    let longest = image.w.max(image.h);
    let focal = longest * (0.35 + 0.5 / (fov.to_radians() / 2.0).tan().max(0.01));
    let scale = focal / (focal - v[2]).max(focal * 0.12);
    let (x, y) = (v[0] * scale, v[1] * scale);
    let roll = camera.roll_degrees.to_radians();
    (pivot.0 + x * roll.cos() - y * roll.sin(), pivot.1 + x * roll.sin() + y * roll.cos())
}

fn rotate_x(v: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c]
}

fn rotate_y(v: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// Where the image stays sharp, in the pixel space of `extent` (top-left origin).
#[derive(Clone, Copy, Debug)]
pub struct BlurGeometry {
    pub focus: (f64, f64),
    pub normal: (f64, f64),
    pub transition: f64,
    pub radial_radius: f64,
    pub half_width: f64,
    pub render_radius: f64,
}

impl BlurGeometry {
    pub fn new(extent: RectD, settings: &ProgressiveBlur) -> Self {
        let focus = (
            extent.x + settings.focus_x.clamp(0.0, 1.0) * extent.w,
            extent.y + settings.focus_y.clamp(0.0, 1.0) * extent.h,
        );
        let angle = settings.direction_degrees.to_radians();
        let normal = (-angle.sin(), angle.cos());
        let shortest = extent.w.min(extent.h);
        let size = settings.focus_size.clamp(0.0, 1.0);
        let falloff = settings.falloff.clamp(0.0, 1.0);
        let corners = extent.corners();
        let max_radius = corners.iter().map(|c| (c.0 - focus.0).hypot(c.1 - focus.1)).fold(0.0, f64::max);
        let max_half = corners
            .iter()
            .map(|c| ((c.0 - focus.0) * normal.0 + (c.1 - focus.1) * normal.1).abs())
            .fold(0.0, f64::max);
        let min_radius = shortest * 0.04;
        let min_half = shortest * 0.025;
        Self {
            focus,
            normal,
            transition: shortest * (0.10 + falloff * 0.48),
            radial_radius: min_radius + size * (max_radius - min_radius).max(0.0),
            half_width: min_half + size * (max_half - min_half).max(0.0),
            render_radius: (settings.strength * shortest / 1000.0).max(0.5),
        }
    }

    /// 0 = sharp, 1 = fully blurred.
    pub fn amount(&self, x: f64, y: f64, mode: BlurMode) -> f64 {
        let (dx, dy) = (x - self.focus.0, y - self.focus.1);
        let (distance, inner) = match mode {
            BlurMode::Radial => (dx.hypot(dy), self.radial_radius),
            BlurMode::Directional => ((dx * self.normal.0 + dy * self.normal.1).abs(), self.half_width),
        };
        let t = ((distance - inner) / self.transition.max(0.0001)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}
