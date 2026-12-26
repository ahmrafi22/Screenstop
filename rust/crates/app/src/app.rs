//! Application flows: tray, hotkeys, capture, and what happens afterwards.

use std::path::{Path, PathBuf};

use screenstop_capture::{capture_rect, capture_window, copy_image, has_image, paste_image_file, RgbaImage};
use screenstop_core::{
    build_file_name, local_stamp, resolve_unique, ExportFormat, Hotkey, PixelRect, Settings,
};
use screenstop_render::{encode, encode_png};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE};

use crate::shell::{self, log};
use crate::theme::Theme;
use crate::views::{self, menu};
use crate::win::{self, app_icon, monitor_at_cursor, to_hwnd, App, Cmd, Cx, Kind, WM_TRAY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fullscreen = 1,
    Window = 2,
    Area = 3,
    Text = 4,
}

#[derive(Clone, Debug)]
pub struct Captured {
    pub staging: PathBuf,
    pub saved: Option<PathBuf>,
}

impl Captured {
    pub fn path(&self) -> &Path {
        self.saved.as_deref().unwrap_or(&self.staging)
    }
}

fn tray_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: app_icon(),
        ..Default::default()
    };
    for (slot, unit) in data.szTip.iter_mut().zip("Screenstop".encode_utf16()) {
        *slot = unit;
    }
    data
}

impl App {
    pub fn new(cx: Cx, root: HWND) -> Self {
        Self {
            windows: Default::default(),
            cx,
            root,
            quit: false,
            tray_added: false,
            hotkeys_on: false,
            login: None,
            last_hotkey: std::time::Instant::now(),
        }
    }

    pub fn startup(&mut self) {
        let _ = std::fs::create_dir_all(shell::staging_dir());
        self.apply_settings();
        if !self.cx.settings.welcomed {
            self.cx.settings.welcomed = true;
            let _ = self.cx.settings.store();
            self.open_settings();
        }
        log("started");
    }

    pub fn shutdown(&mut self) {
        self.set_tray(false);
        self.bind_hotkeys(false);
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            self.close(id);
        }
        let _ = std::fs::remove_dir_all(shell::staging_dir());
        log("stopped");
    }

    /// Saves the settings and brings the running app in line with them.
    pub fn store_settings(&mut self) {
        if let Err(err) = self.cx.settings.store() {
            log(&format!("settings save failed: {err}"));
        }
        self.apply_settings();
    }

    fn apply_settings(&mut self) {
        let settings = self.cx.settings.clone();
        self.set_tray(settings.show_tray_icon);
        self.bind_hotkeys(true);
        if self.login != Some(settings.launch_at_login) {
            // Only touch the registry when the user has turned it on or changed it.
            if self.login.is_some() || settings.launch_at_login {
                if let Err(err) = shell::set_launch_at_login(settings.launch_at_login) {
                    log(&format!("launch at login failed: {err}"));
                }
            }
            self.login = Some(settings.launch_at_login);
        }
        self.refresh_theme();
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            if let Some(window) = self.windows.get_mut(&id) {
                window.dirty = true;
                if let Some(mut view) = window.view.take() {
                    self.cx.window = id;
                    view.settings_changed(&mut self.cx);
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.view = Some(view);
                    }
                }
            }
            self.apply_affinity(id);
        }
    }

    pub fn refresh_theme(&mut self) {
        let theme = Theme::resolve(self.cx.settings.appearance);
        if theme.dark == self.cx.theme.dark {
            return;
        }
        self.cx.theme = theme;
        for window in self.windows.values_mut() {
            window.dirty = true;
        }
        let framed: Vec<_> = self.windows.values().filter(|w| !w.layered).map(|w| w.id).collect();
        for id in framed {
            self.tint(to_hwnd(id));
        }
    }

    fn set_tray(&mut self, visible: bool) {
        if visible == self.tray_added {
            return;
        }
        let data = tray_data(self.root);
        unsafe {
            let ok = Shell_NotifyIconW(if visible { NIM_ADD } else { NIM_DELETE }, &data).as_bool();
            self.tray_added = visible && ok;
        }
    }

    pub fn bind_hotkeys(&mut self, on: bool) {
        for id in 1..=4 {
            unsafe {
                let _ = UnregisterHotKey(Some(self.root), id);
            }
        }
        self.hotkeys_on = on;
        if !on {
            return;
        }
        let settings = &self.cx.settings;
        for (mode, text) in [
            (Mode::Fullscreen, &settings.fullscreen_hotkey),
            (Mode::Window, &settings.window_hotkey),
            (Mode::Area, &settings.area_hotkey),
            (Mode::Text, &settings.text_hotkey),
        ] {
            let Some(hotkey) = Hotkey::parse(text) else { continue };
            let mut modifiers = MOD_NOREPEAT;
            if hotkey.alt {
                modifiers |= MOD_ALT;
            }
            if hotkey.shift {
                modifiers |= MOD_SHIFT;
            }
            if hotkey.control {
                modifiers |= MOD_CONTROL;
            }
            if hotkey.windows {
                modifiers |= MOD_WIN;
            }
            if let Err(err) = unsafe { RegisterHotKey(Some(self.root), mode as i32, modifiers, hotkey.virtual_key) } {
                log(&format!("shortcut {text} is unavailable: {err}"));
            }
        }
    }

    pub fn on_hotkey(&mut self, id: i32) {
        let mode = [Mode::Fullscreen, Mode::Window, Mode::Area, Mode::Text].into_iter().find(|&m| m as i32 == id);
        if let Some(mode) = mode {
            if self.last_hotkey.elapsed().as_millis() > 250 {
                self.last_hotkey = std::time::Instant::now();
                self.capture(mode);
            }
        }
    }

    pub fn show_tray_menu(&mut self) {
        let s = self.cx.settings.clone();
        let clip = has_image();
        let item = |label: &str, icon: char, shortcut: &str| menu::Item {
            label: label.into(),
            icon: Some(icon),
            shortcut: shortcut.into(),
            ..Default::default()
        };
        let disabled = |mut i: menu::Item| {
            i.disabled = !clip;
            i
        };
        let items = vec![
            item("Capture Fullscreen", '\u{E7F4}', &s.fullscreen_hotkey),
            item("Capture Window", '\u{E737}', &s.window_hotkey),
            item("Capture Area", '\u{E7A8}', &s.area_hotkey),
            item("Capture Text", '\u{E8D2}', &s.text_hotkey),
            menu::Item::separator(),
            item("Screenshots", '\u{E91B}', ""),
            item("Open Image in Markup\u{2026}", '\u{E8E5}', ""),
            disabled(item("Mark Up Clipboard", '\u{E70F}', "")),
            disabled(item("Pin Clipboard", '\u{E718}', "")),
            menu::Item::separator(),
            item("Open Screenshots Folder", '\u{E8B7}', ""),
            item("Settings\u{2026}", '\u{E713}', ""),
            menu::Item::separator(),
            item("Quit Screenstop", '\u{E7E8}', ""),
        ];
        let at = screenstop_capture::cursor_pos();
        unsafe {
            let _ = SetForegroundWindow(self.root);
        }
        menu::open(&mut self.cx, items, at, |index| {
            win::with(|app| match index {
                0 => app.capture(Mode::Fullscreen),
                1 => app.capture(Mode::Window),
                2 => app.capture(Mode::Area),
                3 => app.capture(Mode::Text),
                5 => app.open_library(),
                6 => app.open_image_dialog(),
                7 => app.edit_clipboard(),
                8 => app.pin_clipboard(),
                10 => shell::open_folder(&shell::export_dir(&app.cx.settings)),
                11 => app.open_settings(),
                13 => app.quit = true,
                _ => {}
            });
        });
    }

    fn focus_existing(&mut self, kind: &Kind) -> bool {
        let Some(id) = self.find(kind) else { return false };
        unsafe {
            let _ = ShowWindow(to_hwnd(id), SW_RESTORE);
            let _ = SetForegroundWindow(to_hwnd(id));
        }
        true
    }

    pub fn open_settings(&mut self) {
        if !self.focus_existing(&Kind::Settings) {
            views::settings::open(&mut self.cx);
        }
    }

    pub fn open_library(&mut self) {
        if !self.focus_existing(&Kind::Library) {
            views::library::open(&mut self.cx);
        }
    }

    pub fn open_editor(&mut self, path: PathBuf) {
        if !self.focus_existing(&Kind::Editor(path.clone())) {
            views::editor::open(&mut self.cx, path);
        }
    }

    pub fn open_image_dialog(&mut self) {
        self.cx.cmds.push_back(Cmd::Later(Box::new(|| {
            if let Some(path) = shell::pick_image(None) {
                win::with(|app| app.open_editor(path));
            }
        })));
    }

    /// Writes the clipboard picture to a staging file.
    fn clipboard_file(&mut self) -> Option<PathBuf> {
        let result = paste_image_file().ok_or_else(|| "No image on the clipboard.".to_string()).and_then(|bytes| {
            let extension = if bytes.starts_with(b"BM") { "bmp" } else { "png" };
            let name = build_file_name("Clipboard_{timestamp}", &local_stamp(), "clipboard", extension);
            let _ = std::fs::create_dir_all(shell::staging_dir());
            let path = resolve_unique(&shell::staging_dir(), &name);
            std::fs::write(&path, bytes).map_err(|err| err.to_string())?;
            Ok(path)
        });
        match result {
            Ok(path) => Some(path),
            Err(err) => {
                views::hud::show(&mut self.cx, "Clipboard Unavailable", &err);
                None
            }
        }
    }

    pub fn edit_clipboard(&mut self) {
        if let Some(path) = self.clipboard_file() {
            self.open_editor(path);
        }
    }

    pub fn pin_clipboard(&mut self) {
        if let Some(path) = self.clipboard_file() {
            match screenstop_render::decode(&path) {
                Ok(image) => views::pin::open(&mut self.cx, image, None),
                Err(err) => views::hud::show(&mut self.cx, "Clipboard Unavailable", &err),
            }
        }
    }

    pub fn capture(&mut self, mode: Mode) {
        if self.find(&Kind::Overlay).is_some() {
            log("capture ignored: busy");
            return;
        }
        if let Some(menu) = self.find(&Kind::Menu) {
            self.close(menu);
        }
        let monitor = monitor_at_cursor();
        match self.cx.settings.capture_delay_seconds {
            0 => self.capture_now(mode),
            delay => views::overlay::countdown(&mut self.cx, monitor, delay, mode),
        }
    }

    pub fn capture_now(&mut self, mode: Mode) {
        let monitor = monitor_at_cursor();
        match mode {
            Mode::Fullscreen => match capture_rect(monitor.x, monitor.y, monitor.width, monitor.height) {
                Ok(image) => self.after_capture(image, "fullscreen"),
                Err(err) => self.capture_failed(&err),
            },
            Mode::Window => views::overlay::pick_window(&mut self.cx),
            Mode::Area | Mode::Text => match capture_rect(monitor.x, monitor.y, monitor.width, monitor.height) {
                Ok(image) => views::overlay::select_area(&mut self.cx, monitor, image, mode == Mode::Text),
                Err(err) => self.capture_failed(&err),
            },
        }
    }

    pub fn capture_failed(&mut self, error: &str) {
        log(&format!("capture failed: {error}"));
        views::hud::show(&mut self.cx, "Capture Failed", error);
    }

    pub fn finish_window(&mut self, shot: screenstop_capture::WindowShot) {
        match capture_window(&shot) {
            Ok(image) => self.after_capture(image, "window"),
            Err(err) => self.capture_failed(&err),
        }
    }

    pub fn finish_area(&mut self, frozen: &RgbaImage, region: PixelRect, text: bool) {
        let crop = match frozen.crop(region.x as u32, region.y as u32, region.width as u32, region.height as u32) {
            Ok(crop) => crop,
            Err(err) => return self.capture_failed(&err),
        };
        if !text {
            return self.after_capture(crop, "area");
        }
        self.recognize_text(crop);
    }

    /// OCR in the background, then put the result on the clipboard.
    pub fn recognize_text(&mut self, image: RgbaImage) {
        std::thread::spawn(move || {
            let result = crate::ocr::recognize(&image);
            win::post(move |app| match result {
                Ok(text) if text.trim().is_empty() => {
                    views::hud::show(&mut app.cx, "No Text Found", "Try a larger or sharper area.");
                }
                Ok(text) => {
                    let _ = screenstop_capture::copy_text(&text);
                    let first = text.lines().next().unwrap_or_default().to_string();
                    views::hud::show(&mut app.cx, "Text Copied", &first);
                }
                Err(err) => views::hud::show(&mut app.cx, "Copy Text Failed", &err),
            });
        });
    }

    /// Sound, staging file, auto save and copy off the UI thread, then the card.
    pub fn after_capture(&mut self, image: RgbaImage, kind: &'static str) {
        let settings = self.cx.settings.clone();
        if settings.play_sounds {
            shell::play_shutter();
        }
        std::thread::spawn(move || {
            let result = store_capture(&image, kind, &settings);
            win::post(move |app| match result {
                Ok(captured) => {
                    log(&format!("captured {kind}: {}", captured.path().display()));
                    if app.cx.settings.after_capture_show_overlay {
                        views::preview::push(app, captured.clone(), &image);
                    }
                    if app.cx.settings.after_capture_annotate {
                        app.open_editor(captured.path().to_path_buf());
                    }
                    if let Some(id) = app.find(&Kind::Library) {
                        app.view_of::<views::library::LibraryView, _>(id, |view, cx| view.refresh(cx));
                    }
                }
                Err(err) => app.capture_failed(&err),
            });
        });
    }
}

fn store_capture(image: &RgbaImage, kind: &str, settings: &Settings) -> Result<Captured, String> {
    let stamp = local_stamp();
    let png = encode_png(image)?;
    let staging_dir = shell::staging_dir();
    std::fs::create_dir_all(&staging_dir).map_err(|err| err.to_string())?;
    let staging = resolve_unique(&staging_dir, &build_file_name(Settings::DEFAULT_PATTERN, &stamp, kind, "png"));
    std::fs::write(&staging, &png).map_err(|err| err.to_string())?;

    let mut saved = None;
    if settings.auto_save {
        let folder = shell::export_dir(settings);
        std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
        let jpeg = settings.export_format == ExportFormat::Jpeg;
        let name = build_file_name(&settings.file_name_pattern, &stamp, kind, if jpeg { "jpg" } else { "png" });
        let path = resolve_unique(&folder, &name);
        let written = if jpeg {
            std::fs::write(&path, encode(image, ExportFormat::Jpeg, settings.compression_quality)?)
        } else {
            std::fs::write(&path, &png)
        };
        written.map_err(|err| err.to_string())?;
        saved = Some(path);
    }
    if settings.auto_copy {
        if let Err(err) = copy_image(image, &png) {
            log(&format!("clipboard copy failed: {err}"));
        }
    }
    Ok(Captured { staging, saved })
}
