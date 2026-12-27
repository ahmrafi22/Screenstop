//! Rounded pop-up menu used by the tray, combo boxes, and context menus.

use std::any::Any;

use screenstop_core::PixelRect;
use screenstop_render::Face;

use crate::ui::{self, Input, Rect, Ui, WHITE};
use crate::win::{scale_at, Cursor, Cx, Kind, Shape, Spec, View};

#[derive(Clone, Default)]
pub struct Item {
    pub label: String,
    pub icon: Option<char>,
    pub shortcut: String,
    pub checked: bool,
    pub disabled: bool,
    pub separator: bool,
}

impl Item {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), ..Self::default() }
    }
    pub fn separator() -> Self {
        Self { separator: true, disabled: true, ..Self::default() }
    }
}

const PAD: f32 = 14.0;
const ROW: f32 = 30.0;
const SEPARATOR: f32 = 9.0;
const INNER: f32 = 5.0;

type Pick = Box<dyn FnOnce(usize)>;

pub struct MenuView {
    items: Vec<Item>,
    on_pick: Option<Pick>,
    highlight: Option<usize>,
    scroll: f32,
    closing: bool,
}

/// Opens a menu with its top-left near `at` (physical pixels), flipped to stay
/// on screen.
pub fn open(cx: &mut Cx, items: Vec<Item>, at: (i32, i32), on_pick: impl FnOnce(usize) + 'static) {
    let scale = scale_at(at.0, at.1);
    let monitor = screenstop_capture::monitor_at(at.0, at.1).unwrap_or_else(crate::win::monitor_at_cursor);
    let measure = |text: &str, size: f32| cx.fonts.width(text, size * scale, Face::Regular) / scale;
    let icons = items.iter().any(|i| i.icon.is_some());
    let label = items.iter().map(|i| measure(&i.label, 12.5)).fold(0.0, f32::max);
    let shortcut = items.iter().map(|i| measure(&i.shortcut, 11.5)).fold(0.0, f32::max);
    let width = (label + if icons { 52.0 } else { 44.0 } + if shortcut > 0.0 { shortcut + 28.0 } else { 0.0 }).clamp(150.0, 460.0);
    let height = content_height(&items).min((monitor.work_height as f32 / scale - 40.0).max(120.0));

    let (w, h) = (((width + PAD * 2.0) * scale) as i32, ((height + PAD * 2.0) * scale) as i32);
    let pad = (PAD * scale) as i32;
    let mut x = at.0 - pad;
    let mut y = at.1 - pad;
    if x + w - pad > monitor.work_x + monitor.work_width {
        x = at.0 - w + pad;
    }
    if y + h - pad > monitor.work_y + monitor.work_height {
        y = (at.1 - h + pad).max(monitor.work_y - pad);
    }
    cx.open(
        Spec { kind: Kind::Menu, title: "Screenstop menu".into(), shape: Shape::Layered { rect: PixelRect::new(x, y, w, h), activate: true } },
        MenuView { items, on_pick: Some(Box::new(on_pick)), highlight: None, scroll: 0.0, closing: false },
    );
}

fn content_height(items: &[Item]) -> f32 {
    items.iter().map(|i| if i.separator { SEPARATOR } else { ROW }).sum::<f32>() + INNER * 2.0
}

impl MenuView {
    fn pick(&mut self, index: usize, cx: &mut Cx) {
        if self.closing || self.items.get(index).is_none_or(|i| i.disabled) {
            return;
        }
        self.closing = true;
        cx.close();
        if let Some(callback) = self.on_pick.take() {
            cx.later(move || callback(index));
        }
    }

    fn dismiss(&mut self, cx: &mut Cx) {
        if !self.closing {
            self.closing = true;
            cx.close();
        }
    }
}

impl View for MenuView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = ui.theme;
        let body = Rect::new(PAD, PAD, ui.w - PAD * 2.0, ui.h - PAD * 2.0);
        ui.shadow(body, 10.0, 14.0, 4.0, 0.28);
        ui.fill(body, 10.0, t.menu);
        ui.stroke(body, 10.0, 1.0, t.border_soft);

        let overflow = (content_height(&self.items) - body.h).max(0.0);
        self.scroll = (self.scroll - ui.input.wheel * ROW).clamp(0.0, overflow);
        let icons = self.items.iter().any(|i| i.icon.is_some());
        ui.clip(body.inset(2.0));
        let mut y = body.y + INNER - self.scroll;
        let mut picked = None;
        for (index, item) in self.items.iter().enumerate() {
            if item.separator {
                ui.hline(body.x + 10.0, y + SEPARATOR / 2.0, body.w - 20.0);
                y += SEPARATOR;
                continue;
            }
            let row = Rect::new(body.x + INNER, y, body.w - INNER * 2.0, ROW);
            y += ROW;
            if !item.disabled && ui.hovering(row) {
                self.highlight = Some(index);
                ui.hand = true;
                if ui.input.released {
                    picked = Some(index);
                }
            }
            let hot = self.highlight == Some(index) && !item.disabled;
            if hot {
                ui.fill(row, 6.0, t.accent);
            }
            let ink = if hot { WHITE } else if item.disabled { ui::alpha(t.muted, 120) } else { t.text };
            let mut x = row.x + 10.0;
            if icons {
                if let Some(icon) = item.icon {
                    ui.icon(icon, x + 7.0, row.cy(), 13.0, ink);
                }
                x += 24.0;
            } else {
                if item.checked {
                    ui.icon('\u{E73E}', x + 5.0, row.cy(), 11.0, ink);
                }
                x += 18.0;
            }
            ui.label(&item.label, x, row.cy(), 12.5, ink);
            if !item.shortcut.is_empty() {
                let faded = if hot { ui::alpha(WHITE, 200) } else { t.muted };
                ui.text_right(&item.shortcut, row.right() - 10.0, row.cy(), 11.5, faded, Face::Regular);
            }
        }
        ui.unclip();
        if let Some(index) = picked {
            self.pick(index, cx);
        }
    }

    fn key(&mut self, vk: u32, _input: &Input, cx: &mut Cx) -> bool {
        match vk {
            0x1B => self.dismiss(cx),
            0x26 | 0x28 => {
                let count = self.items.len();
                let step = if vk == 0x28 { 1 } else { count - 1 };
                let mut index = self.highlight.unwrap_or(if vk == 0x28 { count - 1 } else { 0 });
                for _ in 0..count {
                    index = (index + step) % count;
                    if !self.items[index].disabled {
                        break;
                    }
                }
                self.highlight = Some(index);
            }
            0x0D => {
                if let Some(index) = self.highlight {
                    self.pick(index, cx);
                }
            }
            _ => return false,
        }
        true
    }

    fn deactivated(&mut self, cx: &mut Cx) {
        self.dismiss(cx);
    }

    fn cursor(&self, _input: &Input) -> Option<Cursor> {
        None
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
