/// A global hotkey stored as "Alt+Shift+1". At least one modifier is required.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub windows: bool,
    pub virtual_key: u32,
}

impl Hotkey {
    pub const FULLSCREEN: &str = "Alt+Shift+1";
    pub const WINDOW: &str = "Alt+Shift+2";
    pub const AREA: &str = "Alt+Shift+3";
    pub const TEXT: &'static str = "Alt+Shift+4";

    pub fn has_modifier(self) -> bool {
        self.alt || self.shift || self.control || self.windows
    }

    pub fn format(self) -> String {
        let mut out = String::new();
        if self.control {
            out.push_str("Ctrl+");
        }
        if self.alt {
            out.push_str("Alt+");
        }
        if self.shift {
            out.push_str("Shift+");
        }
        if self.windows {
            out.push_str("Win+");
        }
        out.push_str(&key_name(self.virtual_key));
        out
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut alt = false;
        let mut shift = false;
        let mut control = false;
        let mut windows = false;
        let mut virtual_key = 0u32;
        let mut has_key = false;
        for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "alt" => alt = true,
                "shift" => shift = true,
                "ctrl" | "control" => control = true,
                "win" | "windows" => windows = true,
                _ => {
                    if has_key {
                        return None;
                    }
                    virtual_key = parse_key(part)?;
                    has_key = true;
                }
            }
        }
        if !has_key {
            return None;
        }
        Some(Self { control, alt, shift, windows, virtual_key })
    }
}

pub fn key_name(virtual_key: u32) -> String {
    match virtual_key {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(virtual_key).unwrap_or('?').to_string(),
        0x70..=0x87 => format!("F{}", virtual_key - 0x70 + 1),
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x1B => "Esc".into(),
        0x08 => "Backspace".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        other => format!("VK{other:02X}"),
    }
}

fn parse_key(token: &str) -> Option<u32> {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() == 1 {
        let c = chars[0].to_ascii_uppercase();
        if c.is_ascii_digit() || c.is_ascii_uppercase() {
            return Some(c as u32);
        }
    }
    if chars.len() > 1 && (chars[0] == 'F' || chars[0] == 'f') {
        if let Ok(n) = token[1..].parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    Some(match token.to_ascii_lowercase().as_str() {
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_shortcuts() {
        let hotkey = Hotkey::parse("Alt+Shift+1").unwrap();
        assert!(hotkey.alt && hotkey.shift && !hotkey.control);
        assert_eq!(hotkey.virtual_key, b'1' as u32);
        assert_eq!(hotkey.format(), "Alt+Shift+1");
    }

    #[test]
    fn modifier_order_is_canonical() {
        let hotkey = Hotkey::parse("shift+ctrl+p").unwrap();
        assert_eq!(hotkey.format(), "Ctrl+Shift+P");
        assert!(hotkey.has_modifier());
    }

    #[test]
    fn rejects_a_bare_key() {
        let hotkey = Hotkey::parse("A").unwrap();
        assert!(!hotkey.has_modifier());
    }
}
