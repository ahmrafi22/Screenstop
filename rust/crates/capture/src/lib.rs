//! Win32 screen and window capture, plus clipboard images.

mod gdi;
mod image;
mod monitor;
mod window;

pub use gdi::capture_rect;
pub use image::RgbaImage;
pub use monitor::{cursor_pos, monitor_at, monitors, virtual_bounds, Monitor};
pub use window::{capture_window, list_windows, WindowShot};
