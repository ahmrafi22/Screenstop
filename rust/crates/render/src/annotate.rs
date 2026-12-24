//! Draws annotations in image pixel space (port of AnnotationRenderer).

use screenstop_capture::RgbaImage;
use screenstop_core::{Annotation, NormRect, Tool};
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::paint::{blur, solid};
use crate::text::{Face, Typeface};
use crate::{from_pixmap, to_pixmap};

const HIGHLIGHT_ALPHA: u8 = 110;

pub fn flatten(image: &RgbaImage, annotations: &[Annotation], fonts: &Typeface) -> RgbaImage {
    if annotations.is_empty() {
        return image.clone();
    }
    let source = to_pixmap(image);
    let mut target = source.clone();
    draw_annotations(&mut target, &source, annotations, fonts, None);
    from_pixmap(&target)
}

/// The box a new text annotation occupies, anchored at the origin.
pub fn text_rect(annotation: &Annotation, width: u32, height: u32, fonts: &Typeface) -> NormRect {
    let size = (annotation.font_size * width.max(height) as f64).max(8.0) as f32;
    let widest = annotation.text.split('\n').map(|line| fonts.width(line, size, Face::Regular)).fold(0.0f32, f32::max);
    let lines = annotation.text.split('\n').count();
    NormRect::new(
        0.0,
        0.0,
        widest as f64 / width.max(1) as f64,
        lines as f64 * size as f64 * 1.25 / height.max(1) as f64,
    )
}

fn density_scale(density: f64) -> f64 {
    if density < 0.0 { 1.0 } else { 0.25 + density.clamp(0.02, 1.0) * 3.75 }
}

/// `source` is the unannotated image at the same size, sampled by redactions.
/// `mask` clips everything to a region of a larger target.
pub fn draw_annotations(target: &mut Pixmap, source: &Pixmap, annotations: &[Annotation], fonts: &Typeface, mask: Option<&Mask>) {
    let (w, h) = (source.width() as f32, source.height() as f32);
    let max_dim = w.max(h) as f64;
    let id = Transform::identity();
    for a in annotations {
        let stroke_px = (a.stroke_width * max_dim).max(1.0) as f32;
        let color = a.color.to_bytes();
        let (x0, y0) = (a.rect.x as f32 * w, a.rect.y as f32 * h);
        let (x1, y1) = (a.rect.right() as f32 * w, a.rect.bottom() as f32 * h);
        let rect = Rect::from_ltrb(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
        let start = (a.start.x as f32 * w, a.start.y as f32 * h);
        let end = (a.end.x as f32 * w, a.end.y as f32 * h);
        let round = Stroke { width: stroke_px, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        let square = Stroke { width: stroke_px, ..Stroke::default() };
        match a.tool {
            Tool::Select => {}
            Tool::Rectangle => {
                if let Some(rect) = rect {
                    target.stroke_path(&PathBuilder::from_rect(rect), &solid(color), &square, id, mask);
                }
            }
            Tool::Ellipse => {
                if let Some(path) = rect.and_then(PathBuilder::from_oval) {
                    target.stroke_path(&path, &solid(color), &square, id, mask);
                }
            }
            Tool::Highlight => {
                let grown = rect.and_then(|r| Rect::from_xywh(r.x() - stroke_px / 2.0, r.y() - stroke_px / 2.0, r.width() + stroke_px, r.height() + stroke_px));
                if let Some(rect) = grown {
                    let tint = [color[0], color[1], color[2], HIGHLIGHT_ALPHA];
                    target.fill_path(&PathBuilder::from_rect(rect), &solid(tint), FillRule::Winding, id, mask);
                }
            }
            Tool::FilledRectangle => {
                if let Some(rect) = rect {
                    target.fill_path(&PathBuilder::from_rect(rect), &solid(color), FillRule::Winding, id, mask);
                }
            }
            Tool::Line => {
                let mut p = PathBuilder::new();
                p.move_to(start.0, start.1);
                p.line_to(end.0, end.1);
                if let Some(path) = p.finish() {
                    target.stroke_path(&path, &solid(color), &round, id, mask);
                }
            }
            Tool::Arrow => {
                let (dx, dy) = (end.0 - start.0, end.1 - start.1);
                let length = dx.hypot(dy);
                if length < 0.5 {
                    continue;
                }
                let head = (stroke_px * 5.0).max(12.0).min(length * 0.5);
                let (ux, uy) = (dx / length, dy / length);
                let mut shaft = PathBuilder::new();
                shaft.move_to(start.0, start.1);
                shaft.line_to(end.0 - ux * head * 0.75, end.1 - uy * head * 0.75);
                if let Some(path) = shaft.finish() {
                    target.stroke_path(&path, &solid(color), &round, id, mask);
                }
                let (bx, by) = (end.0 - ux * head, end.1 - uy * head);
                let half = head * 0.5;
                let mut tip = PathBuilder::new();
                tip.move_to(end.0, end.1);
                tip.line_to(bx - uy * half, by + ux * half);
                tip.line_to(bx + uy * half, by - ux * half);
                tip.close();
                if let Some(path) = tip.finish() {
                    target.fill_path(&path, &solid(color), FillRule::Winding, id, mask);
                }
            }
            Tool::Freehand => {
                let Some(first) = a.points.first() else { continue };
                let mut p = PathBuilder::new();
                p.move_to(first.x as f32 * w, first.y as f32 * h);
                for point in &a.points[1..] {
                    p.line_to(point.x as f32 * w, point.y as f32 * h);
                }
                if a.points.len() == 1 {
                    p.line_to(first.x as f32 * w + 0.1, first.y as f32 * h + 0.1);
                }
                if let Some(path) = p.finish() {
                    target.stroke_path(&path, &solid(color), &round, id, mask);
                }
            }
            Tool::Text => {
                if a.text.is_empty() {
                    continue;
                }
                let size = (a.font_size * max_dim).max(8.0) as f32;
                for (i, line) in a.text.split('\n').enumerate() {
                    fonts.draw_baseline(target, line, x0, y0 + i as f32 * size * 1.25 + size, size, color, Face::Regular, mask);
                }
            }
            Tool::NumberedCircle => {
                let radius = (x1 - x0).abs().min((y1 - y0).abs()) / 2.0;
                if radius < 1.0 {
                    continue;
                }
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
                    target.fill_path(&path, &solid(color), FillRule::Winding, id, mask);
                }
                let label = if a.number > 0 { a.number.to_string() } else { "?".into() };
                let size = radius * 1.1;
                let width = fonts.width(&label, size, Face::Bold);
                fonts.draw(target, &label, cx - width / 2.0, cy, size, [255; 4], Face::Bold, mask);
            }
            Tool::Pixelate => {
                if let Some((rx, ry, rw, rh)) = region(x0, y0, x1, y1, w, h) {
                    let block = (0.015 * max_dim * density_scale(a.density)).round().clamp(2.0, 96.0) as usize;
                    pixelate(target, source, rx, ry, rw, rh, block, mask);
                }
            }
            Tool::Blur => {
                if let Some((rx, ry, rw, rh)) = region(x0, y0, x1, y1, w, h) {
                    let sigma = (0.012 * max_dim * density_scale(a.density)).max(1.5) as f32;
                    blur_region(target, source, rx, ry, rw, rh, sigma, mask);
                }
            }
        }
    }
}

fn region(x0: f32, y0: f32, x1: f32, y1: f32, w: f32, h: f32) -> Option<(usize, usize, usize, usize)> {
    let left = x0.min(x1).clamp(0.0, w);
    let top = y0.min(y1).clamp(0.0, h);
    let right = x0.max(x1).clamp(0.0, w);
    let bottom = y0.max(y1).clamp(0.0, h);
    if right - left < 2.0 || bottom - top < 2.0 {
        return None;
    }
    let (rx, ry) = (left.floor() as usize, top.floor() as usize);
    let rw = ((right - left).ceil() as usize).min(w as usize - rx);
    let rh = ((bottom - top).ceil() as usize).min(h as usize - ry);
    Some((rx, ry, rw, rh))
}

fn pixelate(target: &mut Pixmap, source: &Pixmap, x: usize, y: usize, w: usize, h: usize, block: usize, mask: Option<&Mask>) {
    let (sw, dw) = (source.width() as usize, target.width() as usize);
    let (cols, rows) = ((w / block).max(1), (h / block).max(1));
    let data = target.data_mut();
    for py in 0..h {
        let cell_y = py * rows / h;
        let sy = y + ((cell_y * 2 + 1) * h / (rows * 2)).min(h - 1);
        for px in 0..w {
            let cell_x = px * cols / w;
            let sx = x + ((cell_x * 2 + 1) * w / (cols * 2)).min(w - 1);
            let from = (sy * sw + sx) * 4;
            let to = ((y + py) * dw + x + px) * 4;
            if mask.is_some_and(|m| m.data()[to / 4] < 128) {
                continue;
            }
            data[to..to + 4].copy_from_slice(&source.data()[from..from + 4]);
        }
    }
}

/// Blurs a padded copy of the region and feathers it back over the edges.
fn blur_region(target: &mut Pixmap, source: &Pixmap, x: usize, y: usize, w: usize, h: usize, sigma: f32, mask: Option<&Mask>) {
    let (sw, sh, dw) = (source.width() as usize, source.height() as usize, target.width() as usize);
    let pad = (sigma * 3.0).ceil() as usize;
    let (x0, y0) = (x.saturating_sub(pad), y.saturating_sub(pad));
    let (x1, y1) = ((x + w + pad).min(sw), (y + h + pad).min(sh));
    let (bw, bh) = (x1 - x0, y1 - y0);
    let mut patch = vec![0u8; bw * bh * 4];
    for row in 0..bh {
        let from = ((y0 + row) * sw + x0) * 4;
        patch[row * bw * 4..(row + 1) * bw * 4].copy_from_slice(&source.data()[from..from + bw * 4]);
    }
    blur(&mut patch, bw, bh, 4, sigma);
    let feather = (w.min(h) as f32 * 0.12).max(4.0).min(w.min(h) as f32 / 2.0);
    let data = target.data_mut();
    for py in y..y + h {
        let edge_y = ((py - y) as f32 + 1.0).min((y + h - py) as f32);
        for px in x..x + w {
            let edge_x = ((px - x) as f32 + 1.0).min((x + w - px) as f32);
            let mut a = (edge_x.min(edge_y) / (feather * 0.5)).clamp(0.0, 1.0);
            let to = (py * dw + px) * 4;
            if let Some(mask) = mask {
                a *= mask.data()[to / 4] as f32 / 255.0;
            }
            let from = ((py - y0) * bw + (px - x0)) * 4;
            for c in 0..4 {
                data[to + c] = (data[to + c] as f32 * (1.0 - a) + patch[from + c] as f32 * a).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filled_rectangle_covers_its_rect() {
        let image = RgbaImage::solid(100, 100, [255, 255, 255, 255]);
        let mut a = Annotation::new(Tool::FilledRectangle);
        a.rect = NormRect::new(0.2, 0.2, 0.4, 0.4);
        let fonts = Typeface::load();
        let out = flatten(&image, &[a], &fonts);
        assert_eq!(out.pixel(40, 40), [247, 56, 51, 255]);
        assert_eq!(out.pixel(80, 80), [255, 255, 255, 255]);
    }

    #[test]
    fn pixelate_removes_detail() {
        let mut image = RgbaImage::solid(200, 200, [255, 255, 255, 255]);
        for x in (0..200).step_by(2) {
            for y in 0..200 {
                let i = ((y * 200 + x) * 4) as usize;
                image.pixels[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let mut a = Annotation::new(Tool::Pixelate);
        a.rect = NormRect::new(0.0, 0.0, 1.0, 1.0);
        a.density = 1.0;
        let out = flatten(&image, &[a], &Typeface::load());
        assert_eq!(out.pixel(10, 10), out.pixel(11, 10));
    }
}
