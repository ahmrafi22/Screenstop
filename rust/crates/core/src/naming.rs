use std::path::{Path, PathBuf};

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameStamp {
    pub timestamp: String,
    pub date: String,
    pub time: String,
}

impl NameStamp {
    pub fn new(timestamp: impl Into<String>, date: impl Into<String>, time: impl Into<String>) -> Self {
        Self { timestamp: timestamp.into(), date: date.into(), time: time.into() }
    }
}

pub fn build_file_name(pattern: &str, stamp: &NameStamp, capture_type: &str, extension: &str) -> String {
    let name = ensure_not_reserved(&sanitize(&expand(pattern, stamp, capture_type)));
    format!("{name}.{}", extension.trim_start_matches('.'))
}

pub fn expand(pattern: &str, stamp: &NameStamp, capture_type: &str) -> String {
    let mut result = pattern.to_string();
    result = result.replace("{timestamp}", &stamp.timestamp);
    result = result.replace("{date}", &stamp.date);
    result = result.replace("{time}", &stamp.time);
    result = result.replace("{type}", &sanitize(capture_type));
    strip_unknown_tokens(&result)
}

fn strip_unknown_tokens(input: &str) -> String {
    let mut cleaned = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('{') {
        cleaned.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find('}') {
            rest = &rest[start + end + 1..];
        } else {
            cleaned.push_str(&rest[start..]);
            return cleaned;
        }
    }
    cleaned.push_str(rest);
    cleaned
}

pub fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('-');
        } else {
            out.push(c);
        }
    }
    let result = out.trim().trim_end_matches(['.', ' ']);
    if result.is_empty() || result == "." || result == ".." {
        "Screenstop".to_string()
    } else {
        result.to_string()
    }
}

fn ensure_not_reserved(name: &str) -> String {
    let base = name.split('.').next().unwrap_or(name);
    if RESERVED.iter().any(|reserved| reserved.eq_ignore_ascii_case(base)) {
        format!("_{name}")
    } else {
        name.to_string()
    }
}

pub fn resolve_unique(directory: &Path, file_name: &str) -> PathBuf {
    let original = directory.join(file_name);
    if !original.exists() {
        return original;
    }
    let path = Path::new(file_name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Screenstop");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("png");
    for index in 1..=10_000 {
        let candidate = directory.join(format!("{stem} {index}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    original
}

/// Local calendar stamp for `{date}`, `{time}`, and `{timestamp}`.
pub fn local_stamp() -> NameStamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let local = secs + local_offset_secs();
    let days = local.div_euclid(86_400);
    let tod = local.rem_euclid(86_400);
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;
    let (year, month, day) = civil_from_days(days);
    NameStamp::new(
        format!("{year:04}-{month:02}-{day:02}-{hour:02}-{min:02}-{sec:02}"),
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{hour:02}-{min:02}-{sec:02}"),
    )
}

fn local_offset_secs() -> i64 {
    #[cfg(windows)]
    unsafe {
        let mut utc = SystemTime::default();
        let mut local = SystemTime::default();
        GetSystemTime(&mut utc);
        GetLocalTime(&mut local);
        systemtime_to_secs(&local) - systemtime_to_secs(&utc)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTime(lp: *mut SystemTime);
    fn GetLocalTime(lp: *mut SystemTime);
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
unsafe fn systemtime_to_secs(t: &SystemTime) -> i64 {
    let days = days_from_civil(i32::from(t.year), i32::from(t.month), i32::from(t.day));
    days * 86_400 + i64::from(t.hour) * 3600 + i64::from(t.minute) * 60 + i64::from(t.second)
}

fn days_from_civil(mut year: i32, month: i32, day: i32) -> i64 {
    year -= i32::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = (year - era * 400) as u32;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as u32;
    era as i64 * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp as i32 + if mp < 10 { 3 } else { -9 };
    (year + i32::from(month <= 2), month as u32, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp() -> NameStamp {
        NameStamp::new("2026-12-14-16-05-09", "2026-12-14", "16-05-09")
    }

    #[test]
    fn expands_tokens_and_strips_unknown() {
        assert_eq!(expand("Shot_{date}_{type}_{nope}", &stamp(), "region"), "Shot_2026-12-14_region_");
    }

    #[test]
    fn sanitize_replaces_invalid_characters() {
        assert_eq!(sanitize("a/b:c"), "a-b-c");
        assert_eq!(sanitize("   "), "Screenstop");
        assert_eq!(build_file_name("CON", &stamp(), "full", "png"), "_CON.png");
    }
}
