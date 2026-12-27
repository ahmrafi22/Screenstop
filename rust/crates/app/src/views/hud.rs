//! Capsule toast at the top of the screen.

use std::any::Any;
use std::time::Instant;

use screenstop_core::PixelRect;
use screenstop_render::Face;

use crate::ui::{Rect, Ui, WHITE};
use crate::win::{monitor_at_cursor, scale_at, Cmd, Cx, Kind, Shape, Spec, View};

const MARGIN: f32 = 20.0;

pub struct HudView {
    title: String,
    detail: String,
    since: Instant,
}

pub fn show(cx: &mut Cx, title: &str, detail: &str) {
    let monitor = monitor_at_cursor();
    let scale = scale_at(monitor.x + monitor.width / 2, monitor.y + monitor.height / 2);
    let measure = |text: &str, size: f32, face| cx.fonts.width(text, size * scale, face) / scale;
    let mut detail: String = detail.to_string();
    if measure(&detail, 11.5, Face::Regular) > 300.0 {
        while !detail.is_empty() && measure(&detail, 11.5, Face::Regular) > 288.0 {
            detail.pop();
        }
        detail.push('\u{2026}');
    }
    let text = measure(title, 13.0, Face::Semibold).max(measure(&detail, 11.5, Face::Regular));
    let width = 10.0 + 24.0 + 10.0 + text + 18.0;
    let (w, h) = (((width + MARGIN * 2.0) * scale).ceil() as i32, ((48.0 + MARGIN * 2.0) * scale).ceil() as i32);
    let rect = PixelRect::new(monitor.x + (monitor.width - w) / 2, monitor.y + ((18.0 - MARGIN) * scale) as i32, w, h);
    let title = title.to_string();
    cx.cmds.push_back(Cmd::With(Box::new(move |app| {
        if let Some(old) = app.find(&Kind::Hud) {
            app.close(old);
        }
        app.open(
            Spec { kind: Kind::Hud, title: "ScreenstopHud".into(), shape: Shape::Layered { rect, activate: false } },
            Box::new(HudView { title, detail, since: Instant::now() }),
        );
    })));
}

impl View for HudView {
    fn paint(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        let capsule = Rect::new(MARGIN, MARGIN, ui.w - MARGIN * 2.0, ui.h - MARGIN * 2.0);
        ui.shadow(capsule, 22.0, 14.0, 5.0, 0.3);
        ui.fill(capsule, 22.0, [28, 28, 30, 238]);
        let (cx, cy) = (capsule.x + 22.0, capsule.cy());
        ui.circle(cx, cy, 12.0, [0x30, 0xD1, 0x58, 255]);
        ui.icon('\u{E73E}', cx, cy, 12.0, WHITE);
        let x = cx + 22.0;
        if self.detail.is_empty() {
            ui.text(&self.title, x, cy, 13.0, WHITE, Face::Semibold);
        } else {
            ui.text(&self.title, x, cy - 8.0, 13.0, WHITE, Face::Semibold);
            ui.label(&self.detail, x, cy + 9.0, 11.5, [255, 255, 255, 170]);
        }
    }

    fn interval(&self) -> u32 {
        30
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        let age = self.since.elapsed().as_millis();
        if age > 1820 {
            cx.close();
        }
        age < 200 || age > 1580
    }

    fn opacity(&self) -> u8 {
        let age = self.since.elapsed().as_millis() as f32;
        let fade = (age / 160.0).min(1.0) * (1.0 - ((age - 1600.0) / 220.0).clamp(0.0, 1.0));
        (fade.clamp(0.05, 1.0) * 255.0) as u8
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
