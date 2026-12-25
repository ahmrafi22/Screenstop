//! The C# app's iOS-style palette, light and dark.

use screenstop_core::AppearanceMode;
use windows::core::w;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

pub type Rgb = [u8; 4];

macro_rules! palette {
    ($($name:ident = $light:literal, $dark:literal;)+) => {
        #[derive(Clone, Copy)]
        pub struct Theme { pub dark: bool, $(pub $name: Rgb),+ }
        impl Theme {
            pub fn new(dark: bool) -> Self {
                Self { dark, $($name: argb(if dark { $dark } else { $light })),+ }
            }
        }
    };
}

fn argb(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8]
}

palette! {
    bg = 0xFFF2F2F7, 0xFF1C1C1E;
    raised = 0xFFFFFFFF, 0xFF2C2C2E;
    sidebar = 0xFFE9E9EF, 0xFF242426;
    panel = 0x1F787880, 0x3D767680;
    panel_hover = 0x2E787880, 0x52767680;
    panel_pressed = 0x42787880, 0x66767680;
    border = 0x4A3C3C43, 0x99545458;
    border_soft = 0x1F3C3C43, 0x59545458;
    text = 0xFF1C1C1E, 0xFFFFFFFF;
    muted = 0xFF86868B, 0xFF98989F;
    section = 0xFF6D6D72, 0xFFAEAEB2;
    accent = 0xFF007AFF, 0xFF0A84FF;
    accent_hover = 0xFF0A6FE3, 0xFF3D9BFF;
    accent_pressed = 0xFF005FC7, 0xFF0A6FD6;
    accent_soft = 0x24007AFF, 0x3D0A84FF;
    green = 0xFF34C759, 0xFF30D158;
    field = 0x17787880, 0x3D767680;
    field_hover = 0x26787880, 0x52767680;
    groove = 0x33787880, 0x5C787880;
    segment = 0xFFFFFFFF, 0xFF636366;
    menu = 0xFFFBFBFD, 0xFF2C2C2E;
    canvas = 0xFFE3E3E9, 0xFF121214;
    glass = 0xEBFFFFFF, 0xEB2C2C2E;
}

impl Theme {
    pub fn resolve(mode: AppearanceMode) -> Self {
        Self::new(match mode {
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
            AppearanceMode::System => system_is_dark(),
        })
    }
}

fn system_is_dark() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.0 == 0 && value == 0
}
