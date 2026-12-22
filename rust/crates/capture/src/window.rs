use std::collections::HashSet;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
}

use crate::gdi::{capture_rect, dib_to_rgba};
use crate::RgbaImage;

#[derive(Clone, Debug)]
pub struct WindowShot {
    pub hwnd: isize,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

const EXCLUDED_CLASSES: &[&str] = &["Progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow", "LockApp"];

pub fn list_windows(exclude_pid: u32) -> Vec<WindowShot> {
    let mut windows = Vec::new();
    let payload = (&mut windows, exclude_pid);
    unsafe {
        let _ = EnumWindows(Some(enum_callback), LPARAM(&payload as *const _ as isize));
    }
    windows
}

unsafe extern "system" fn enum_callback(hwnd: HWND, data: LPARAM) -> BOOL {
    let (windows, exclude_pid) = &mut *(data.0 as *mut (&mut Vec<WindowShot>, u32));
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return TRUE;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == *exclude_pid {
        return TRUE;
    }
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if style & WS_EX_TOOLWINDOW.0 != 0 {
        return TRUE;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 {
        return TRUE;
    }
    let class_name = class_name(hwnd);
    if EXCLUDED_CLASSES.iter().any(|name| name.eq_ignore_ascii_case(&class_name)) {
        return TRUE;
    }
    let title = window_title(hwnd);
    if title.trim().is_empty() {
        return TRUE;
    }
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return TRUE;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < 40 || height < 40 {
        return TRUE;
    }
    windows.push(WindowShot { hwnd: hwnd.0 as isize, title, x: rect.left, y: rect.top, width, height });
    TRUE
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len as usize])
}

fn window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..copied as usize])
}

pub fn capture_window(shot: &WindowShot) -> Result<RgbaImage, String> {
    let hwnd = HWND(shot.hwnd as *mut _);
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return Err("GetDC failed".into());
        }
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, shot.width, shot.height);
        let _ = ReleaseDC(None, screen);
        if memory.0.is_null() || bitmap.0.is_null() {
            if !memory.0.is_null() {
                let _ = DeleteDC(memory);
            }
            if !bitmap.0.is_null() {
                let _ = DeleteObject(bitmap.into());
            }
            return capture_rect(shot.x, shot.y, shot.width, shot.height);
        }
        let previous = SelectObject(memory, bitmap.into());
        let printed = PrintWindow(hwnd, memory, 2) != 0;
        let flat = !printed || is_flat(memory, bitmap, shot.width, shot.height);
        if flat {
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return capture_rect(shot.x, shot.y, shot.width, shot.height);
        }
        let image = dib_to_rgba(memory, bitmap, shot.width, shot.height);
        SelectObject(memory, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        image
    }
}

unsafe fn is_flat(memory: windows::Win32::Graphics::Gdi::HDC, bitmap: windows::Win32::Graphics::Gdi::HBITMAP, width: i32, height: i32) -> bool {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..std::mem::zeroed()
        },
        ..std::mem::zeroed()
    };
    let rows = height.min(8).max(1) as u32;
    let mut row = vec![0u8; width as usize * 4];
    let mut seen = HashSet::new();
    for index in 0..rows {
        let y = if rows == 1 { 0 } else { index * (height as u32 - 1) / (rows - 1) };
        let lines = GetDIBits(memory, bitmap, y, 1, Some(row.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        if lines == 0 {
            return true;
        }
        let step = (width as usize / 8).max(1);
        for pixel in row.chunks_exact(4).step_by(step) {
            seen.insert(u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]));
            if seen.len() > 2 {
                return false;
            }
        }
    }
    seen.len() <= 1
}
