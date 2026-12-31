#![windows_subsystem = "windows"]

mod app;
mod ocr;
mod selftest;
mod shell;
mod theme;
mod ui;
mod views;
mod win;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let dir = screenstop_core::app_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("panic.txt"), info.to_string());
    }));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Drag and drop and the shell dialogs need OLE on this thread.
        let _ = OleInitialize(None);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--self-test") {
        let out = args.get(1).map_or_else(|| std::path::PathBuf::from("self-test"), Into::into);
        std::process::exit(selftest::run(&out));
    }

    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\ScreenstopRs.SingleInstance")) };
    if mutex.is_err() {
        return;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            if let Ok(existing) = FindWindowW(w!("ScreenstopRsRoot"), w!("Screenstop")) {
                let _ = PostMessageW(Some(existing), win::WM_SHOW_APP, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }
    win::run(win::App::new);
}
