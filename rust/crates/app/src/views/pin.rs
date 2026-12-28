//! A screenshot floating on top of other windows.

use std::any::Any;

use screenstop_capture::{copy_image, cursor_pos, RgbaImage};
use screenstop_core::{build_file_name, local_stamp, PixelRect};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{encode_png, resize, to_pixmap};

use crate::ui::{Input, Rect, Ui, WHITE};
use crate::views::{hud, menu};
use crate::win::{self, monitor_at_cursor, scale_at, App, Cursor, Cx, Kind, Shape, Spec, View};
use crate::{shell, theme};

const PAD: f32 = 16.0;

pub struct PinView {
    image: RgbaImage,
    picture: Option<Pixmap>,
    rect: PixelRect,
    base: (f32, f32),
    zoom: f32,
    opacity: f32,
    scale: f32,
    grab: Option<(i32, i32)>,
}

/// `at` is the physical top-left; by default the pin is centred.
pub fn open(cx: &mut Cx, image: RgbaImage, at: Option<(i32, i32)>) {
    let monitor = monitor_at_cursor();
    let scale = scale_at(monitor.x + monitor.width / 2, monitor.y + monitor.height / 2);
    let (w, h) = (image.width as f32 / scale, image.height as f32 / scale);
    let fit = (monitor.work_width as f32 / scale * 0.6 / w).min(monitor.work_height as f32 / scale * 0.6 / h).min(1.0);
    let mut view = PinView { image, picture: None, rect: PixelRect::new(0, 0, 1, 1), base: (w, h), zoom: fit, opacity: 1.0, scale, grab: None };
    let (pw, ph) = view.window_size();
    let (x, y) = at.unwrap_or((monitor.work_x + (monitor.work_width - pw) / 2, monitor.work_y + (monitor.work_height - ph) / 2));
    view.rect = PixelRect::new(x, y, pw, ph);
    cx.open(
        Spec { kind: Kind::Pin, title: "ScreenstopPin".into(), shape: Shape::Layered { rect: view.rect, activate: true } },
        view,
    );
}

impl PinView {
    fn window_size(&self) -> (i32, i32) {
        let w = (self.base.0 * self.zoom).max(48.0) + PAD * 2.0;
        let h = (self.base.1 * self.zoom).max(48.0) + PAD * 2.0;
        ((w * self.scale).round() as i32, (h * self.scale).round() as i32)
    }

    /// Resizes around the current centre.
    fn set_zoom(&mut self, zoom: f32, cx: &mut Cx) {
        self.zoom = zoom.clamp(0.1, 4.0);
        let (w, h) = self.window_size();
        let (mid_x, mid_y) = (self.rect.x + self.rect.width / 2, self.rect.y + self.rect.height / 2);
        self.rect = PixelRect::new(mid_x - w / 2, mid_y - h / 2, w, h);
        self.place(cx);
    }

    fn place(&self, cx: &mut Cx) {
        let (id, rect) = (cx.window, self.rect);
        cx.with(move |app| app.place(id, rect));
    }

    fn copy(&self, cx: &mut Cx) {
        match encode_png(&self.image).and_then(|png| copy_image(&self.image, &png)) {
            Ok(()) => hud::show(cx, "Copied", ""),
            Err(err) => hud::show(cx, "Copy Failed", &err),
        }
    }

    fn save_as(&self, cx: &mut Cx) {
        let image = self.image.clone();
        let owner = cx.hwnd();
        let folder = shell::export_dir(&cx.settings);
        cx.later(move || {
            let name = build_file_name("screenstop-{date}-{time}", &local_stamp(), "pin", "png");
            let Some(path) = shell::save_image_as(Some(owner), &folder, &name) else { return };
            if let Err(err) = encode_png(&image).and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string())) {
                win::with(|app| hud::show(&mut app.cx, "Could Not Save", &err));
            }
        });
    }

    fn open_menu(&self, cx: &mut Cx) {
        let id = cx.window;
        let row = |label: &str, shortcut: &str| menu::Item { label: label.into(), shortcut: shortcut.into(), ..Default::default() };
        let items = vec![
            row("Copy", "Ctrl+C"),
            row("Save As\u{2026}", ""),
            row("Actual Size", ""),
            menu::Item::separator(),
            row("Close", "Esc"),
            row("Close All Pins", ""),
        ];
        menu::open(cx, items, cursor_pos(), move |index| {
            win::with(|app: &mut App| match index {
                0 => {
                    app.view_of::<PinView, _>(id, |pin, cx| pin.copy(cx));
                }
                1 => {
                    app.view_of::<PinView, _>(id, |pin, cx| pin.save_as(cx));
                }
                2 => {
                    app.view_of::<PinView, _>(id, |pin, cx| pin.set_zoom(1.0, cx));
                }
                4 => app.close(id),
                5 => {
                    let pins: Vec<_> = app.windows.values().filter(|w| w.kind == Kind::Pin).map(|w| w.id).collect();
                    for pin in pins {
                        app.close(pin);
                    }
                }
                _ => {}
            });
        });
    }
}

impl View for PinView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.scale = ui.scale;
        let body = Rect::new(PAD, PAD, ui.w - PAD * 2.0, ui.h - PAD * 2.0);
        let (pw, ph) = ((body.w * ui.scale).round() as u32, (body.h * ui.scale).round() as u32);
        ui.shadow(body, 0.0, 14.0, 6.0, 0.4);
        if pw <= self.image.width {
            if self.picture.as_ref().is_none_or(|p| p.width() != pw || p.height() != ph) {
                self.picture = Some(to_pixmap(&resize(&self.image, pw, ph)));
            }
        } else if self.picture.as_ref().is_none_or(|p| p.width() != self.image.width) {
            self.picture = Some(to_pixmap(&self.image));
        }
        if let Some(picture) = &self.picture {
            ui.image_cover(picture, body, 0.0);
        }
        ui.stroke(body.inset(0.5), 0.0, 1.0, [255, 255, 255, 70]);

        if body.contains(ui.input.x, ui.input.y) {
            let close = Rect::new(body.x + 6.0, body.y + 6.0, 24.0, 24.0);
            ui.fill(close, 12.0, theme::Theme::new(true).glass);
            ui.icon('\u{E711}', close.cx(), close.cy(), 9.0, WHITE);
            if ui.click(crate::ui::id("pin-close"), close) {
                cx.close();
            }
            ui.tooltip(close, "Close (Esc)");
        }
        if ui.input.pressed && ui.state.active.is_none() {
            if ui.input.double {
                cx.close();
            } else {
                let (x, y) = cursor_pos();
                self.grab = Some((x - self.rect.x, y - self.rect.y));
            }
        }
        if !ui.input.down {
            self.grab = None;
        }
        if ui.input.right {
            self.open_menu(cx);
        }
        if ui.input.wheel != 0.0 {
            if ui.input.ctrl {
                self.opacity = (self.opacity + 0.1 * ui.input.wheel.signum()).clamp(0.2, 1.0);
                ui.changed = true;
            } else {
                let factor = if ui.input.wheel > 0.0 { 1.1 } else { 1.0 / 1.1 };
                self.set_zoom(self.zoom * factor, cx);
            }
        }
    }

    fn pointer_moved(&mut self, input: &Input, cx: &mut Cx) {
        if let (Some((dx, dy)), true) = (self.grab, input.down) {
            let (x, y) = cursor_pos();
            self.rect.x = x - dx;
            self.rect.y = y - dy;
            self.place(cx);
        }
    }

    fn key(&mut self, vk: u32, input: &Input, cx: &mut Cx) -> bool {
        match vk {
            0x1B => cx.close(),
            0x43 if input.ctrl => self.copy(cx),
            _ => return false,
        }
        true
    }

    fn opacity(&self) -> u8 {
        (self.opacity * 255.0).round() as u8
    }

    fn cursor(&self, input: &Input) -> Option<Cursor> {
        input.down.then_some(Cursor::Move)
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
