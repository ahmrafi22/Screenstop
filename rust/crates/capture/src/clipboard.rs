use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::core::w;

use crate::RgbaImage;

pub fn copy_image(image: &RgbaImage, png: &[u8]) -> Result<(), String> {
    unsafe {
        OpenClipboard(None).map_err(|err| err.to_string())?;
        let result = (|| {
            EmptyClipboard().map_err(|err| err.to_string())?;
            set_png(png)?;
            set_dib(image)?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

unsafe fn set_png(png: &[u8]) -> Result<(), String> {
    let format = RegisterClipboardFormatW(w!("PNG"));
    if format == 0 {
        return Err("PNG clipboard format is unavailable".into());
    }
    let handle = copy_bytes(png)?;
    if SetClipboardData(format, Some(HANDLE(handle.0))).is_err() {
        return Err("SetClipboardData PNG failed".into());
    }
    Ok(())
}

unsafe fn set_dib(image: &RgbaImage) -> Result<(), String> {
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let row = image.width as usize * 4;
    let pixels = row * image.height as usize;
    let mut bytes = vec![0u8; header_size + pixels];
    let header = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: image.width as i32,
        biHeight: image.height as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: pixels as u32,
        ..std::mem::zeroed()
    };
    bytes[..header_size].copy_from_slice(std::slice::from_raw_parts((&header as *const BITMAPINFOHEADER).cast(), header_size));
    for y in 0..image.height {
        let src = ((image.height - 1 - y) * image.width * 4) as usize;
        let dst = header_size + y as usize * row;
        for x in 0..image.width as usize {
            let s = src + x * 4;
            let d = dst + x * 4;
            bytes[d] = image.pixels[s + 2];
            bytes[d + 1] = image.pixels[s + 1];
            bytes[d + 2] = image.pixels[s];
            bytes[d + 3] = 255;
        }
    }
    let handle = copy_bytes(&bytes)?;
    if SetClipboardData(8, Some(HANDLE(handle.0))).is_err() {
        return Err("SetClipboardData DIB failed".into());
    }
    Ok(())
}

unsafe fn copy_bytes(bytes: &[u8]) -> Result<HGLOBAL, String> {
    let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|err| err.to_string())?;
    let locked = GlobalLock(handle);
    if locked.is_null() {
        return Err("GlobalLock failed".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), locked.cast(), bytes.len());
    let _ = GlobalUnlock(handle);
    Ok(handle)
}

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

pub fn copy_text(text: &str) -> Result<(), String> {
    let bytes: Vec<u8> = text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    unsafe {
        OpenClipboard(None).map_err(|err| err.to_string())?;
        let result = (|| {
            EmptyClipboard().map_err(|err| err.to_string())?;
            let handle = copy_bytes(&bytes)?;
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(handle.0))).map(|_| ()).map_err(|err| err.to_string())
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn paste_text() -> Option<String> {
    let bytes = read_format(CF_UNICODETEXT)?;
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

pub fn has_image() -> bool {
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        IsClipboardFormatAvailable(png).is_ok() || IsClipboardFormatAvailable(CF_DIB).is_ok()
    }
}

/// Encoded image bytes on the clipboard: PNG when offered, else the DIB wrapped
/// in a BMP file header so any decoder can read it.
pub fn paste_image_file() -> Option<Vec<u8>> {
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if let Some(bytes) = read_format(png) {
        return Some(bytes);
    }
    let dib = read_format(CF_DIB)?;
    if dib.len() < 40 {
        return None;
    }
    let word = |at: usize| u32::from_le_bytes([dib[at], dib[at + 1], dib[at + 2], dib[at + 3]]);
    let header = word(0) as usize;
    let bits = u16::from_le_bytes([dib[14], dib[15]]) as u32;
    let compression = word(16);
    let mut colors = word(32) as usize;
    if colors == 0 && bits <= 8 {
        colors = 1 << bits;
    }
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let offset = 14 + header + masks + colors * 4;
    let mut file = Vec::with_capacity(14 + dib.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&(offset as u32).to_le_bytes());
    file.extend_from_slice(&dib);
    Some(file)
}

fn read_format(format: u32) -> Option<Vec<u8>> {
    unsafe {
        IsClipboardFormatAvailable(format).ok()?;
        OpenClipboard(None).ok()?;
        let result = (|| {
            let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
            let pointer = GlobalLock(handle);
            if pointer.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(pointer.cast::<u8>(), GlobalSize(handle)).to_vec();
            let _ = GlobalUnlock(handle);
            Some(bytes)
        })();
        let _ = CloseClipboard();
        result
    }
}
