//! Settings: sidebar plus grouped cards, applied as soon as they change.

use std::any::Any;

use screenstop_core::{
    app_dir, AppearanceMode, CardAction, CardLayout, ExportFormat, Hotkey, PreviewPosition, Settings,
};
use screenstop_render::Face;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LWIN, VK_RWIN};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{decode_bytes, resize, to_pixmap};

use crate::shell;
use crate::ui::{self, Input, Rect, Style, Ui, WHITE};
use crate::win::{Cx, Kind, Shape, Spec, View};

const SIDEBAR: f32 = 196.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pane {
    General,
    Capture,
    Card,
    About,
}

const PANES: [(Pane, char, [u8; 4], &str); 4] = [
    (Pane::General, '\u{E713}', [0x8E, 0x8E, 0x93, 255], "General"),
    (Pane::Capture, '\u{E722}', [0x00, 0x7A, 0xFF, 255], "Capture"),
    (Pane::Card, '\u{E737}', [0xAF, 0x52, 0xDE, 255], "Preview Card"),
    (Pane::About, '\u{E946}', [0x34, 0xC7, 0x59, 255], "About"),
];

pub struct SettingsView {
    pane: Pane,
    recording: Option<usize>,
    pattern: String,
    pending: bool,
    content_height: f32,
    /// The app icon, resized for the About page when it is first shown.
    logo: Option<Pixmap>,
}

impl SettingsView {
    pub fn new(pane: Pane, settings: &Settings) -> Self {
        Self { pane, recording: None, pattern: settings.file_name_pattern.clone(), pending: false, content_height: 0.0, logo: None }
    }
}

pub fn open(cx: &mut Cx) {
    let view = SettingsView::new(Pane::General, &cx.settings);
    cx.open(
        Spec {
            kind: Kind::Settings,
            title: "Screenstop Settings".into(),
            shape: Shape::Framed { w: 764.0, h: 561.0, min_w: 664.0, min_h: 441.0 },
        },
        view,
    );
}

fn wrap(ui: &Ui, text: &str, width: f32, size: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let candidate = match lines.last() {
            Some(line) => format!("{line} {word}"),
            None => word.to_string(),
        };
        match lines.last_mut() {
            Some(line) if ui.width(&candidate, size, Face::Regular) <= width => *line = candidate,
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

struct Row<'a> {
    title: &'a str,
    subtitle: &'a str,
    /// Width reserved for the control on the right.
    control: f32,
}

fn row<'a>(title: &'a str, subtitle: &'a str, control: f32) -> Row<'a> {
    Row { title, subtitle, control }
}

/// Lays out one inset card and returns each row's rectangle.
fn group(ui: &mut Ui, x: f32, y: &mut f32, w: f32, header: &str, footnote: &str, rows: &[Row]) -> Vec<Rect> {
    let t = ui.theme;
    if !header.is_empty() {
        ui.text(header, x + 14.0, *y + 8.0, 12.0, t.section, Face::Semibold);
        *y += 22.0;
    }
    let measured: Vec<(f32, Vec<String>)> = rows
        .iter()
        .map(|r| {
            if r.subtitle.is_empty() {
                (44.0, Vec::new())
            } else {
                let lines = wrap(ui, r.subtitle, (w - 28.0 - r.control - 14.0).max(120.0), 12.0);
                ((16.0 + 18.0 + lines.len() as f32 * 16.0).max(44.0), lines)
            }
        })
        .collect();
    let height: f32 = measured.iter().map(|m| m.0).sum::<f32>() + rows.len().saturating_sub(1) as f32;
    ui.fill(Rect::new(x, *y, w, height), 12.0, t.raised);
    let mut rects = Vec::new();
    for (index, (r, (h, lines))) in rows.iter().zip(measured).enumerate() {
        if index > 0 {
            ui.hline(x + 14.0, *y, w - 28.0);
            *y += 1.0;
        }
        let rect = Rect::new(x + 14.0, *y, w - 28.0, h);
        if lines.is_empty() {
            ui.label(r.title, rect.x, rect.cy(), 13.0, t.text);
        } else {
            let top = rect.cy() - (18.0 + lines.len() as f32 * 16.0) / 2.0;
            ui.label(r.title, rect.x, top + 9.0, 13.0, t.text);
            for (i, line) in lines.iter().enumerate() {
                ui.label(line, rect.x, top + 26.0 + i as f32 * 16.0, 12.0, t.muted);
            }
        }
        rects.push(rect);
        *y += h;
    }
    if !footnote.is_empty() {
        *y += 6.0;
        for line in wrap(ui, footnote, w - 28.0, 12.0) {
            ui.label(&line, x + 14.0, *y + 8.0, 12.0, t.muted);
            *y += 16.0;
        }
    }
    *y += 18.0;
    rects
}

fn toggle(ui: &mut Ui, r: Rect, key: &str, value: &mut bool) -> bool {
    match ui.switch(r.right() - 44.0, r.cy(), *value, ui::id(("toggle", key))) {
        Some(next) => {
            *value = next;
            true
        }
        None => false,
    }
}

fn picker(ui: &mut Ui, r: Rect, key: impl std::hash::Hash, items: &[&str], selected: usize) -> Option<usize> {
    ui.combo(Rect::new(r.right() - 170.0, r.cy() - 14.0, 170.0, 28.0), items, selected, ui::id(("pick", key)))
}

/// Right-aligned link button; returns its clicked state and left edge.
fn link(ui: &mut Ui, right: f32, cy: f32, text: &str) -> (bool, f32) {
    let w = ui.width(text, 12.5, Face::Regular) + 16.0;
    (ui.button(Rect::new(right - w, cy - 13.0, w, 26.0), text, Style::Link), right - w)
}

fn abbreviated(path: &str) -> String {
    match std::env::var("USERPROFILE") {
        Ok(home) if path.to_lowercase().starts_with(&home.to_lowercase()) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

impl SettingsView {
    fn general(&mut self, ui: &mut Ui, cx: &mut Cx, x: f32, y: &mut f32, w: f32) {
        let s = &mut cx.settings;
        let mut changed = false;
        let r = group(ui, x, y, w, "", "", &[row("Appearance", "", 210.0)]);
        let modes = [AppearanceMode::System, AppearanceMode::Light, AppearanceMode::Dark];
        let selected = modes.iter().position(|&m| m == s.appearance);
        let seg = Rect::new(r[0].right() - 210.0, r[0].cy() - 14.0, 210.0, 28.0);
        if let Some(i) = ui.segmented(seg, &["System", "Light", "Dark"], selected, ui::id("appearance")) {
            s.appearance = modes[i];
            changed = true;
        }

        let r = group(ui, x, y, w, "Save Location", "", &[
            row("Folder", "", 300.0),
            row("Save without asking", "Save writes straight to this folder instead of asking where to put the file.", 44.0),
        ]);
        let (use_default, left) = link(ui, r[0].right() + 8.0, r[0].cy(), "Use Default");
        let (choose, left) = link(ui, left, r[0].cy(), "Choose\u{2026}");
        let folder = abbreviated(&shell::export_dir(s).to_string_lossy());
        let shown = ui.elide_front(&folder, (left - r[0].x - 70.0).min(250.0), 12.5);
        let muted = ui.theme.muted;
        ui.text_right(&shown, left - 6.0, r[0].cy(), 12.5, muted, Face::Regular);
        if use_default {
            s.export_directory_path.clear();
            changed = true;
        }
        if choose {
            let owner = cx.window;
            cx.cmds.push_back(crate::win::Cmd::Later(Box::new(move || {
                if let Some(path) = shell::pick_folder(Some(crate::win::to_hwnd(owner))) {
                    crate::win::with(|app| {
                        app.cx.settings.export_directory_path = path.to_string_lossy().into_owned();
                        app.store_settings();
                    });
                }
            })));
        }
        let mut straight = s.save_uses_folder();
        if toggle(ui, r[1], "save-straight", &mut straight) {
            s.save_button_uses_folder = Some(straight);
            changed = true;
        }

        let r = group(ui, x, y, w, "System", "", &[
            row("Launch at login", "", 44.0),
            row("Play sounds", "Shutter sound when a screenshot is taken.", 44.0),
            row("Show tray icon", "When hidden, open Screenstop again to get back here.", 44.0),
        ]);
        changed |= toggle(ui, r[0], "login", &mut s.launch_at_login);
        changed |= toggle(ui, r[1], "sounds", &mut s.play_sounds);
        changed |= toggle(ui, r[2], "tray", &mut s.show_tray_icon);

        let r = group(ui, x, y, w, "Privacy", "Keeps preview cards and pinned images out of your screenshots when off.", &[
            row("Include Screenstop in captures", "", 44.0),
        ]);
        changed |= toggle(ui, r[0], "include", &mut s.include_app_windows_in_captures);
        self.pending |= changed;
    }

    fn capture(&mut self, ui: &mut Ui, cx: &mut Cx, x: f32, y: &mut f32, w: f32) {
        let mut changed = false;
        let rows = [row("Fullscreen", "", 170.0), row("Window", "", 170.0), row("Area", "", 170.0), row("Copy text from screen", "", 170.0)];
        let r = group(ui, x, y, w, "Keyboard Shortcuts", "Click a shortcut, then press the new keys. Backspace restores the default.", &rows);
        let t = ui.theme;
        for (index, rect) in r.iter().enumerate() {
            let field = Rect::new(rect.right() - 166.0, rect.cy() - 15.0, 166.0, 30.0);
            if ui.click(ui::id(("recorder", index)), field) {
                self.recording = Some(index);
                cx.with(|app| app.bind_hotkeys(false));
            }
            let active = self.recording == Some(index);
            ui.fill(field, 8.0, if ui.hovering(field) || active { t.field_hover } else { t.field });
            if active {
                ui.stroke(field, 8.0, 1.5, t.accent);
            }
            let text = if active { "Type shortcut\u{2026}" } else { hotkey_of(&cx.settings, index) };
            let ink = if active { t.muted } else { t.text };
            ui.text_center(text, field, 12.5, ink, if active { Face::Regular } else { Face::Mono });
        }
        if self.recording.is_some() && ui.input.pressed && !r.iter().any(|r| r.contains(ui.input.x, ui.input.y)) {
            self.stop_recording(cx);
        }

        let s = &mut cx.settings;
        let r = group(ui, x, y, w, "", "", &[row("Self-timer", "Count down before the capture is taken.", 170.0)]);
        let current = Settings::DELAYS.iter().position(|&d| d == s.capture_delay_seconds).unwrap_or(0);
        if let Some(i) = picker(ui, r[0], "delay", &["Off", "3 seconds", "5 seconds", "10 seconds"], current) {
            s.capture_delay_seconds = Settings::DELAYS[i];
            changed = true;
        }

        let r = group(ui, x, y, w, "After Capture", "", &[
            row("Show preview card", "", 44.0),
            row("Copy to clipboard", "", 44.0),
            row("Save to folder", "", 44.0),
            row("Open in Markup", "Jump straight into the annotation editor.", 44.0),
        ]);
        changed |= toggle(ui, r[0], "overlay", &mut s.after_capture_show_overlay);
        changed |= toggle(ui, r[1], "copy", &mut s.auto_copy);
        changed |= toggle(ui, r[2], "save", &mut s.auto_save);
        changed |= toggle(ui, r[3], "annotate", &mut s.after_capture_annotate);

        let jpeg = s.export_format == ExportFormat::Jpeg;
        let mut rows = vec![row("Format", "", 140.0)];
        if jpeg {
            rows.push(row("JPEG quality", "Lower values make smaller files.", 220.0));
        }
        rows.push(row("File name", "", 220.0));
        let r = group(ui, x, y, w, "File Format", "Name tokens: {timestamp}  {date}  {time}  {type}", &rows);
        let seg = Rect::new(r[0].right() - 140.0, r[0].cy() - 14.0, 140.0, 28.0);
        if let Some(i) = ui.segmented(seg, &["PNG", "JPEG"], Some(jpeg as usize), ui::id("format")) {
            s.export_format = if i == 1 { ExportFormat::Jpeg } else { ExportFormat::Png };
            s.auto_compress = i == 1;
            changed = true;
        }
        if jpeg {
            let value = format!("{}%", (s.compression_quality * 100.0).round());
            ui.text_right(&value, r[1].right(), r[1].cy(), 12.5, t.muted, Face::Regular);
            let bar = Rect::new(r[1].right() - 214.0, r[1].cy() - 12.0, 170.0, 24.0);
            if let Some(next) = ui.slider(bar, s.compression_quality, 0.1, 1.0, ui::id("quality")) {
                s.compression_quality = (next * 20.0).round() / 20.0;
                changed = true;
            }
        }
        let last = r[r.len() - 1];
        let field = Rect::new(last.right() - 220.0, last.cy() - 14.0, 220.0, 28.0);
        if ui.text_field(field, &mut self.pattern, Settings::DEFAULT_PATTERN, ui::id("pattern")) {
            s.file_name_pattern = self.pattern.trim().to_string();
            changed = true;
        }
        self.pending |= changed;
    }

    fn card(&mut self, ui: &mut Ui, cx: &mut Cx, x: f32, y: &mut f32, w: f32) {
        let s = &mut cx.settings;
        let mut changed = false;
        let r = group(ui, x, y, w, "", "", &[
            row("Screen corner", "Where the card appears after a capture.", 170.0),
            row("Dismiss automatically", "Waits while the pointer is over the card.", 170.0),
            row("Close after dragging", "Dismiss the card once you drag it into another app.", 44.0),
        ]);
        let corner = (s.preview_position == PreviewPosition::Right) as usize;
        if let Some(i) = picker(ui, r[0], "corner", &["Top left", "Top right"], corner) {
            s.preview_position = if i == 0 { PreviewPosition::Left } else { PreviewPosition::Right };
            changed = true;
        }
        let close = Settings::AUTO_CLOSE.iter().position(|&d| d == s.preview_auto_close_seconds).unwrap_or(0);
        let options = ["Never", "After 5 seconds", "After 10 seconds", "After 30 seconds", "After 1 minute"];
        if let Some(i) = picker(ui, r[1], "autoclose", &options, close) {
            s.preview_auto_close_seconds = Settings::AUTO_CLOSE[i];
            changed = true;
        }
        changed |= toggle(ui, r[2], "dragclose", &mut s.preview_close_after_dragging);
        self.pending |= changed;

        let titles = ["Top left", "Top right", "Bottom left", "Bottom right", "Center button 1", "Center button 2", "Center button 3"];
        let mut rows: Vec<Row> = titles.iter().map(|t| row(t, "", 170.0)).collect();
        rows.push(row("", "", 120.0));
        let r = group(ui, x, y, w, "Card Buttons", "Each action can appear once. Actions left out are hidden.", &rows);
        let options: Vec<&str> = std::iter::once("None").chain(CardAction::ALL.iter().map(|a| a.title())).collect();
        for (slot, rect) in r.iter().take(7).enumerate() {
            let current = cx.cards.slot(slot).map_or(0, |a| a as usize + 1);
            if let Some(i) = picker(ui, *rect, ("slot", slot), &options, current) {
                cx.cards.assign(slot, i.checked_sub(1).map(|i| CardAction::ALL[i]));
                cx.cards.store();
            }
        }
        let width = ui.width("Reset to Default", 12.5, Face::Regular) + 16.0;
        if ui.button(Rect::new(r[7].x - 8.0, r[7].cy() - 13.0, width, 26.0), "Reset to Default", Style::Link) {
            cx.cards = CardLayout::default();
            cx.cards.store();
        }
    }

    fn about(&mut self, ui: &mut Ui, x: f32, y: &mut f32, w: f32) {
        let t = ui.theme;
        let tile = Rect::new(x + w / 2.0 - 36.0, *y + 6.0, 72.0, 72.0);
        // The same picture as the app icon.
        let side = (tile.w * ui.scale).round() as u32;
        if self.logo.as_ref().is_none_or(|l| l.width() != side) {
            let source = decode_bytes(include_bytes!("../../assets/logo.png"));
            self.logo = source.ok().map(|image| to_pixmap(&resize(&image, side, side)));
        }
        if let Some(logo) = &self.logo {
            ui.image_cover(logo, tile, 0.0);
        }
        ui.text_center("Screenstop", Rect::new(x, *y + 88.0, w, 30.0), 22.0, t.text, Face::Bold);
        let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
        ui.text_center(&version, Rect::new(x, *y + 118.0, w, 18.0), 12.5, t.muted, Face::Regular);
        *y += 158.0;
        let r = group(ui, x, y, w, "Support", "Screenshots stay on this PC. Screenstop has no upload or account.", &[
            row("Trace log", "", 60.0),
            row("Crash reports", "", 60.0),
        ]);
        for (index, rect) in r.iter().enumerate() {
            let width = ui.width("Show", 12.5, Face::Regular) + 16.0;
            if ui.button(Rect::new(rect.right() - width + 8.0, rect.cy() - 13.0, width, 26.0), if index == 0 { "Show" } else { "Show " }, Style::Link) {
                let file = app_dir().join(if index == 0 { "screenstop.log" } else { "panic.txt" });
                if file.is_file() {
                    shell::reveal(&file);
                } else {
                    shell::open_folder(&app_dir());
                }
            }
        }
    }

    fn stop_recording(&mut self, cx: &mut Cx) {
        if self.recording.take().is_some() {
            cx.with(|app| app.bind_hotkeys(true));
        }
    }
}

fn hotkey_of(settings: &Settings, index: usize) -> &str {
    [&settings.fullscreen_hotkey, &settings.window_hotkey, &settings.area_hotkey, &settings.text_hotkey][index]
}

impl View for SettingsView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = ui.theme;
        ui.clear(t.bg);
        let (width, height) = (ui.w, ui.h);
        ui.fill(Rect::new(0.0, 0.0, SIDEBAR, height), 0.0, t.sidebar);
        for (i, (pane, glyph, tint, title)) in PANES.iter().enumerate() {
            let item = Rect::new(10.0, 14.0 + i as f32 * 38.0, SIDEBAR - 20.0, 36.0);
            if ui.click(ui::id(("pane", i)), item) && self.pane != *pane {
                self.pane = *pane;
                self.stop_recording(cx);
                ui.state.scroll.clear();
                ui.state.focus = None;
            }
            if self.pane == *pane {
                ui.fill(item, 8.0, t.panel_pressed);
            } else if ui.hovering(item) {
                ui.fill(item, 8.0, t.panel);
            }
            let tile = Rect::new(item.x + 8.0, item.cy() - 12.0, 24.0, 24.0);
            ui.fill(tile, 6.0, *tint);
            ui.icon(*glyph, tile.cx(), tile.cy(), 13.0, WHITE);
            ui.label(title, tile.right() + 10.0, item.cy(), 13.0, t.text);
        }

        let key = ui::id("settings-scroll");
        let overflow = (self.content_height - height).max(0.0);
        let mut scroll = ui.state.scroll.get(&key).copied().unwrap_or(0.0);
        if ui.input.x >= SIDEBAR {
            scroll -= ui.input.wheel * 48.0;
        }
        scroll = scroll.clamp(0.0, overflow);
        ui.state.scroll.insert(key, scroll);

        ui.clip(Rect::new(SIDEBAR, 0.0, width - SIDEBAR, height));
        // A scrolling page leaves room for its bar.
        let (x, w) = (SIDEBAR + 24.0, width - SIDEBAR - if overflow > 0.0 { 56.0 } else { 46.0 });
        let mut y = 20.0 - scroll;
        let title = PANES.iter().find(|p| p.0 == self.pane).map_or("", |p| p.3);
        ui.text(title, x + 2.0, y + 14.0, 22.0, t.text, Face::Bold);
        y += 42.0;
        match self.pane {
            Pane::General => self.general(ui, cx, x, &mut y, w),
            Pane::Capture => self.capture(ui, cx, x, &mut y, w),
            Pane::Card => self.card(ui, cx, x, &mut y, w),
            Pane::About => self.about(ui, x, &mut y, w),
        }
        let measured = y + scroll - 8.0;
        if (measured - self.content_height).abs() > 0.5 {
            self.content_height = measured;
            ui.changed = true;
        }
        if overflow > 0.0 {
            let thumb = (height * height / self.content_height).max(30.0);
            let top = (height - thumb - 8.0) * scroll / overflow + 4.0;
            ui.fill(Rect::new(width - 9.0, top, 5.0, thumb), 2.5, t.groove);
        }
        ui.unclip();

        // Save once a drag is over.
        if self.pending && !ui.input.down {
            self.pending = false;
            cx.with(|app| app.store_settings());
        }
    }

    fn key(&mut self, vk: u32, input: &Input, cx: &mut Cx) -> bool {
        let Some(index) = self.recording else {
            if vk == 0x1B {
                cx.close();
                return true;
            }
            return false;
        };
        // Modifiers on their own keep listening.
        if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
            return true;
        }
        let defaults = [Hotkey::FULLSCREEN, Hotkey::WINDOW, Hotkey::AREA, Hotkey::TEXT];
        let windows = unsafe { GetKeyState(VK_LWIN.0 as i32) < 0 || GetKeyState(VK_RWIN.0 as i32) < 0 };
        let chosen = match vk {
            0x1B => None,
            0x08 => Some(defaults[index].to_string()),
            _ => {
                let combo = Hotkey { control: input.ctrl, alt: input.alt, shift: input.shift, windows, virtual_key: vk };
                if !combo.has_modifier() {
                    return true;
                }
                Some(combo.format())
            }
        };
        if let Some(text) = chosen {
            let s = &mut cx.settings;
            let slot = [&mut s.fullscreen_hotkey, &mut s.window_hotkey, &mut s.area_hotkey, &mut s.text_hotkey];
            if let Some(slot) = slot.into_iter().nth(index) {
                *slot = text;
            }
            cx.with(|app| app.store_settings());
        }
        self.stop_recording(cx);
        true
    }

    fn deactivated(&mut self, cx: &mut Cx) {
        self.stop_recording(cx);
    }

    fn settings_changed(&mut self, cx: &mut Cx) {
        if self.pattern.trim() != cx.settings.file_name_pattern && !self.pattern.trim().is_empty() {
            self.pattern = cx.settings.file_name_pattern.clone();
        }
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
