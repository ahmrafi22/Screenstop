//! Native windows and the message loop. Views draw into a pixmap; this module
//! presents it, routes input, and runs the commands views queue up.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Mutex;

use screenstop_capture::{cursor_pos, monitor_at, Monitor};
use screenstop_core::{CardLayout, PixelRect, Settings};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::Typeface;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint, GetDC, MonitorFromPoint, ReleaseDC, SelectObject,
    SetDIBitsToDevice, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HDC,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_MENU, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::Theme;
use crate::ui::{Input, Popup, Ui, UiState};

pub type WindowId = isize;

const WM_WAKE: u32 = WM_APP + 1;
pub const WM_TRAY: u32 = WM_APP + 2;
pub const WM_SHOW_APP: u32 = WM_APP + 3;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TICK_TIMER: usize = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Settings,
    Library,
    Editor(std::path::PathBuf),
    Preview,
    Pin,
    /// Area selection, window picker, and countdown: one at a time.
    Overlay,
    Hud,
    Menu,
    Prompt,
}

pub enum Shape {
    /// Standard window with a title bar; size is the client area in DIPs.
    Framed { w: f32, h: f32, min_w: f32, min_h: f32 },
    /// Borderless per-pixel-alpha window at physical pixel coordinates.
    Layered { rect: PixelRect, activate: bool },
}

pub struct Spec {
    pub kind: Kind,
    pub title: String,
    pub shape: Shape,
}

pub enum Cursor {
    Arrow,
    Hand,
    Cross,
    Text,
    Move,
}

pub trait View: Any {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx);
    /// Return true when the key was consumed.
    fn key(&mut self, _vk: u32, _input: &Input, _cx: &mut Cx) -> bool {
        false
    }
    /// Every pointer move, before the next paint.
    fn pointer_moved(&mut self, _input: &Input, _cx: &mut Cx) {}
    /// Called on the window's timer; return true to repaint.
    fn tick(&mut self, _cx: &mut Cx) -> bool {
        false
    }
    fn interval(&self) -> u32 {
        0
    }
    fn settings_changed(&mut self, _cx: &mut Cx) {}
    fn deactivated(&mut self, _cx: &mut Cx) {}
    /// Layered window opacity, 0..=255.
    fn opacity(&self) -> u8 {
        255
    }
    fn cursor(&self, _input: &Input) -> Option<Cursor> {
        None
    }
    fn as_any(&mut self) -> &mut dyn Any;
}

pub enum Cmd {
    Open(Spec, Box<dyn View>),
    Close(WindowId),
    /// Runs with no borrow held, so it may open modal dialogs.
    Later(Box<dyn FnOnce()>),
    With(Box<dyn FnOnce(&mut App)>),
}

/// What a view can reach: shared services plus a command queue.
pub struct Cx {
    pub settings: Settings,
    pub fonts: Rc<Typeface>,
    pub theme: Theme,
    pub cards: CardLayout,
    /// Captures waiting in the preview panel, newest first.
    pub stack: Vec<crate::views::preview::Entry>,
    pub window: WindowId,
    /// Device scale of the window currently being called.
    pub scale: f32,
    pub cmds: VecDeque<Cmd>,
}

impl Cx {
    pub fn close(&mut self) {
        let window = self.window;
        self.cmds.push_back(Cmd::Close(window));
    }
    pub fn open(&mut self, spec: Spec, view: impl View) {
        self.cmds.push_back(Cmd::Open(spec, Box::new(view)));
    }
    pub fn later(&mut self, work: impl FnOnce() + 'static) {
        self.cmds.push_back(Cmd::Later(Box::new(work)));
    }
    pub fn with(&mut self, work: impl FnOnce(&mut App) + 'static) {
        self.cmds.push_back(Cmd::With(Box::new(work)));
    }
    pub fn hwnd(&self) -> HWND {
        to_hwnd(self.window)
    }
}

pub struct Window {
    pub id: WindowId,
    pub kind: Kind,
    pub view: Option<Box<dyn View>>,
    pub state: UiState,
    pub input: Input,
    pub layered: bool,
    pub scale: f32,
    pixmap: Option<Pixmap>,
    pub dirty: bool,
    min: (f32, f32),
    tracking: bool,
    timer: u32,
    hand: bool,
    shown: bool,
    activate: bool,
}

pub struct App {
    pub windows: HashMap<WindowId, Window>,
    pub cx: Cx,
    pub root: HWND,
    pub quit: bool,
    pub tray_added: bool,
    pub hotkeys_on: bool,
    pub login: Option<bool>,
    pub last_hotkey: std::time::Instant,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static PENDING_DPI: Cell<bool> = const { Cell::new(false) };
}

static POSTED: Mutex<Vec<Box<dyn FnOnce(&mut App) + Send>>> = Mutex::new(Vec::new());
static ROOT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Hands work from a background thread back to the UI thread.
pub fn post(work: impl FnOnce(&mut App) + Send + 'static) {
    if let Ok(mut queue) = POSTED.lock() {
        queue.push(Box::new(work));
    }
    let root = to_hwnd(ROOT.load(std::sync::atomic::Ordering::SeqCst));
    unsafe {
        let _ = PostMessageW(Some(root), WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Runs `work` on the app, unless it is already borrowed further up the stack.
pub fn with<R>(work: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(work)))
}

pub fn to_hwnd(id: WindowId) -> HWND {
    HWND(id as *mut _)
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}

pub fn app_icon() -> HICON {
    unsafe {
        let handle = LoadImageW(Some(instance()), PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED);
        HICON(handle.unwrap_or_default().0)
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub fn monitor_at_cursor() -> Monitor {
    let (x, y) = cursor_pos();
    monitor_at(x, y).unwrap_or(Monitor {
        x: 0, y: 0, width: 1280, height: 720, work_x: 0, work_y: 0, work_width: 1280, work_height: 680, primary: true,
    })
}

pub fn scale_at(x: i32, y: i32) -> f32 {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (dx as f32 / 96.0).max(1.0)
    }
}

/// Registers classes, creates the hidden root window, and runs until quit.
pub fn run(app_init: impl FnOnce(Cx, HWND) -> App) {
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        for (name, style) in [
            (w!("ScreenstopRsRoot"), CS_HREDRAW),
            (w!("ScreenstopRsLayered"), CS_DBLCLKS),
            (w!("ScreenstopRsFrame"), CS_DBLCLKS),
        ] {
            let class = WNDCLASSW {
                style,
                lpfnWndProc: Some(wndproc),
                hInstance: instance(),
                hCursor: cursor,
                hIcon: app_icon(),
                lpszClassName: name,
                ..Default::default()
            };
            let _ = RegisterClassW(&class);
        }
        let Ok(root) = CreateWindowExW(
            WS_EX_TOOLWINDOW, w!("ScreenstopRsRoot"), w!("Screenstop"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance()), None,
        ) else {
            return;
        };
        ROOT.store(root.0 as isize, std::sync::atomic::Ordering::SeqCst);

        let settings = Settings::load();
        let cx = Cx {
            theme: Theme::resolve(settings.appearance),
            fonts: Rc::new(Typeface::load()),
            cards: CardLayout::load(),
            stack: Vec::new(),
            settings,
            window: 0,
            scale: 1.0,
            cmds: VecDeque::new(),
        };
        APP.with(|cell| *cell.borrow_mut() = Some(app_init(cx, root)));
        with(App::startup);
        run_commands();

        let mut message = MSG::default();
        'outer: loop {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    break 'outer;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
                run_commands();
            }
            with(App::render_dirty);
            run_commands();
            if with(|app| app.quit).unwrap_or(false) {
                break;
            }
            let idle = with(|app| app.cx.cmds.is_empty() && app.windows.values().all(|w| !w.dirty)).unwrap_or(true);
            if idle {
                let _ = WaitMessage();
            }
        }
        with(App::shutdown);
        APP.with(|cell| cell.borrow_mut().take());
    }
}

pub fn run_commands() {
    loop {
        let Some(Some(cmd)) = with(|app| app.cx.cmds.pop_front()) else { break };
        match cmd {
            Cmd::Later(work) => work(),
            Cmd::With(work) => {
                with(work);
            }
            Cmd::Open(spec, view) => {
                with(|app| app.open(spec, view));
            }
            Cmd::Close(id) => {
                with(|app| app.close(id));
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match with(|app| app.message(hwnd, msg, wparam, lparam)) {
        Some(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl App {
    pub fn find(&self, kind: &Kind) -> Option<WindowId> {
        self.windows.values().find(|w| &w.kind == kind).map(|w| w.id)
    }

    /// Calls `work` on the view of window `id` if it has type `T`.
    pub fn view_of<T: View, R>(&mut self, id: WindowId, work: impl FnOnce(&mut T, &mut Cx) -> R) -> Option<R> {
        let window = self.windows.get_mut(&id)?;
        let view = window.view.as_mut()?.as_any().downcast_mut::<T>()?;
        window.dirty = true;
        self.cx.window = id;
        Some(work(view, &mut self.cx))
    }

    pub fn open(&mut self, spec: Spec, view: Box<dyn View>) -> WindowId {
        let (hwnd, layered, scale, min, activate) = unsafe {
            let title = wide(&spec.title);
            match spec.shape {
                Shape::Framed { w, h, min_w, min_h } => {
                    let monitor = monitor_at_cursor();
                    let scale = scale_at(monitor.x + monitor.width / 2, monitor.y + monitor.height / 2);
                    let style = WS_OVERLAPPEDWINDOW;
                    let mut rect = RECT { left: 0, top: 0, right: (w * scale) as i32, bottom: (h * scale) as i32 };
                    let _ = AdjustWindowRectExForDpi(&mut rect, style, false, WINDOW_EX_STYLE(0), (scale * 96.0) as u32);
                    let width = (rect.right - rect.left).min(monitor.work_width);
                    let height = (rect.bottom - rect.top).min(monitor.work_height);
                    let x = monitor.work_x + (monitor.work_width - width) / 2;
                    let y = monitor.work_y + (monitor.work_height - height) / 2;
                    let hwnd = CreateWindowExW(
                        WS_EX_APPWINDOW, w!("ScreenstopRsFrame"), PCWSTR(title.as_ptr()), style, x, y, width, height,
                        None, None, Some(instance()), None,
                    );
                    (hwnd, false, scale, (min_w, min_h), true)
                }
                Shape::Layered { rect, activate } => {
                    let scale = scale_at(rect.x + rect.width / 2, rect.y + rect.height / 2);
                    let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
                    if !activate {
                        ex |= WS_EX_NOACTIVATE;
                    }
                    let hwnd = CreateWindowExW(
                        ex, w!("ScreenstopRsLayered"), PCWSTR(title.as_ptr()), WS_POPUP, rect.x, rect.y, rect.width.max(1),
                        rect.height.max(1), None, None, Some(instance()), None,
                    );
                    (hwnd, true, scale, (0.0, 0.0), activate)
                }
            }
        };
        let Ok(hwnd) = hwnd else { return 0 };
        let id = hwnd.0 as isize;
        self.windows.insert(
            id,
            Window {
                id,
                kind: spec.kind,
                view: Some(view),
                state: UiState::default(),
                input: Input { x: -1.0, y: -1.0, ..Input::default() },
                layered,
                scale,
                pixmap: None,
                dirty: true,
                min,
                tracking: false,
                timer: 0,
                hand: false,
                shown: false,
                activate,
            },
        );
        self.apply_affinity(id);
        if !layered {
            self.tint(hwnd);
        }
        self.render(id);
        id
    }

    pub fn close(&mut self, id: WindowId) {
        if let Some(window) = self.windows.remove(&id) {
            unsafe {
                let _ = DestroyWindow(to_hwnd(id));
            }
            if window.kind == Kind::Settings && !self.quit {
                self.bind_hotkeys(true);
            }
        }
    }

    pub fn place(&mut self, id: WindowId, rect: PixelRect) {
        unsafe {
            let _ = SetWindowPos(to_hwnd(id), None, rect.x, rect.y, rect.width, rect.height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if let Some(window) = self.windows.get_mut(&id) {
            window.dirty = true;
        }
    }

    /// Keeps preview cards, pins, and notices out of screenshots unless asked
    /// otherwise. Ordinary windows can always be captured.
    pub fn apply_affinity(&self, id: WindowId) {
        let floating = self.windows.get(&id).is_some_and(|w| matches!(w.kind, Kind::Preview | Kind::Pin | Kind::Hud));
        if !floating {
            return;
        }
        let affinity = if self.cx.settings.include_app_windows_in_captures { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE };
        unsafe {
            let _ = SetWindowDisplayAffinity(to_hwnd(id), affinity);
        }
    }

    /// Tints the native title bar to match the theme.
    pub fn tint(&self, hwnd: HWND) {
        let set = |attribute: i32, value: u32| unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attribute), (&value as *const u32).cast(), 4);
        };
        let colorref = |c: [u8; 4]| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16;
        set(20, self.cx.theme.dark as u32);
        set(35, colorref(self.cx.theme.bg));
        set(36, colorref(self.cx.theme.text));
    }

    pub fn render_dirty(&mut self) {
        let dirty: Vec<WindowId> = self.windows.values().filter(|w| w.dirty).map(|w| w.id).collect();
        for id in dirty {
            self.render(id);
        }
    }

    pub fn render(&mut self, id: WindowId) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        let hwnd = to_hwnd(id);
        window.dirty = false;
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let (width, height) = (width as u32, height as u32);
        if window.pixmap.as_ref().is_none_or(|p| p.width() != width || p.height() != height) {
            window.pixmap = Pixmap::new(width, height);
        }
        let (Some(pixmap), Some(mut view)) = (window.pixmap.as_mut(), window.view.take()) else { return };
        pixmap.data_mut().fill(0);
        self.cx.window = id;
        let (popup, changed, hand, waiting);
        {
            let mut ui = Ui::new(pixmap, self.cx.fonts.clone(), self.cx.theme, &window.input, &mut window.state, window.scale);
            view.paint(&mut ui, &mut self.cx);
            ui.finish();
            popup = ui.popup.take();
            changed = ui.changed;
            hand = ui.hand;
            waiting = ui.state.tooltip_waiting;
        }
        window.input.end_frame();
        window.hand = hand;
        if changed {
            window.dirty = true;
        }
        let interval = match view.interval() {
            0 if waiting => 120,
            other => other,
        };
        if interval != window.timer {
            unsafe {
                if interval == 0 {
                    let _ = KillTimer(Some(hwnd), TICK_TIMER);
                } else {
                    SetTimer(Some(hwnd), TICK_TIMER, interval, None);
                }
            }
            window.timer = interval;
        }
        let opacity = view.opacity();
        window.view = Some(view);
        if let Some(pixmap) = &window.pixmap {
            if window.layered {
                present_layered(hwnd, pixmap, opacity);
            } else if window.shown {
                unsafe {
                    let dc = GetDC(Some(hwnd));
                    blit(dc, pixmap);
                    ReleaseDC(Some(hwnd), dc);
                }
            }
        }
        if !window.shown {
            window.shown = true;
            let activate = window.activate;
            unsafe {
                let _ = ShowWindow(hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
                if activate {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = SetFocus(Some(hwnd));
                }
            }
            if let Some(window) = self.windows.get_mut(&id) {
                window.dirty = true;
            }
        }
        if let Some(popup) = popup {
            self.open_popup(id, popup);
        }
    }

    fn open_popup(&mut self, owner: WindowId, popup: Popup) {
        let Some(window) = self.windows.get(&owner) else { return };
        let mut origin = POINT {
            x: (popup.anchor.x * window.scale) as i32,
            y: (popup.anchor.bottom() * window.scale) as i32 + 4,
        };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(to_hwnd(owner), &mut origin);
        }
        let key = popup.id;
        let items = popup
            .items
            .into_iter()
            .map(|(label, checked)| crate::views::menu::Item { label, checked, ..Default::default() })
            .collect();
        crate::views::menu::open(&mut self.cx, items, (origin.x, origin.y), move |index| {
            with(|app| {
                if let Some(window) = app.windows.get_mut(&owner) {
                    window.state.picked = Some((key, index));
                    window.dirty = true;
                }
            });
        });
    }

    fn message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let id = hwnd.0 as isize;
        if hwnd == self.root {
            return self.root_message(msg, wparam, lparam);
        }
        if msg == WM_HOTKEY {
            return None;
        }
        let window = self.windows.get_mut(&id)?;
        let scale = window.scale;
        let point = || {
            let x = (lparam.0 & 0xffff) as u16 as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as f32;
            (x / scale, y / scale)
        };
        let modifiers = |input: &mut Input| unsafe {
            input.ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            input.shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            input.alt = GetKeyState(VK_MENU.0 as i32) < 0;
            input.space = GetKeyState(VK_SPACE.0 as i32) < 0;
        };
        match msg {
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT if !window.layered => {
                unsafe {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    if let Some(pixmap) = &window.pixmap {
                        blit(dc, pixmap);
                    }
                    let _ = EndPaint(hwnd, &paint);
                }
            }
            WM_SIZE => {
                if wparam.0 as u32 != SIZE_MINIMIZED {
                    self.render(id);
                }
            }
            WM_GETMINMAXINFO if !window.layered => {
                let limits = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                limits.ptMinTrackSize.x = (window.min.0 * scale) as i32;
                limits.ptMinTrackSize.y = (window.min.1 * scale) as i32;
            }
            WM_DPICHANGED => {
                window.scale = (wparam.0 & 0xffff) as f32 / 96.0;
                if !window.layered {
                    let target = unsafe { &*(lparam.0 as *const RECT) };
                    let rect = PixelRect::new(target.left, target.top, target.right - target.left, target.bottom - target.top);
                    self.place(id, rect);
                }
            }
            WM_MOUSEACTIVATE if !window.activate => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                if !window.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut track);
                    }
                    window.tracking = true;
                }
                (window.input.x, window.input.y) = point();
                modifiers(&mut window.input);
                window.dirty = true;
                if let Some(mut view) = window.view.take() {
                    self.cx.window = id;
                    self.cx.scale = scale;
                    view.pointer_moved(&window.input, &mut self.cx);
                    window.view = Some(view);
                }
            }
            WM_MOUSELEAVE => {
                window.tracking = false;
                if !window.input.down {
                    window.input.x = -1.0;
                    window.input.y = -1.0;
                    window.dirty = true;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                (window.input.x, window.input.y) = point();
                (window.input.press_x, window.input.press_y) = point();
                modifiers(&mut window.input);
                window.input.down = true;
                window.input.pressed = true;
                window.input.double = msg == WM_LBUTTONDBLCLK;
                unsafe {
                    SetCapture(hwnd);
                }
                self.render(id);
            }
            WM_LBUTTONUP => {
                (window.input.x, window.input.y) = point();
                modifiers(&mut window.input);
                window.input.down = false;
                window.input.released = true;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.render(id);
            }
            WM_CAPTURECHANGED => {
                if window.input.down {
                    window.input.down = false;
                    window.dirty = true;
                }
            }
            WM_RBUTTONUP => {
                (window.input.x, window.input.y) = point();
                window.input.right = true;
                self.render(id);
            }
            WM_MBUTTONDOWN => {
                (window.input.x, window.input.y) = point();
                window.input.middle_down = true;
                unsafe {
                    SetCapture(hwnd);
                }
                self.render(id);
            }
            WM_MBUTTONUP => {
                window.input.middle_down = false;
                window.input.middle = true;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.render(id);
            }
            WM_MOUSEWHEEL => {
                let mut at = POINT {
                    x: (lparam.0 & 0xffff) as u16 as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32,
                };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at);
                }
                window.input.x = at.x as f32 / scale;
                window.input.y = at.y as f32 / scale;
                window.input.wheel += ((wparam.0 >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                modifiers(&mut window.input);
                self.render(id);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam.0 as u32;
                modifiers(&mut window.input);
                let typing = window.state.focus.is_some();
                let mut consumed = false;
                if !typing {
                    if let Some(mut view) = window.view.take() {
                        self.cx.window = id;
                        consumed = view.key(vk, &window.input, &mut self.cx);
                        window.view = Some(view);
                    }
                }
                if !consumed {
                    if msg == WM_SYSKEYDOWN {
                        return None;
                    }
                    window.input.keys.push(vk);
                }
                self.render(id);
            }
            WM_KEYUP => {
                modifiers(&mut window.input);
                window.dirty = true;
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wparam.0 as u32).filter(|c| !c.is_control()) {
                    if window.state.focus.is_some() {
                        window.input.text.push(ch);
                        self.render(id);
                    }
                }
            }
            WM_TIMER => {
                let waiting = window.state.tooltip_waiting;
                if let Some(mut view) = window.view.take() {
                    self.cx.window = id;
                    let repaint = view.tick(&mut self.cx);
                    window.view = Some(view);
                    if repaint || waiting {
                        window.dirty = true;
                    }
                }
            }
            WM_ACTIVATE => {
                if wparam.0 & 0xffff == 0 {
                    if let Some(mut view) = window.view.take() {
                        self.cx.window = id;
                        view.deactivated(&mut self.cx);
                        window.view = Some(view);
                    }
                }
                return None;
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xffff) as u32 != HTCLIENT {
                    return None;
                }
                let wanted = window.view.as_ref().and_then(|v| v.cursor(&window.input));
                let shape = match wanted {
                    Some(Cursor::Cross) => IDC_CROSS,
                    Some(Cursor::Hand) => IDC_HAND,
                    Some(Cursor::Text) => IDC_IBEAM,
                    Some(Cursor::Move) => IDC_SIZEALL,
                    Some(Cursor::Arrow) => IDC_ARROW,
                    None if window.hand => IDC_HAND,
                    None => IDC_ARROW,
                };
                unsafe {
                    SetCursor(LoadCursorW(None, shape).ok());
                }
                return Some(LRESULT(1));
            }
            WM_CLOSE => self.cx.cmds.push_back(Cmd::Close(id)),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn root_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_WAKE => {
                let work: Vec<_> = POSTED.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default();
                for item in work {
                    item(self);
                }
            }
            WM_HOTKEY => self.on_hotkey(wparam.0 as i32),
            WM_TRAY => {
                let mouse = lparam.0 as u32 & 0xffff;
                if mouse == WM_LBUTTONUP || mouse == WM_RBUTTONUP {
                    self.show_tray_menu();
                }
            }
            WM_SHOW_APP => self.open_settings(),
            WM_SETTINGCHANGE => {
                self.refresh_theme();
                return None;
            }
            WM_ENDSESSION => self.quit = true,
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn dib_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn copy_bgra(source: &[u8], target: &mut [u8]) {
    for (d, s) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
    }
}

/// Runs `draw` with a DC holding the pixmap as a premultiplied BGRA bitmap.
fn with_dib(pixmap: &Pixmap, draw: impl FnOnce(HDC, *const core::ffi::c_void, &BITMAPINFO)) {
    let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = dib_info(width, height);
        let mut bits = std::ptr::null_mut();
        if let Ok(dib) = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            if !bits.is_null() {
                let target = std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixmap.data().len());
                copy_bgra(pixmap.data(), target);
                let previous = SelectObject(memory, dib.into());
                draw(memory, bits, &info);
                SelectObject(memory, previous);
            }
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
    }
}

fn blit(target: HDC, pixmap: &Pixmap) {
    let (width, height) = (pixmap.width(), pixmap.height());
    with_dib(pixmap, |_, bits, info| unsafe {
        SetDIBitsToDevice(target, 0, 0, width, height, 0, 0, 0, height, bits, info, DIB_RGB_COLORS);
    });
}

fn present_layered(hwnd: HWND, pixmap: &Pixmap, opacity: u8) {
    let size = SIZE { cx: pixmap.width() as i32, cy: pixmap.height() as i32 };
    with_dib(pixmap, |memory, _, _| unsafe {
        let source = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(hwnd, None, None, Some(&size), Some(memory), Some(&source), COLORREF(0), Some(&blend), ULW_ALPHA);
    });
}
