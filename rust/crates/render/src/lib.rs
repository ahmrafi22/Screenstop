//! Annotation, background, and file encoding. `RgbaImage` is straight alpha,
//! `Pixmap` is premultiplied.

mod annotate;
mod compose;
mod paint;
mod text;

pub use annotate::{draw_annotations, flatten, text_rect};
pub use compose::*;
pub use paint::*;
pub use text::{Face, Typeface};
pub use tiny_skia;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use screenstop_capture::RgbaImage;
use screenstop_core::{AnnotationDocument, ExportFormat};
use tiny_skia::Pixmap;

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&image.pixels, image.width, image.height, ExtendedColorType::Rgba8)
        .map_err(|err| err.to_string())?;
    Ok(bytes)
}

pub fn encode(image: &RgbaImage, format: ExportFormat, quality: f64) -> Result<Vec<u8>, String> {
    match format {
        ExportFormat::Png => encode_png(image),
        ExportFormat::Jpeg => {
            let mut rgb = Vec::with_capacity(image.width as usize * image.height as usize * 3);
            for pixel in image.pixels.chunks_exact(4) {
                let a = pixel[3] as u32;
                for channel in 0..3 {
                    rgb.push(((pixel[channel] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
                }
            }
            let mut bytes = Vec::new();
            let q = (quality.clamp(0.1, 1.0) * 100.0).round() as u8;
            JpegEncoder::new_with_quality(&mut bytes, q)
                .write_image(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
                .map_err(|err| err.to_string())?;
            Ok(bytes)
        }
    }
}

pub fn decode(path: &std::path::Path) -> Result<RgbaImage, String> {
    decode_bytes(&std::fs::read(path).map_err(|err| err.to_string())?)
}

pub fn decode_bytes(bytes: &[u8]) -> Result<RgbaImage, String> {
    let decoded = image::load_from_memory(bytes).map_err(|err| err.to_string())?.into_rgba8();
    let (width, height) = decoded.dimensions();
    RgbaImage::new(width, height, decoded.into_raw())
}

/// The image with its saved sidecar (annotations and background) applied.
pub fn load_composited(path: &std::path::Path, fonts: &Typeface) -> Result<RgbaImage, String> {
    let image = decode(path)?;
    Ok(match AnnotationDocument::load(path) {
        Some(document) if document.has_content() => render_document(&image, &document, fonts),
        _ => image,
    })
}

pub fn render_document(image: &RgbaImage, document: &AnnotationDocument, fonts: &Typeface) -> RgbaImage {
    let annotated = flatten(image, &document.annotations, fonts);
    match &document.background {
        Some(background) if background.has_renderable_content() => compose(&annotated, background, fonts),
        _ => annotated,
    }
}

pub fn to_pixmap(image: &RgbaImage) -> Pixmap {
    let mut pixmap = Pixmap::new(image.width.max(1), image.height.max(1)).expect("pixmap");
    for (dst, src) in pixmap.data_mut().chunks_exact_mut(4).zip(image.pixels.chunks_exact(4)) {
        let a = src[3] as u32;
        if a == 255 {
            dst.copy_from_slice(src);
        } else {
            for i in 0..3 {
                dst[i] = ((src[i] as u32 * a + 127) / 255) as u8;
            }
            dst[3] = src[3];
        }
    }
    pixmap
}

pub fn from_pixmap(pixmap: &Pixmap) -> RgbaImage {
    let mut pixels = pixmap.data().to_vec();
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for i in 0..3 {
                px[i] = ((px[i] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage { width: pixmap.width(), height: pixmap.height(), pixels }
}

/// Area-averaging resize; good for the downscales previews and thumbnails need.
pub fn resize(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (width, height) = (width.max(1), height.max(1));
    if width == image.width && height == image.height {
        return image.clone();
    }
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let span = |i: u32, from: u32, to: u32| {
        let start = (i as u64 * from as u64 / to as u64) as u32;
        let end = (((i as u64 + 1) * from as u64).div_ceil(to as u64) as u32).clamp(start + 1, from);
        (start, end)
    };
    let columns: Vec<(u32, u32)> = (0..width).map(|x| span(x, image.width, width)).collect();
    par_rows(&mut pixels, width as usize * 4, |y, row| {
        let (y0, y1) = span(y as u32, image.height, height);
        for (x, &(x0, x1)) in columns.iter().enumerate() {
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                let from = ((sy * image.width + x0) * 4) as usize;
                let to = ((sy * image.width + x1) * 4) as usize;
                for px in image.pixels[from..to].chunks_exact(4) {
                    for i in 0..4 {
                        sum[i] += px[i] as u32;
                    }
                }
            }
            let count = (y1 - y0) * (x1 - x0);
            for i in 0..4 {
                row[x * 4 + i] = ((sum[i] + count / 2) / count) as u8;
            }
        }
    });
    RgbaImage { width, height, pixels }
}

/// Shrinks so the longest edge is at most `edge`.
pub fn downscale_max(image: &RgbaImage, edge: u32) -> RgbaImage {
    let longest = image.width.max(image.height);
    if longest <= edge {
        return image.clone();
    }
    let scale = edge as f64 / longest as f64;
    resize(image, (image.width as f64 * scale).round() as u32, (image.height as f64 * scale).round() as u32)
}
