//! Win32 screen and window capture, plus clipboard images.

mod clipboard;
mod gdi;
mod image;
mod monitor;
mod window;

pub use clipboard::{copy_image, copy_text, has_image, paste_image_file, paste_text};
pub use gdi::capture_rect;
pub use image::RgbaImage;
pub use monitor::{cursor_pos, monitor_at, monitors, virtual_bounds, Monitor};
pub use window::{capture_window, list_windows, WindowShot};
