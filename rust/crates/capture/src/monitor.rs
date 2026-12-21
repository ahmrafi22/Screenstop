use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: i32,
    pub work_height: i32,
    pub primary: bool,
}

impl Monitor {
    pub fn contains_point(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

pub fn monitors() -> Vec<Monitor> {
    let mut list = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(monitor_callback), LPARAM(&mut list as *mut Vec<Monitor> as isize));
    }
    list
}

pub fn cursor_pos() -> (i32, i32) {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    (point.x, point.y)
}

pub fn monitor_at(x: i32, y: i32) -> Option<Monitor> {
    let list = monitors();
    if let Some(found) = list.iter().copied().find(|m| m.contains_point(x, y)) {
        return Some(found);
    }
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = monitor;
    }
    list.into_iter().find(|monitor| monitor.primary).or_else(|| monitors().into_iter().next())
}

pub fn virtual_bounds(list: &[Monitor]) -> Option<Monitor> {
    let mut list = list.iter().copied();
    let first = list.next()?;
    let mut left = first.x;
    let mut top = first.y;
    let mut right = first.x + first.width;
    let mut bottom = first.y + first.height;
    for monitor in list {
        left = left.min(monitor.x);
        top = top.min(monitor.y);
        right = right.max(monitor.x + monitor.width);
        bottom = bottom.max(monitor.y + monitor.height);
    }
    Some(Monitor {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
        work_x: left,
        work_y: top,
        work_width: right - left,
        work_height: bottom - top,
        primary: false,
    })
}

unsafe extern "system" fn monitor_callback(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<Monitor>);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        let bounds = info.rcMonitor;
        let work = info.rcWork;
        list.push(Monitor {
            x: bounds.left,
            y: bounds.top,
            width: bounds.right - bounds.left,
            height: bounds.bottom - bounds.top,
            work_x: work.left,
            work_y: work.top,
            work_width: work.right - work.left,
            work_height: work.bottom - work.top,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    TRUE
}
