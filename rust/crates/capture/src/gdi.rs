use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HDC, SRCCOPY,
};
use crate::RgbaImage;

pub fn capture_rect(x: i32, y: i32, width: i32, height: i32) -> Result<RgbaImage, String> {
    if width <= 0 || height <= 0 {
        return Err("capture rectangle is empty".into());
    }
    unsafe {
        let screen = GetDC(Some(HWND::default()));
        if screen.0.is_null() {
            return Err("GetDC failed".into());
        }
        let result = read_dc(screen, x, y, width, height);
        let _ = ReleaseDC(Some(HWND::default()), screen);
        result
    }
}

pub(crate) unsafe fn read_dc(source: HDC, x: i32, y: i32, width: i32, height: i32) -> Result<RgbaImage, String> {
    let memory = CreateCompatibleDC(Some(source));
    if memory.0.is_null() {
        return Err("CreateCompatibleDC failed".into());
    }
    let bitmap = CreateCompatibleBitmap(source, width, height);
    if bitmap.0.is_null() {
        let _ = DeleteDC(memory);
        return Err("CreateCompatibleBitmap failed".into());
    }
    let previous = SelectObject(memory, bitmap.into());
    let blit = BitBlt(memory, 0, 0, width, height, Some(source), x, y, SRCCOPY | CAPTUREBLT);
    if blit.is_err() {
        SelectObject(memory, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        return Err("BitBlt failed".into());
    }
    let image = dib_to_rgba(memory, bitmap, width, height);
    SelectObject(memory, previous);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(memory);
    image
}

pub(crate) unsafe fn dib_to_rgba(memory: HDC, bitmap: windows::Win32::Graphics::Gdi::HBITMAP, width: i32, height: i32) -> Result<RgbaImage, String> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..unsafe { std::mem::zeroed() }
        },
        ..unsafe { std::mem::zeroed() }
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    let lines = GetDIBits(
        memory,
        bitmap,
        0,
        height as u32,
        Some(bgra.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    if lines == 0 {
        return Err("GetDIBits failed".into());
    }
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    RgbaImage::new(width as u32, height as u32, bgra)
}
