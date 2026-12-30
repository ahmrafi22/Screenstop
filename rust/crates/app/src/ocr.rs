//! On-device text recognition with the Windows OCR engine.

use screenstop_capture::RgbaImage;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Blocking; run on a background thread.
pub fn recognize(image: &RgbaImage) -> Result<String, String> {
    let limit = OcrEngine::MaxImageDimension().map_err(|e| e.to_string())?;
    // Small crops read far better when enlarged.
    let longest = image.width.max(image.height).max(1);
    let scale = if longest < 1200 { 2.0 } else { 1.0f64 }.min(limit as f64 / longest as f64);
    let scaled = screenstop_render::resize(
        image,
        (image.width as f64 * scale).round() as u32,
        (image.height as f64 * scale).round() as u32,
    );
    let mut bgra = scaled.pixels.clone();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let run = || -> windows::core::Result<String> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&bgra)?;
        let buffer = writer.DetachBuffer()?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            scaled.width as i32,
            scaled.height as i32,
        )?;
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let result = engine.RecognizeAsync(&bitmap)?.get()?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string_lossy());
        }
        Ok(lines.join("\r\n"))
    };
    run().map_err(|e| format!("Windows text recognition is unavailable: {e}"))
}
