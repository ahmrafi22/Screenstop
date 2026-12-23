//! Pixel-space drawing primitives: rounded paths, blur, and soft shadows.

use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Transform};

/// Splits `buffer` into rows and fills them on every core.
pub fn par_rows(buffer: &mut [u8], stride: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    let rows = buffer.len() / stride.max(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    if threads <= 1 || buffer.len() < 256 * 1024 {
        for (y, row) in buffer.chunks_exact_mut(stride).enumerate() {
            work(y, row);
        }
        return;
    }
    let per = rows.div_ceil(threads);
    std::thread::scope(|scope| {
        for (index, block) in buffer.chunks_mut(per * stride).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (y, row) in block.chunks_exact_mut(stride).enumerate() {
                    work(index * per + y, row);
                }
            });
        }
    });
}

pub fn solid(color: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    paint
}

/// Rounded rectangle with top-left, top-right, bottom-left, bottom-right radii.
pub fn rounded_path(x: f32, y: f32, w: f32, h: f32, radii: [f32; 4]) -> Option<Path> {
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let limit = w.min(h) / 2.0;
    let [tl, tr, bl, br] = radii.map(|r| r.clamp(0.0, limit));
    const K: f32 = 0.552_284_8;
    let mut p = PathBuilder::new();
    p.move_to(x + tl, y);
    p.line_to(x + w - tr, y);
    if tr > 0.0 {
        p.cubic_to(x + w - tr + tr * K, y, x + w, y + tr - tr * K, x + w, y + tr);
    }
    p.line_to(x + w, y + h - br);
    if br > 0.0 {
        p.cubic_to(x + w, y + h - br + br * K, x + w - br + br * K, y + h, x + w - br, y + h);
    }
    p.line_to(x + bl, y + h);
    if bl > 0.0 {
        p.cubic_to(x + bl - bl * K, y + h, x, y + h - bl + bl * K, x, y + h - bl);
    }
    p.line_to(x, y + tl);
    if tl > 0.0 {
        p.cubic_to(x, y + tl - tl * K, x + tl - tl * K, y, x + tl, y);
    }
    p.close();
    p.finish()
}

pub fn fill_rounded(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, color: [u8; 4], mask: Option<&Mask>) {
    if let Some(path) = rounded_path(x, y, w, h, [radius; 4]) {
        pixmap.fill_path(&path, &solid(color), FillRule::Winding, Transform::identity(), mask);
    }
}

/// Box radii whose three passes approximate a gaussian of `sigma`.
fn box_radii(sigma: f32) -> [usize; 3] {
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut low = ideal.floor() as usize;
    if low % 2 == 0 {
        low = low.saturating_sub(1).max(1);
    }
    let l = low as f32;
    let m = ((12.0 * sigma * sigma - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round().max(0.0) as usize;
    let mut radii = [0; 3];
    for (i, r) in radii.iter_mut().enumerate() {
        *r = (if i < m { low } else { low + 2 }) / 2;
    }
    radii
}

fn box_rows(src: &[u8], dst: &mut [u8], w: usize, channels: usize, radius: usize) {
    let window = (radius * 2 + 1) as u32;
    let half = window / 2;
    par_rows(dst, w * channels, |y, out| {
        let row = &src[y * w * channels..(y + 1) * w * channels];
        let clamp = |i: isize| i.clamp(0, w as isize - 1) as usize * channels;
        let mut sum = [0u32; 4];
        for k in -(radius as isize)..=radius as isize {
            for c in 0..channels {
                sum[c] += row[clamp(k) + c] as u32;
            }
        }
        for x in 0..w {
            let add = clamp(x as isize + radius as isize + 1);
            let sub = clamp(x as isize - radius as isize);
            for c in 0..channels {
                out[x * channels + c] = ((sum[c] + half) / window) as u8;
                sum[c] = sum[c] + row[add + c] as u32 - row[sub + c] as u32;
            }
        }
    });
}

fn transpose(src: &[u8], dst: &mut [u8], w: usize, h: usize, channels: usize) {
    par_rows(dst, h * channels, |x, column| {
        for y in 0..h {
            let i = (y * w + x) * channels;
            column[y * channels..(y + 1) * channels].copy_from_slice(&src[i..i + channels]);
        }
    });
}

/// Gaussian-like blur of interleaved pixels (premultiplied RGBA or a mask).
pub fn blur(pixels: &mut [u8], w: usize, h: usize, channels: usize, sigma: f32) {
    if sigma < 0.5 || w == 0 || h == 0 {
        return;
    }
    let mut scratch = vec![0u8; pixels.len()];
    let radii = box_radii(sigma);
    for r in radii {
        box_rows(pixels, &mut scratch, w, channels, r);
        pixels.copy_from_slice(&scratch);
    }
    transpose(pixels, &mut scratch, w, h, channels);
    let mut second = vec![0u8; pixels.len()];
    for r in radii {
        box_rows(&scratch, &mut second, h, channels, r);
        scratch.copy_from_slice(&second);
    }
    transpose(&scratch, pixels, h, w, channels);
}

/// Composites a blurred black silhouette of `path`, shifted down by `dy`.
/// `knockout` stays clear so a translucent caster is not darkened. Large blurs
/// run at reduced resolution; the result is soft either way.
pub fn drop_shadow(pixmap: &mut Pixmap, path: &Path, dy: f32, sigma: f32, alpha: f32, knockout: Option<&Path>, clip: Option<&Mask>) {
    let bounds = path.bounds();
    let spill = sigma * 3.0 + 2.0;
    let x0 = (bounds.left() - spill).floor().max(0.0) as i32;
    let y0 = (bounds.top() + dy - spill).floor().max(0.0) as i32;
    let x1 = (bounds.right() + spill).ceil().min(pixmap.width() as f32) as i32;
    let y1 = (bounds.bottom() + dy + spill).ceil().min(pixmap.height() as f32) as i32;
    if x1 <= x0 || y1 <= y0 || alpha <= 0.0 {
        return;
    }
    let factor = (sigma / 5.0).floor().clamp(1.0, 8.0);
    let (mw, mh) = (((x1 - x0) as f32 / factor).ceil() as u32 + 1, ((y1 - y0) as f32 / factor).ceil() as u32 + 1);
    let Some(mut small) = Mask::new(mw, mh) else { return };
    let to_small = Transform::from_row(1.0 / factor, 0.0, 0.0, 1.0 / factor, -x0 as f32 / factor, (dy - y0 as f32) / factor);
    small.fill_path(path, FillRule::Winding, true, to_small);
    blur(small.data_mut(), mw as usize, mh as usize, 1, sigma / factor);

    let hole = knockout.and_then(|k| {
        let mut mask = Mask::new((x1 - x0) as u32, (y1 - y0) as u32)?;
        mask.fill_path(k, FillRule::Winding, true, Transform::from_translate(-x0 as f32, -y0 as f32));
        Some(mask)
    });
    let width = pixmap.width() as usize;
    let stride = width * 4;
    let data = small.data();
    let strength = alpha.min(1.0);
    let region = &mut pixmap.data_mut()[y0 as usize * stride..y1 as usize * stride];
    par_rows(region, stride, |row, out| {
        let sy = ((row as f32 + 0.5) / factor - 0.5).max(0.0);
        let (ya, fy) = (sy as usize, sy.fract());
        let yb = (ya + 1).min(mh as usize - 1);
        for col in 0..(x1 - x0) as usize {
            let sx = ((col as f32 + 0.5) / factor - 0.5).max(0.0);
            let (xa, fx) = (sx as usize, sx.fract());
            let xb = (xa + 1).min(mw as usize - 1);
            let w = mw as usize;
            let top = data[ya * w + xa] as f32 * (1.0 - fx) + data[ya * w + xb] as f32 * fx;
            let bottom = data[yb * w + xa] as f32 * (1.0 - fx) + data[yb * w + xb] as f32 * fx;
            let mut a = (top * (1.0 - fy) + bottom * fy) * strength;
            if let Some(hole) = &hole {
                a *= 1.0 - hole.data()[row * (x1 - x0) as usize + col] as f32 / 255.0;
            }
            let px = x0 as usize + col;
            if let Some(clip) = clip {
                a *= clip.data()[(y0 as usize + row) * width + px] as f32 / 255.0;
            }
            let a = a.round() as u32;
            if a == 0 {
                continue;
            }
            let i = px * 4;
            let keep = 255 - a;
            for c in 0..3 {
                out[i + c] = ((out[i + c] as u32 * keep + 127) / 255) as u8;
            }
            out[i + 3] = (a + (out[i + 3] as u32 * keep + 127) / 255).min(255) as u8;
        }
    });
}

/// Bilinear sample of premultiplied (or opaque) RGBA, clamped at the edges.
pub fn sample(data: &[u8], w: usize, h: usize, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (((x - x0 as f32) * 256.0) as u32, ((y - y0 as f32) * 256.0) as u32);
    let (a, b, c, d) = ((y0 * w + x0) * 4, (y0 * w + x1) * 4, (y1 * w + x0) * 4, (y1 * w + x1) * 4);
    std::array::from_fn(|i| {
        let top = data[a + i] as u32 * (256 - fx) + data[b + i] as u32 * fx;
        let bottom = data[c + i] as u32 * (256 - fx) + data[d + i] as u32 * fx;
        ((top * (256 - fy) + bottom * fy) >> 16) as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_a_flat_field_flat() {
        let mut data = vec![200u8; 40 * 30 * 4];
        blur(&mut data, 40, 30, 4, 4.0);
        assert!(data.iter().all(|&v| v == 200));
    }

    #[test]
    fn blur_spreads_a_dot() {
        let mut data = vec![0u8; 21 * 21];
        data[10 * 21 + 10] = 255;
        blur(&mut data, 21, 21, 1, 2.0);
        assert!(data[10 * 21 + 12] > 0 && data[12 * 21 + 10] > 0);
        assert!(data[10 * 21 + 10] < 255);
    }
}
