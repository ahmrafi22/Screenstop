//! Settings, geometry, and models shared by the Windows app.
//! No Win32 and no pixels. Mirrors Screenstop.Core so both apps read the same files.

mod annotation;
mod background;
mod cards;
mod editor;
mod geom;
mod hotkey;
mod layout;
mod naming;
mod settings;

pub use annotation::*;
pub use background::*;
pub use cards::*;
pub use editor::*;
pub use geom::*;
pub use hotkey::*;
pub use layout::*;
pub use naming::*;
pub use settings::*;

/// Writes through a temporary file so a crash never leaves half a document.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".tmp.{}", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

/// A random GUID string in the form .NET's `Guid` parser accepts.
pub fn new_guid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (a, b) = (word(), word());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        a as u16 & 0x0fff,
        (b >> 48) as u16 & 0x3fff | 0x8000,
        b & 0xffff_ffff_ffff
    )
}
