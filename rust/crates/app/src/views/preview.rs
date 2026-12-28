//! Floating thumbnail cards shown after a capture.

use std::any::Any;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use screenstop_capture::{copy_image, RgbaImage};
use screenstop_core::{
    build_file_name, local_stamp, resolve_unique, AnnotationDocument, CardAction, ExportFormat, PixelRect, PreviewPosition,
};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{blur, decode, downscale_max, encode, encode_png, load_composited, to_pixmap, Face, Typeface};

use crate::app::Captured;
use crate::ui::{self, Input, Rect, Ui};
use crate::views::{hud, pin};
use crate::win::{self, monitor_at_cursor, scale_at, App, Cx, Kind, Shape, Spec, View};
use crate::shell;

pub const CARD_W: f32 = 212.0;
pub const CARD_H: f32 = 148.0;
const SPACING: f32 = 12.0;
const RADIUS: f32 = 14.0;
const PAD: f32 = 18.0;
const SLIDE: f32 = CARD_W + 76.0;
const STACK: usize = 6;
const MARGIN: i32 = 24;

#[derive(Clone)]
pub struct Entry {
    pub key: u64,
    pub file: Captured,
    pub kind: String,
    pub thumb: std::rc::Rc<Pixmap>,
    pub frosted: std::rc::Rc<Pixmap>,
}

impl Entry {
    pub fn new(file: Captured, kind: &str, image: &RgbaImage) -> Self {
        let small = downscale_max(image, 480);
        let mut frosted = to_pixmap(&downscale_max(&small, 160));
        let (w, h) = (frosted.width() as usize, frosted.height() as usize);
        blur(frosted.data_mut(), w, h, 4, 7.0);
        Self {
            key: ui::id(&file.staging),
            file,
            kind: kind.to_string(),
            thumb: to_pixmap(&small).into(),
            frosted: frosted.into(),
        }
    }
}

pub struct PreviewView {
    born: Instant,
    /// Key of the card under the pointer and how far its overlay has faded in.
    hover: Option<u64>,
    fade: f32,
    last_frame: Instant,
    idle_since: Instant,
    /// The card a press started on, while it may still become a drag.
    armed: Option<u64>,
}

impl Default for PreviewView {
    fn default() -> Self {
        let now = Instant::now();
        Self { born: now, hover: None, fade: 0.0, last_frame: now, idle_since: now, armed: None }
    }
}

fn window_rect(cx: &Cx) -> PixelRect {
    let monitor = monitor_at_cursor();
    let scale = scale_at(monitor.x + monitor.width / 2, monitor.y + monitor.height / 2);
    let fits = (((monitor.height - MARGIN) as f32 / scale - PAD * 2.0) / (CARD_H + SPACING)).floor().max(1.0) as usize;
    let count = cx.stack.len().min(fits).max(1);
    let w = ((CARD_W + PAD * 2.0) * scale).round() as i32;
    let h = ((count as f32 * CARD_H + (count - 1) as f32 * SPACING + PAD * 2.0) * scale).round() as i32;
    let x = if cx.settings.preview_position == PreviewPosition::Right {
        monitor.x + monitor.width - w - MARGIN
    } else {
        monitor.x + MARGIN
    };
    PixelRect::new(x, monitor.y + MARGIN, w, h)
}

fn delete_staging(entry: &Entry) {
    let _ = std::fs::remove_file(&entry.file.staging);
    let _ = std::fs::remove_file(AnnotationDocument::sidecar_path(&entry.file.staging));
}

/// Adds a capture to the top of the stack and shows the panel.
pub fn push(app: &mut App, file: Captured, image: &RgbaImage) {
    let entry = Entry::new(file, "capture", image);
    app.cx.stack.insert(0, entry);
    while app.cx.stack.len() > STACK {
        if let Some(old) = app.cx.stack.pop() {
            delete_staging(&old);
        }
    }
    if let Some(old) = app.find(&Kind::Preview) {
        app.close(old);
    }
    let rect = window_rect(&app.cx);
    app.open(
        Spec { kind: Kind::Preview, title: "ScreenstopPreview".into(), shape: Shape::Layered { rect, activate: false } },
        Box::new(PreviewView::default()),
    );
}

/// Drops one card; closes the panel when none are left.
fn remove(app: &mut App, key: u64) {
    if let Some(index) = app.cx.stack.iter().position(|e| e.key == key) {
        delete_staging(&app.cx.stack.remove(index));
    }
    let Some(id) = app.find(&Kind::Preview) else { return };
    if app.cx.stack.is_empty() {
        app.close(id);
    } else {
        let rect = window_rect(&app.cx);
        app.place(id, rect);
    }
}

fn dismiss(cx: &mut Cx) {
    cx.with(|app| {
        if let Some(id) = app.find(&Kind::Preview) {
            app.close(id);
        }
    });
}

/// Runs `work` off the UI thread; on success shows a toast and retires the card.
fn background(key: u64, path: PathBuf, work: impl FnOnce(RgbaImage) -> Result<(String, String), String> + Send + 'static) {
    std::thread::spawn(move || {
        let result = load_composited(&path, &Typeface::load()).and_then(work);
        win::post(move |app| match result {
            Ok((title, detail)) => {
                hud::show(&mut app.cx, &title, &detail);
                remove(app, key);
                if let Some(id) = app.find(&Kind::Preview) {
                    app.close(id);
                }
            }
            Err(err) => hud::show(&mut app.cx, "Screenshot Action Failed", &err),
        });
    });
}

fn perform(action: CardAction, entry: Entry, cx: &mut Cx) {
    let path = entry.file.path().to_path_buf();
    let key = entry.key;
    match action {
        CardAction::Copy => background(key, path, |image| {
            copy_image(&image, &encode_png(&image)?)?;
            Ok(("Copied".into(), String::new()))
        }),
        CardAction::Compress => {
            let quality = cx.settings.compression_quality;
            background(key, path, move |image| {
                let jpeg = encode(&image, ExportFormat::Jpeg, quality)?;
                let temp = shell::staging_dir().join("clipboard.jpg");
                std::fs::write(&temp, jpeg).map_err(|e| e.to_string())?;
                let compressed = decode(&temp)?;
                let _ = std::fs::remove_file(&temp);
                copy_image(&compressed, &encode_png(&compressed)?)?;
                Ok(("Copied".into(), "Compressed JPEG".into()))
            });
        }
        CardAction::Save => {
            if entry.file.saved.is_some() {
                cx.with(move |app| remove(app, key));
                dismiss(cx);
                return;
            }
            let settings = cx.settings.clone();
            let jpeg = settings.export_format == ExportFormat::Jpeg;
            let folder = shell::export_dir(&settings);
            if settings.save_uses_folder() {
                let name = build_file_name(&settings.file_name_pattern, &local_stamp(), &entry.kind, if jpeg { "jpg" } else { "png" });
                background(key, path, move |image| {
                    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                    let target = resolve_unique(&folder, &name);
                    let bytes = encode(&image, settings.export_format, settings.compression_quality)?;
                    std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
                    Ok(("Saved".into(), target.file_name().unwrap_or_default().to_string_lossy().into_owned()))
                });
            } else {
                let name = build_file_name(&settings.file_name_pattern, &local_stamp(), &entry.kind, "png");
                let owner = cx.hwnd();
                cx.later(move || {
                    let Some(target) = shell::save_image_as(Some(owner), &folder, &name) else { return };
                    let format = match target.extension().and_then(|e| e.to_str()) {
                        Some(e) if e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg") => ExportFormat::Jpeg,
                        _ => ExportFormat::Png,
                    };
                    let result = load_composited(&path, &Typeface::load())
                        .and_then(|image| encode(&image, format, settings.compression_quality))
                        .and_then(|bytes| std::fs::write(&target, bytes).map_err(|e| e.to_string()));
                    win::with(|app| match result {
                        Ok(()) => {
                            remove(app, key);
                            if let Some(id) = app.find(&Kind::Preview) {
                                app.close(id);
                            }
                        }
                        Err(err) => hud::show(&mut app.cx, "Save Failed", &err),
                    });
                });
            }
        }
        CardAction::Annotate => {
            cx.with(move |app| app.open_editor(path));
            dismiss(cx);
        }
        CardAction::View => {
            shell::reveal(&path);
            dismiss(cx);
        }
        CardAction::Delete => cx.with(move |app| remove(app, key)),
        CardAction::Close => dismiss(cx),
        CardAction::Pin => match load_composited(&path, &cx.fonts) {
            Ok(image) => {
                pin::open(cx, image, None);
                dismiss(cx);
            }
            Err(err) => hud::show(cx, "Pin Failed", &err),
        },
        CardAction::CopyText => match load_composited(&path, &cx.fonts) {
            Ok(image) => {
                cx.with(move |app| app.recognize_text(image));
                dismiss(cx);
            }
            Err(err) => hud::show(cx, "Copy Text Failed", &err),
        },
    }
}

fn ease_out_back(t: f32) -> f32 {
    let t = t - 1.0;
    1.0 + t * t * (1.35 * t + 0.35)
}

impl PreviewView {
    /// Skips the entrance and shows a card as hovered, for screenshots.
    pub fn demonstrate(&mut self, hover: Option<u64>) {
        self.born = Instant::now().checked_sub(Duration::from_secs(2)).unwrap_or_else(Instant::now);
        self.hover = hover;
        self.fade = if hover.is_some() { 1.0 } else { 0.0 };
    }

    /// Draws one card and returns the action clicked on it, if any.
    fn card(&mut self, ui: &mut Ui, cx: &Cx, entry: &Entry, r: Rect) -> Option<CardAction> {
        ui.shadow(r, RADIUS, 14.0, 7.0, 0.34);
        ui.fill(r, RADIUS, ui::WHITE);
        let inner = r.inset(3.0);
        ui.fill(inner, RADIUS - 3.0, [0x2C, 0x2C, 0x2E, 255]);
        ui.image_fit(&entry.thumb, inner, RADIUS - 3.0);

        if self.hover != Some(entry.key) || self.fade <= 0.01 {
            return None;
        }
        let fade = self.fade;
        let a = |v: u8| (v as f32 * fade) as u8;
        ui.image_cover(&entry.frosted, inner, RADIUS - 3.0);
        ui.fill(inner, RADIUS - 3.0, [0, 0, 0, a(110)]);

        let mut clicked = None;
        let corners = [
            (cx.cards.top_leading, inner.x + 8.0, inner.y + 8.0),
            (cx.cards.top_trailing, inner.right() - 36.0, inner.y + 8.0),
            (cx.cards.bottom_leading, inner.x + 8.0, inner.bottom() - 36.0),
            (cx.cards.bottom_trailing, inner.right() - 36.0, inner.bottom() - 36.0),
        ];
        for (action, x, y) in corners {
            let Some(action) = action else { continue };
            let button = Rect::new(x, y, 28.0, 28.0);
            let hot = ui.hovering(button);
            if ui.click(ui::id((entry.key, action as u8)), button) {
                clicked = Some(action);
            }
            ui.shadow(button, 14.0, 5.0, 2.0, 0.24 * fade);
            ui.fill(button, 14.0, [255, 255, 255, a(if hot { 255 } else { 232 })]);
            ui.icon(action.glyph(), button.cx(), button.cy(), 12.0, [0, 0, 0, a(235)]);
            ui.tooltip(button, action.help());
        }

        let pills = &cx.cards.center;
        let mut y = inner.cy() - (pills.len() as f32 * 29.0 - 5.0) / 2.0;
        for &action in pills {
            let w = (ui.width(action.title(), 12.0, Face::Semibold) + 28.0).max(78.0);
            let pill = Rect::new(inner.cx() - w / 2.0, y, w, 24.0);
            y += 29.0;
            let hot = ui.hovering(pill);
            if ui.click(ui::id((entry.key, action as u8)), pill) {
                clicked = Some(action);
            }
            ui.fill(pill, 12.0, [255, 255, 255, a(if hot { 255 } else { 228 })]);
            ui.text_center(action.title(), pill, 12.0, [24, 24, 26, a(255)], Face::Semibold);
            ui.tooltip(pill, action.help());
        }
        clicked
    }
}

impl View for PreviewView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let now = Instant::now();
        let step = now.duration_since(self.last_frame).as_secs_f32().min(0.05);
        self.last_frame = now;

        let age = self.born.elapsed().as_secs_f32();
        let from = if cx.settings.preview_position == PreviewPosition::Right { SLIDE } else { -SLIDE };
        let slide = if age >= 0.42 { 0.0 } else { from * (1.0 - ease_out_back(age / 0.42)) };

        let cards: Vec<(Entry, Rect)> = cx
            .stack
            .iter()
            .enumerate()
            .map(|(i, e)| (e.clone(), Rect::new(PAD + slide, PAD + i as f32 * (CARD_H + SPACING), CARD_W, CARD_H)))
            .filter(|(_, r)| r.y + r.h <= ui.h)
            .collect();
        let under = cards.iter().find(|(_, r)| r.contains(ui.input.x, ui.input.y)).map(|(e, _)| e.key);
        if under.is_some() {
            if self.hover != under {
                self.hover = under;
                self.fade = 0.0;
            }
            self.fade = (self.fade + step.max(0.016) / 0.15).min(1.0);
            self.idle_since = now;
        } else {
            self.fade = (self.fade - step.max(0.016) / 0.18).max(0.0);
        }

        let mut action = None;
        for (entry, r) in &cards {
            if let Some(clicked) = self.card(ui, cx, entry, *r) {
                action = Some((clicked, entry.clone()));
            }
        }
        if ui.input.pressed {
            // Buttons claim the press; anything else on a card can be dragged.
            self.armed = if ui.state.active.is_none() { under } else { None };
        }
        if !ui.input.down {
            self.armed = None;
        }
        if ui.input.middle {
            if let Some(key) = under {
                cx.with(move |app| remove(app, key));
            }
        }
        ui.hand |= under.is_some();
        if let Some((action, entry)) = action {
            perform(action, entry, cx);
        }
    }

    fn pointer_moved(&mut self, input: &Input, cx: &mut Cx) {
        let Some(key) = self.armed else { return };
        if !input.down || (input.x - input.press_x).hypot(input.y - input.press_y) < 5.0 {
            return;
        }
        self.armed = None;
        let Some(entry) = cx.stack.iter().find(|e| e.key == key) else { return };
        let path = entry.file.path().to_path_buf();
        let owner = cx.hwnd();
        let close_after = cx.settings.preview_close_after_dragging;
        cx.later(move || {
            if shell::drag_file(owner, &path) && close_after {
                win::with(|app| {
                    if let Some(id) = app.find(&Kind::Preview) {
                        app.close(id);
                    }
                });
            }
        });
    }

    fn interval(&self) -> u32 {
        let fading = (self.hover.is_some() && self.fade > 0.0 && self.fade < 1.0) || self.born.elapsed() < Duration::from_millis(480);
        if fading {
            15
        } else {
            250
        }
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        let seconds = cx.settings.preview_auto_close_seconds;
        // A held button means a drag or dialog is in progress.
        if seconds > 0 && self.fade <= 0.0 && self.armed.is_none() && self.idle_since.elapsed().as_secs() >= seconds as u64 {
            cx.close();
        }
        self.interval() < 100
    }

    fn settings_changed(&mut self, cx: &mut Cx) {
        let (id, rect) = (cx.window, window_rect(cx));
        cx.with(move |app| app.place(id, rect));
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
