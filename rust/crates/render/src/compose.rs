//! Background, card, camera, blur, and watermark (port of BackgroundRenderer).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use screenstop_capture::RgbaImage;
use screenstop_core::{
    BackgroundSettings, BackgroundStyle, BlurEdgeMode, BlurGeometry, BorderStyle, FrameGeometry, Layout, Projection, RectD,
    StyleKind, Watermark, GRADIENTS, SOLIDS,
};
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path, Pattern, Pixmap, Point, Shader, SpreadMode,
    Stroke, Transform,
};

use crate::paint::{blur, drop_shadow, par_rows, rounded_path, sample, solid};
use crate::text::{Face, Typeface};
use crate::{from_pixmap, to_pixmap};

pub fn compose(content: &RgbaImage, settings: &BackgroundSettings, fonts: &Typeface) -> RgbaImage {
    if !settings.has_renderable_content() {
        return content.clone();
    }
    let layout = Layout::make(content.width as f64, content.height as f64, settings);
    let width = layout.canvas_w.ceil().max(1.0) as u32;
    let height = layout.canvas_h.ceil().max(1.0) as u32;
    let Some(mut result) = Pixmap::new(width, height) else { return content.clone() };
    let canvas = RectD::new(0.0, 0.0, width as f64, height as f64);
    draw_style(&mut result, &settings.style, canvas, None);

    let image_rect = aligned_image(&layout, content);
    let border = settings.border.pixel_thickness(content.width as f64, content.height as f64);
    let geometry = FrameGeometry::new(image_rect, image_rect.inset(-border, -border), settings);
    let blur_active = settings.progressive_blur.is_active();
    let displayed = if blur_active && settings.progressive_blur.edge_mode == BlurEdgeMode::Clipped {
        let mut pixmap = to_pixmap(content);
        progressive_blur(&mut pixmap, settings);
        pixmap
    } else {
        to_pixmap(content)
    };

    if settings.camera.has_effect() {
        let bounds = card_bounds(settings, &geometry, canvas);
        let projection = Projection::new(bounds, image_rect, canvas.w, canvas.h, &settings.camera);
        match compose_card(&displayed, settings, &geometry, bounds) {
            Some(card) => warp(&mut result, &card, bounds, &projection),
            None => draw_flat_card(&mut result, &displayed, settings, &geometry),
        }
    } else {
        draw_backing(&mut result, settings, &geometry, settings.is_enabled(), None);
        draw_content(&mut result, &displayed, &geometry);
    }
    if blur_active && settings.progressive_blur.edge_mode == BlurEdgeMode::Bleed {
        progressive_blur(&mut result, settings);
    }
    if settings.watermark.is_visible() {
        draw_watermark(&mut result, &settings.watermark, canvas, 1.0, fonts);
    }
    from_pixmap(&result)
}

pub fn aligned_image(layout: &Layout, content: &RgbaImage) -> RectD {
    let w = (content.width as f64).min(layout.canvas_w);
    let h = (content.height as f64).min(layout.canvas_h);
    RectD::new(
        layout.image.x.round().clamp(0.0, (layout.canvas_w - w).max(0.0)),
        layout.image.y.round().clamp(0.0, (layout.canvas_h - h).max(0.0)),
        w,
        h,
    )
}

fn rect_path(rect: RectD, radii: [f64; 4]) -> Option<Path> {
    rounded_path(rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32, radii.map(|r| r as f32))
}

fn gradient_shader(rect: RectD, start: (f64, f64), end: (f64, f64), stops: Vec<[u8; 4]>) -> Option<Shader<'static>> {
    let point = |p: (f64, f64)| Point::from_xy((rect.x + p.0 * rect.w) as f32, (rect.y + p.1 * rect.h) as f32);
    let last = (stops.len().max(2) - 1) as f32;
    let stops = stops
        .into_iter()
        .enumerate()
        .map(|(i, c)| GradientStop::new(i as f32 / last, tiny_skia::Color::from_rgba8(c[0], c[1], c[2], c[3])))
        .collect();
    LinearGradient::new(point(start), point(end), stops, SpreadMode::Pad, Transform::identity())
}

fn fill_shader(pixmap: &mut Pixmap, path: &Path, shader: Shader, mask: Option<&Mask>) {
    let paint = Paint { shader, anti_alias: true, ..Paint::default() };
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
}

fn bytes(rgb: [f64; 3]) -> [u8; 4] {
    [(rgb[0] * 255.0) as u8, (rgb[1] * 255.0) as u8, (rgb[2] * 255.0) as u8, 255]
}

thread_local! {
    static WALLPAPERS: RefCell<HashMap<String, Rc<Pixmap>>> = RefCell::default();
}

fn wallpaper(path: &str) -> Option<Rc<Pixmap>> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let key = format!("{path}|{modified:?}");
    WALLPAPERS.with(|cache| {
        if let Some(found) = cache.borrow().get(&key) {
            return Some(found.clone());
        }
        let decoded = crate::decode(std::path::Path::new(path)).ok()?;
        let pixmap = Rc::new(to_pixmap(&crate::downscale_max(&decoded, 4096)));
        let mut cache = cache.borrow_mut();
        if cache.len() >= 3 {
            cache.clear();
        }
        cache.insert(key, pixmap.clone());
        Some(pixmap)
    })
}

/// Fills `rect` with the chosen color, gradient, or wallpaper.
pub fn draw_style(pixmap: &mut Pixmap, style: &BackgroundStyle, rect: RectD, mask: Option<&Mask>) {
    let Some(path) = rect_path(rect, [0.0; 4]) else { return };
    match style.kind {
        StyleKind::None => {}
        StyleKind::Solid => {
            let color = SOLIDS.iter().find(|s| Some(s.id) == style.color_id.as_deref()).map_or([5, 5, 6, 255], |s| bytes(s.rgb));
            pixmap.fill_path(&path, &solid(color), FillRule::Winding, Transform::identity(), mask);
        }
        StyleKind::Gradient => {
            let shader = GRADIENTS
                .iter()
                .find(|g| Some(g.id) == style.gradient_id.as_deref())
                .and_then(|g| gradient_shader(rect, g.start, g.end, g.stops.map(bytes).to_vec()));
            match shader {
                Some(shader) => fill_shader(pixmap, &path, shader, mask),
                None => pixmap.fill_path(&path, &solid([0, 0, 0, 255]), FillRule::Winding, Transform::identity(), mask),
            }
        }
        StyleKind::Wallpaper => match style.wallpaper_path.as_deref().and_then(wallpaper) {
            Some(image) => {
                let scale = (rect.w / image.width() as f64).max(rect.h / image.height() as f64);
                let x = rect.mid_x() - image.width() as f64 * scale / 2.0;
                let y = rect.mid_y() - image.height() as f64 * scale / 2.0;
                let transform = Transform::from_row(scale as f32, 0.0, 0.0, scale as f32, x as f32, y as f32);
                let shader = Pattern::new((*image).as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, transform);
                fill_shader(pixmap, &path, shader, mask);
            }
            None => {
                pixmap.fill_path(&path, &solid([0, 0, 0, 255]), FillRule::Winding, Transform::identity(), mask);
                if let Some(inner) = rect_path(rect.inset(8.0, 8.0), [0.0; 4]) {
                    let stroke = Stroke { width: 2.0, ..Stroke::default() };
                    pixmap.stroke_path(&inner, &solid([255, 255, 255, 41]), &stroke, Transform::identity(), mask);
                }
            }
        },
    }
}

/// Shadow and border behind the image.
pub fn draw_backing(pixmap: &mut Pixmap, settings: &BackgroundSettings, g: &FrameGeometry, shadow: bool, mask: Option<&Mask>) {
    let bordered = settings.border.is_visible() && g.border_width > 0.0;
    let (rect, radii) = if bordered { (g.card, g.card_radii) } else { (g.image, g.image_radii) };
    if shadow {
        if let Some(layer) = settings.shadow_style.layer(settings.shadow, rect.w.min(rect.h)) {
            if let Some(caster) = rect_path(rect, radii) {
                // The hole stops inside the edge, so the shadow carries on under
                // the anti-aliased pixels instead of leaving a bright rim.
                let knockout = rect_path(rect.inset(1.0, 1.0), FrameGeometry::outset(radii, -1.0));
                // Skia's mask blur sigma is the layer radius itself.
                drop_shadow(
                    pixmap,
                    &caster,
                    layer.y_offset as f32,
                    (layer.radius * 0.57735 + 0.5) as f32,
                    layer.alpha as f32,
                    knockout.as_ref(),
                    mask,
                );
            }
        }
    }
    if !bordered {
        return;
    }
    let Some(card) = rect_path(g.card, g.card_radii) else { return };
    let opacity = settings.border.opacity.clamp(0.0, 1.0) * settings.border.color.alpha.clamp(0.0, 1.0);
    let [r, gr, b, _] = settings.border.color.bytes();
    let alpha = |v: f64| (v.clamp(0.0, 1.0) * 255.0) as u8;
    if settings.border.style == BorderStyle::Solid {
        pixmap.fill_path(&card, &solid([r, gr, b, alpha(opacity)]), FillRule::Winding, Transform::identity(), mask);
        return;
    }
    let diagonal = |rect: RectD, colors: Vec<[u8; 4]>| gradient_shader(rect, (0.0, 0.0), (1.0, 1.0), colors);
    // The glass ring is the card minus the image.
    let ring = {
        let mut builder = tiny_skia::PathBuilder::new();
        builder.push_path(&card);
        if let Some(inner) = rect_path(g.image, g.image_radii) {
            builder.push_path(&inner);
        }
        builder.finish()
    };
    if let (Some(ring), Some(shader)) = (ring, diagonal(g.card, vec![[r, gr, b, alpha(opacity * 1.2)], [r, gr, b, alpha(opacity * 0.72)]])) {
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        pixmap.fill_path(&ring, &paint, FillRule::EvenOdd, Transform::identity(), mask);
    }
    let offset = g.border_width * 0.35;
    let bevel = g.image.inset(-offset, -offset);
    let stroke = Stroke { width: (g.border_width * 0.35).max(1.0) as f32, ..Stroke::default() };
    for colors in [
        vec![[245, 245, 245, 89], [245, 245, 245, 0]],
        vec![[26, 32, 48, 0], [26, 32, 48, 41]],
    ] {
        if let (Some(path), Some(shader)) = (rect_path(bevel, FrameGeometry::outset(g.image_radii, offset)), diagonal(bevel, colors)) {
            let paint = Paint { shader, anti_alias: true, ..Paint::default() };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), mask);
        }
    }
}

/// Draws the image stretched into its rounded frame.
pub fn draw_content(pixmap: &mut Pixmap, image: &Pixmap, g: &FrameGeometry) {
    let Some(path) = rect_path(g.image, g.image_radii) else { return };
    let sx = g.image.w / image.width() as f64;
    let sy = g.image.h / image.height() as f64;
    let transform = Transform::from_row(sx as f32, 0.0, 0.0, sy as f32, g.image.x as f32, g.image.y as f32);
    let exact = (sx - 1.0).abs() < 1e-6 && (sy - 1.0).abs() < 1e-6;
    let quality = if exact { FilterQuality::Nearest } else { FilterQuality::Bilinear };
    let shader = Pattern::new(image.as_ref(), SpreadMode::Pad, quality, 1.0, transform);
    fill_shader(pixmap, &path, shader, None);
}

fn draw_flat_card(pixmap: &mut Pixmap, image: &Pixmap, settings: &BackgroundSettings, g: &FrameGeometry) {
    draw_backing(pixmap, settings, g, true, None);
    draw_content(pixmap, image, g);
}

/// The part of the canvas the card and its shadow can touch.
pub fn card_bounds(settings: &BackgroundSettings, g: &FrameGeometry, canvas: RectD) -> RectD {
    let bordered = settings.border.is_visible() && g.border_width > 0.0;
    let caster = if bordered { g.card } else { g.image };
    let radius = (if bordered { g.card_radii } else { g.image_radii }).into_iter().fold(0.0, f64::max);
    let spill = settings
        .shadow_style
        .layer(settings.shadow, caster.w.min(caster.h))
        .map_or(0.0, |layer| layer.radius * 3.2 + layer.y_offset.abs());
    let grown = caster.inset(-(spill + radius + 2.0), -(spill + radius + 2.0)).intersect(canvas);
    let (x, y) = (grown.x.round(), grown.y.round());
    let w = grown.w.round().min(canvas.max_x() - x);
    let h = grown.h.round().min(canvas.max_y() - y);
    if w <= 0.0 || h <= 0.0 { canvas } else { RectD::new(x, y, w, h) }
}

/// Renders the flat card into its own surface whose origin is `bounds`.
pub fn compose_card(content: &Pixmap, settings: &BackgroundSettings, g: &FrameGeometry, bounds: RectD) -> Option<Pixmap> {
    let mut surface = Pixmap::new(bounds.w.round().max(1.0) as u32, bounds.h.round().max(1.0) as u32)?;
    let shift = |r: RectD| RectD::new(r.x - bounds.x, r.y - bounds.y, r.w, r.h);
    let local = FrameGeometry { image: shift(g.image), card: shift(g.card), ..*g };
    draw_backing(&mut surface, settings, &local, true, None);
    draw_content(&mut surface, content, &local);
    Some(surface)
}

/// Composites `card` through the camera projection by inverse mapping.
pub fn warp(target: &mut Pixmap, card: &Pixmap, source: RectD, projection: &Projection) {
    let (tw, th) = (target.width() as usize, target.height() as usize);
    let bounds = projection.quad_bounds();
    let x0 = bounds.x.floor().max(0.0) as usize;
    let y0 = bounds.y.floor().max(0.0) as usize;
    let x1 = (bounds.max_x().ceil().max(0.0) as usize).min(tw);
    let y1 = (bounds.max_y().ceil().max(0.0) as usize).min(th);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (sw, sh) = (card.width() as usize, card.height() as usize);
    let data = card.data();
    let inverse = projection.inverse;
    let region = &mut target.data_mut()[y0 * tw * 4..y1 * tw * 4];
    par_rows(region, tw * 4, |row, out| {
        let y = (y0 + row) as f64 + 0.5;
        for x in x0..x1 {
            let (sx, sy) = inverse.apply(x as f64 + 0.5, y);
            let (u, v) = (sx - source.x - 0.5, sy - source.y - 0.5);
            if u < -1.0 || v < -1.0 || u > sw as f64 || v > sh as f64 {
                continue;
            }
            let mut px = sample(data, sw, sh, u as f32, v as f32);
            // Anti-alias the warped edges.
            let coverage = (u + 1.0).min(sw as f64 - u).min(1.0).clamp(0.0, 1.0)
                * (v + 1.0).min(sh as f64 - v).min(1.0).clamp(0.0, 1.0);
            if coverage < 1.0 {
                px = px.map(|c| (c as f64 * coverage) as u8);
            }
            if px[3] == 0 {
                continue;
            }
            let keep = 255 - px[3] as u32;
            let dst = &mut out[x * 4..x * 4 + 4];
            for c in 0..4 {
                dst[c] = (px[c] as u32 + (dst[c] as u32 * keep + 127) / 255).min(255) as u8;
            }
        }
    });
}

/// Sharp inside the focus, blurred outside it.
pub fn progressive_blur(pixmap: &mut Pixmap, settings: &BackgroundSettings) {
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let blur_settings = &settings.progressive_blur;
    let geometry = BlurGeometry::new(RectD::new(0.0, 0.0, w as f64, h as f64), blur_settings);
    let mut blurred = pixmap.data().to_vec();
    blur(&mut blurred, w, h, 4, geometry.render_radius as f32);
    let mode = blur_settings.mode;
    par_rows(pixmap.data_mut(), w * 4, |y, row| {
        for x in 0..w {
            let t = (geometry.amount(x as f64, y as f64, mode) * 255.0) as i32;
            if t == 0 {
                continue;
            }
            let from = (y * w + x) * 4;
            for c in 0..3 {
                let a = row[x * 4 + c] as i32;
                row[x * 4 + c] = (a + (blurred[from + c] as i32 - a) * t / 255) as u8;
            }
        }
    });
}

/// Repeats the text in a rotated grid. `scale` shrinks the font for previews.
pub fn draw_watermark(pixmap: &mut Pixmap, mark: &Watermark, rect: RectD, scale: f64, fonts: &Typeface) {
    let text = mark.text.trim();
    if text.is_empty() || rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let size = (mark.font_size * scale).max(1.0) as f32;
    let rows = (mark.density.round() as i32).max(2) as f64;
    let spacing_y = rect.h / rows;
    let spacing_x = (spacing_y * 2.2).max(1.0);
    let diagonal = rect.w.hypot(rect.h);
    let columns = ((diagonal / spacing_x).ceil() as i32).max(2);
    let row_count = ((diagonal / spacing_y).ceil() as i32).max(2);
    let origin_x = rect.mid_x() - columns as f64 * spacing_x / 2.0;
    let origin_y = rect.mid_y() - row_count as f64 * spacing_y / 2.0;

    let [r, g, b, _] = mark.color.bytes();
    let alpha = (mark.opacity.clamp(0.0, 0.75) * mark.color.alpha * 255.0) as u8;
    let width = fonts.width(text, size, Face::Semibold);
    let (sw, sh) = ((width.ceil() as u32 + 4).min(8192), (size * 1.6).ceil() as u32 + 4);
    let Some(mut sprite) = Pixmap::new(sw, sh) else { return };
    fonts.draw(&mut sprite, text, 2.0, sh as f32 / 2.0, size, [r, g, b, alpha], Face::Semibold, None);

    let Some(mut mask) = Mask::new(pixmap.width(), pixmap.height()) else { return };
    let Some(clip) = rect_path(rect, [0.0; 4]) else { return };
    mask.fill_path(&clip, FillRule::Winding, true, Transform::identity());
    let spin = Transform::from_rotate_at(-mark.rotation_degrees as f32, rect.mid_x() as f32, rect.mid_y() as f32);
    let paint = tiny_skia::PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
    for row in 0..=row_count {
        for column in 0..=columns {
            let cx = (origin_x + column as f64 * spacing_x) as f32;
            let cy = (origin_y + row as f64 * spacing_y) as f32;
            let place = spin.pre_translate(cx - sw as f32 / 2.0, cy - sh as f32 / 2.0);
            pixmap.draw_pixmap(0, 0, sprite.as_ref(), &paint, place, Some(&mask));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_pads_the_canvas_and_keeps_the_image() {
        let image = RgbaImage::solid(200, 100, [10, 200, 30, 255]);
        let settings = BackgroundSettings { style: BackgroundStyle::solid("white"), ..Default::default() };
        let out = compose(&image, &settings, &Typeface::load());
        assert_eq!((out.width, out.height), (216, 116));
        assert_eq!(out.pixel(108, 58), [10, 200, 30, 255]);
        assert_eq!(out.pixel(0, 0), [244, 244, 239, 255]);
    }

    #[test]
    fn shadow_reaches_the_card_edge() {
        let image = RgbaImage::solid(200, 100, [255, 255, 255, 255]);
        let settings = BackgroundSettings { style: BackgroundStyle::solid("white"), ..Default::default() };
        let out = compose(&image, &settings, &Typeface::load());
        // Just below the card must be shaded, not the bare background.
        let (below, bare) = (out.pixel(108, 108), out.pixel(0, 0));
        assert!(below[0] < bare[0], "{below:?} vs {bare:?}");
    }

    #[test]
    fn camera_tilt_keeps_the_background_corners() {
        let image = RgbaImage::solid(200, 100, [10, 200, 30, 255]);
        let mut settings = BackgroundSettings { style: BackgroundStyle::solid("black"), ..Default::default() };
        settings.camera.rotation_y_degrees = 30.0;
        let out = compose(&image, &settings, &Typeface::load());
        assert_eq!(out.pixel(0, 0), [5, 5, 6, 255]);
        assert_eq!(out.pixel(out.width / 2, out.height / 2), [10, 200, 30, 255]);
    }
}
