//! Win32 screen and window capture, plus clipboard images.

mod gdi;
mod image;

pub use gdi::capture_rect;
pub use image::RgbaImage;
