//! Area selection, window picking, and the self-timer countdown.

use std::any::Any;
use std::rc::Rc;
use std::time::Instant;

use screenstop_capture::{list_windows, monitors, virtual_bounds, Monitor, RgbaImage, WindowShot};
use screenstop_core::PixelRect;
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{to_pixmap, Face};

use crate::app::Mode;
use crate::ui::{Input, Rect, Ui, WHITE};
use crate::views::hud;
use crate::win::{Cursor, Cx, Kind, Shape, Spec, View};

const MIN_SELECTION: i32 = 3;
const LOUPE_PIXELS: i32 = 15;
const LOUPE_SIZE: f32 = 120.0;
const CAPSULE: [u8; 4] = [28, 28, 30, 225];

fn overlay_spec(title: &str, rect: PixelRect, activate: bool) -> Spec {
    Spec { kind: Kind::Overlay, title: title.into(), shape: Shape::Layered { rect, activate } }
}

fn capsule(ui: &mut Ui, text: &str, center_x: f32, top: f32, size: f32) {
    let w = ui.width(text, size, Face::Semibold) + 28.0;
    let x = (center_x - w / 2.0).clamp(0.0, (ui.w - w).max(0.0));
    let r = Rect::new(x, top, w, size + 16.0);
    ui.fill(r, r.h / 2.0, CAPSULE);
    ui.text_center(text, r, size, WHITE, Face::Semibold);
}

// ── Area ─────────────────────────────────────────────────────────────────

pub struct AreaView {
    frozen: Rc<RgbaImage>,
    sharp: Pixmap,
    dimmed: Pixmap,
    /// Anchor and current corner in frozen-image pixels.
    anchor: (i32, i32),
    current: (i32, i32),
    pointer: (i32, i32),
    dragging: bool,
    selected: bool,
    text_mode: bool,
    finished: bool,
}

impl AreaView {
    pub fn new(image: RgbaImage, text_mode: bool) -> Self {
        let sharp = to_pixmap(&image);
        let mut dimmed = sharp.clone();
        let keep = 255 - 105u32;
        for px in dimmed.data_mut().chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c = ((*c as u32 * keep + 127) / 255) as u8;
            }
        }
        Self {
            frozen: Rc::new(image),
            sharp,
            dimmed,
            anchor: (0, 0),
            current: (0, 0),
            pointer: (-1, -1),
            dragging: false,
            selected: false,
            text_mode,
            finished: false,
        }
    }

    /// For screenshots of the overlay itself.
    pub fn demonstrate(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.anchor = from;
        self.current = to;
        self.pointer = to;
        self.selected = true;
    }

    fn selection(&self) -> PixelRect {
        let (w, h) = (self.frozen.width as i32, self.frozen.height as i32);
        let x0 = self.anchor.0.min(self.current.0).clamp(0, w);
        let y0 = self.anchor.1.min(self.current.1).clamp(0, h);
        let x1 = self.anchor.0.max(self.current.0).clamp(0, w);
        let y1 = self.anchor.1.max(self.current.1).clamp(0, h);
        PixelRect::new(x0, y0, x1 - x0, y1 - y0)
    }

    fn cancel(&mut self, cx: &mut Cx) {
        if !self.finished {
            self.finished = true;
            cx.close();
        }
    }

    fn confirm(&mut self, cx: &mut Cx) {
        if self.finished {
            return;
        }
        let region = self.selection();
        self.cancel(cx);
        if region.width >= MIN_SELECTION && region.height >= MIN_SELECTION {
            let (frozen, text) = (self.frozen.clone(), self.text_mode);
            cx.with(move |app| app.finish_area(&frozen, region, text));
        }
    }

    fn copy_color(&mut self, cx: &mut Cx) {
        let (x, y) = self.pointer;
        if x < 0 || y < 0 || x >= self.frozen.width as i32 || y >= self.frozen.height as i32 {
            return;
        }
        let [r, g, b, _] = self.frozen.pixel(x as u32, y as u32);
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        self.cancel(cx);
        match screenstop_capture::copy_text(&hex) {
            Ok(()) => hud::show(cx, "Colour Copied", &hex),
            Err(err) => hud::show(cx, "Copy Failed", &err),
        }
    }

    fn loupe(&self, ui: &mut Ui) {
        let (px, py) = self.pointer;
        let (fw, fh) = (self.frozen.width as i32, self.frozen.height as i32);
        if px < 0 || py < 0 || px >= fw || py >= fh || fw < LOUPE_PIXELS || fh < LOUPE_PIXELS {
            return;
        }
        let (x, y) = (px as f32 / ui.scale, py as f32 / ui.scale);
        let (bw, bh) = (LOUPE_SIZE + 8.0, LOUPE_SIZE + 34.0);
        let left = if x + 22.0 + bw > ui.w { x - 22.0 - bw } else { x + 22.0 };
        let top = if y + 22.0 + bh > ui.h { y - 22.0 - bh } else { y + 22.0 };
        let body = Rect::new(left, top, bw, bh);
        ui.shadow(body, 15.0, 10.0, 4.0, 0.4);
        ui.fill(body, 15.0, [28, 28, 30, 235]);

        let half = LOUPE_PIXELS / 2;
        let cell = LOUPE_SIZE / LOUPE_PIXELS as f32;
        let origin = ((px - half).clamp(0, fw - LOUPE_PIXELS), (py - half).clamp(0, fh - LOUPE_PIXELS));
        // Magnified offscreen first so the picture can have rounded corners.
        let side = (LOUPE_SIZE * ui.scale).round() as u32;
        let mut zoomed = screenstop_render::tiny_skia::Pixmap::new(side, side).expect("loupe");
        for (i, out) in zoomed.data_mut().chunks_exact_mut(4).enumerate() {
            let col = (i as u32 % side) as i32 * LOUPE_PIXELS / side as i32;
            let row = (i as u32 / side) as i32 * LOUPE_PIXELS / side as i32;
            let [r, g, b, _] = self.frozen.pixel((origin.0 + col) as u32, (origin.1 + row) as u32);
            out.copy_from_slice(&[r, g, b, 255]);
        }
        ui.image_cover(&zoomed, Rect::new(left + 4.0, top + 4.0, LOUPE_SIZE, LOUPE_SIZE), 11.0);
        let mid = Rect::new(left + 4.0 + half as f32 * cell, top + 4.0 + half as f32 * cell, cell, cell);
        ui.stroke(mid, 0.0, 1.5, WHITE);

        let [r, g, b, _] = self.frozen.pixel(px as u32, py as u32);
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        let text = ui.width(&hex, 11.5, Face::Mono);
        let start = body.cx() - (text + 18.0) / 2.0;
        let cy = top + LOUPE_SIZE + 19.0;
        let swatch = Rect::new(start, cy - 6.0, 12.0, 12.0);
        ui.fill(swatch, 3.0, [r, g, b, 255]);
        ui.stroke(swatch, 3.0, 1.0, WHITE);
        ui.text(&hex, start + 18.0, cy, 11.5, WHITE, Face::Mono);
    }
}

impl View for AreaView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if ui.input.right {
            return self.cancel(cx);
        }
        if ui.input.pressed && !ui.input.double {
            self.anchor = self.pointer;
            self.current = self.pointer;
            self.dragging = true;
            self.selected = true;
        }
        if ui.input.released && self.dragging {
            self.dragging = false;
            self.confirm(cx);
        }

        let (fw, fh) = (self.sharp.width() as usize, self.sharp.height() as usize);
        let region = self.selection();
        if ui.px.width() as usize == fw && ui.px.height() as usize == fh {
            // Copy rows directly: this runs on every pointer move.
            let data = ui.px.data_mut();
            data.copy_from_slice(self.dimmed.data());
            if self.selected {
                for y in region.y..region.y + region.height {
                    let from = (y as usize * fw + region.x as usize) * 4;
                    let to = from + region.width as usize * 4;
                    data[from..to].copy_from_slice(&self.sharp.data()[from..to]);
                }
            }
        } else {
            let (w, h) = (ui.w, ui.h);
            ui.image_cover(&self.dimmed, Rect::new(0.0, 0.0, w, h), 0.0);
        }

        let s = ui.scale;
        if self.selected {
            let r = Rect::new(region.x as f32 / s, region.y as f32 / s, region.width as f32 / s, region.height as f32 / s);
            ui.stroke(r.inset(-0.75), 0.0, 1.5, WHITE);
            let mut badge_y = r.bottom() + 8.0;
            if badge_y + 28.0 > ui.h {
                badge_y = (r.y - 36.0).max(0.0);
            }
            capsule(ui, &format!("{} \u{00D7} {}", region.width, region.height), r.cx(), badge_y, 12.0);
        } else {
            let hint = if self.text_mode {
                "Select text to copy  \u{00B7}  Esc to cancel"
            } else {
                "Drag to capture  \u{00B7}  Shift square  \u{00B7}  Space move  \u{00B7}  C copy colour  \u{00B7}  Esc cancel"
            };
            let center = ui.w / 2.0;
            capsule(ui, hint, center, 24.0, 13.0);
        }
        if !self.dragging && self.pointer.0 >= 0 {
            let (x, y) = (self.pointer.0 as f32 / s, self.pointer.1 as f32 / s);
            let (w, h) = (ui.w, ui.h);
            ui.fill(Rect::new(0.0, y, w, 1.0), 0.0, [255, 255, 255, 150]);
            ui.fill(Rect::new(x, 0.0, 1.0, h), 0.0, [255, 255, 255, 150]);
        }
        self.loupe(ui);
    }

    fn pointer_moved(&mut self, input: &Input, cx: &mut Cx) {
        let scale = cx.scale;
        let next = ((input.x * scale).round() as i32, (input.y * scale).round() as i32);
        if self.dragging {
            if input.space {
                let (dx, dy) = (next.0 - self.pointer.0, next.1 - self.pointer.1);
                self.anchor = (self.anchor.0 + dx, self.anchor.1 + dy);
                self.current = (self.current.0 + dx, self.current.1 + dy);
            } else if input.shift {
                let (dx, dy) = (next.0 - self.anchor.0, next.1 - self.anchor.1);
                let side = dx.abs().max(dy.abs());
                self.current = (self.anchor.0 + side * dx.signum(), self.anchor.1 + side * dy.signum());
            } else {
                self.current = next;
            }
        }
        self.pointer = next;
    }

    fn key(&mut self, vk: u32, _input: &Input, cx: &mut Cx) -> bool {
        match vk {
            0x1B => self.cancel(cx),
            0x0D => {
                self.dragging = false;
                if self.selected {
                    self.confirm(cx);
                } else {
                    self.cancel(cx);
                }
            }
            0x43 if !self.dragging => self.copy_color(cx),
            _ => return false,
        }
        true
    }

    fn cursor(&self, _input: &Input) -> Option<Cursor> {
        Some(Cursor::Cross)
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn select_area(cx: &mut Cx, monitor: Monitor, image: RgbaImage, text: bool) {
    let rect = PixelRect::new(monitor.x, monitor.y, monitor.width, monitor.height);
    cx.open(overlay_spec("ScreenstopArea", rect, true), AreaView::new(image, text));
}

// ── Window picker ────────────────────────────────────────────────────────

struct PickerView {
    origin: (i32, i32),
    windows: Vec<WindowShot>,
    hovered: Option<usize>,
    done: bool,
}

pub fn pick_window(cx: &mut Cx) {
    let Some(bounds) = virtual_bounds(&monitors()) else {
        return hud::show(cx, "Capture Failed", "No display found.");
    };
    let view = PickerView { origin: (bounds.x, bounds.y), windows: list_windows(std::process::id()), hovered: None, done: false };
    let rect = PixelRect::new(bounds.x, bounds.y, bounds.width, bounds.height);
    cx.open(overlay_spec("ScreenstopPicker", rect, true), view);
}

impl PickerView {
    fn close(&mut self, cx: &mut Cx) {
        if !self.done {
            self.done = true;
            cx.close();
        }
    }
}

impl View for PickerView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let s = ui.scale;
        ui.clear([0, 0, 0, 70]);
        let (px, py) = (
            self.origin.0 + (ui.input.x * s).round() as i32,
            self.origin.1 + (ui.input.y * s).round() as i32,
        );
        self.hovered = self
            .windows
            .iter()
            .enumerate()
            .filter(|(_, w)| ui.input.x >= 0.0 && PixelRect::new(w.x, w.y, w.width, w.height).contains(px, py))
            .min_by_key(|(_, w)| w.width as i64 * w.height as i64)
            .map(|(i, _)| i);

        if let Some(shot) = self.hovered.map(|i| &self.windows[i]) {
            let r = Rect::new(
                (shot.x - self.origin.0) as f32 / s,
                (shot.y - self.origin.1) as f32 / s,
                shot.width as f32 / s,
                shot.height as f32 / s,
            );
            ui.fill(r, 10.0, [0x0A, 0x84, 0xFF, 56]);
            ui.stroke(r.inset(1.5), 10.0, 3.0, [0x0A, 0x84, 0xFF, 255]);
            let title: String = shot.title.chars().take(60).collect();
            let label_y = if r.y - 34.0 < 2.0 { r.y + 8.0 } else { r.y - 34.0 };
            let w = ui.width(&title, 12.0, Face::Semibold) + 28.0;
            capsule(ui, &title, r.x + w / 2.0, label_y, 12.0);
        }
        let center = ui.w / 2.0;
        capsule(ui, "Click a window to capture it  \u{00B7}  Esc to cancel", center, 20.0, 13.0);

        if ui.input.right {
            self.close(cx);
        } else if ui.input.released && !self.done {
            if let Some(shot) = self.hovered.map(|i| self.windows[i].clone()) {
                self.close(cx);
                cx.with(move |app| app.finish_window(shot));
            }
        }
    }

    fn key(&mut self, vk: u32, _input: &Input, cx: &mut Cx) -> bool {
        if vk == 0x1B {
            self.close(cx);
        }
        vk == 0x1B
    }

    fn cursor(&self, _input: &Input) -> Option<Cursor> {
        Some(Cursor::Hand)
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

// ── Countdown ────────────────────────────────────────────────────────────

struct CountdownView {
    started: Instant,
    seconds: u32,
    mode: Mode,
    done: bool,
}

pub fn countdown(cx: &mut Cx, monitor: Monitor, seconds: u32, mode: Mode) {
    let scale = crate::win::scale_at(monitor.x + monitor.width / 2, monitor.y + monitor.height / 2);
    let size = (200.0 * scale) as i32;
    let rect = PixelRect::new(monitor.x + (monitor.width - size) / 2, monitor.y + (monitor.height - size) / 2, size, size);
    cx.open(overlay_spec("ScreenstopCountdown", rect, false), CountdownView { started: Instant::now(), seconds, mode, done: false });
}

impl View for CountdownView {
    fn paint(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        let (cx, cy) = (ui.w / 2.0, ui.h / 2.0);
        ui.circle(cx, cy, 88.0, [28, 28, 30, 215]);
        ui.ring(cx, cy, 87.5, 1.0, [255, 255, 255, 60]);
        let left = self.seconds.saturating_sub(self.started.elapsed().as_secs() as u32).max(1);
        ui.text_center(&left.to_string(), Rect::new(cx - 88.0, cy - 88.0, 176.0, 176.0), 88.0, WHITE, Face::Semibold);
    }

    fn interval(&self) -> u32 {
        100
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        if !self.done && self.started.elapsed().as_secs() >= self.seconds as u64 {
            self.done = true;
            cx.close();
            let mode = self.mode;
            cx.with(move |app| app.capture_now(mode));
        }
        true
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
