//! The editor's right-hand column: annotation style and background controls.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use screenstop_core::{
    app_dir, write_atomic, AnnotationPreset, AspectRatio, BackgroundSettings, BackgroundStyle, BlurEdgeMode, BlurGeometry,
    BlurMode, Border, BorderStyle, CameraSettings, Color, RectD, Rgba, ShadowStyle, StyleKind, Tool, Alignment, GRADIENTS, SOLIDS,
    SWATCHES,
};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{decode, downscale_max, to_pixmap, Face};

use crate::shell;
use crate::ui::{self, Rect, Style, Ui, WHITE};
use crate::views::editor::{EditorState, EditorView};
use crate::views::hud;
use crate::win::{self, Cx, Kind, Shape, Spec, View, WindowId};

const PACKS: [(&str, &str, &str); 2] = [
    ("uihssn", "UIHSSN", "https://static.fayazahmed.com/uihssn-wallpaper-pack.zip"),
    ("fayaz", "Fayazara", "https://static.fayazahmed.com/fayaz-wallpaper-pack.zip"),
];
const RECENT_LIMIT: usize = 24;

/// A rounded, collapsible section. Its height is remembered from the last frame
/// so the card can be painted behind the controls.
struct Section<'a, 'u> {
    ui: &'a mut Ui<'u>,
    x: f32,
    w: f32,
    y: f32,
}

impl Section<'_, '_> {
    fn card(
        &mut self,
        heights: &mut std::collections::HashMap<&'static str, f32>,
        title: &'static str,
        enabled: Option<&mut bool>,
        body: impl FnOnce(&mut Ui, f32, f32, &mut f32),
    ) -> bool {
        let ui = &mut *self.ui;
        let height = heights.get(title).copied().unwrap_or(40.0);
        let raised = ui.theme.raised;
        ui.fill(Rect::new(self.x, self.y, self.w, height), 12.0, raised);
        let mut toggled = false;
        let open = ui.section_header(self.x, self.y + 2.0, self.w, title, if enabled.is_some() { 84.0 } else { 0.0 });
        if let Some(value) = enabled {
            if let Some(next) = ui.switch(self.x + self.w - 78.0, self.y + 21.0, *value, ui::id(("section-switch", title))) {
                *value = next;
                toggled = true;
            }
        }
        let mut cursor = self.y + 40.0;
        if open {
            body(ui, self.x + 14.0, self.w - 28.0, &mut cursor);
        }
        let next = if open { cursor - self.y + 12.0 } else { 40.0 };
        if (next - height).abs() > 0.5 {
            heights.insert(title, next);
            ui.changed = true;
        }
        self.y += next + 10.0;
        toggled
    }
}

fn slider(ui: &mut Ui, x: f32, w: f32, y: &mut f32, label: &str, value: &mut f64, range: (f64, f64), shown: String) -> bool {
    let next = ui.slider_row(Rect::new(x, *y, w, 30.0), label, *value, range.0, range.1, &shown);
    *y += 32.0;
    match next {
        Some(next) => {
            *value = next;
            true
        }
        None => false,
    }
}

fn picker(ui: &mut Ui, x: f32, w: f32, y: &mut f32, label: &str, items: &[&str], selected: usize) -> Option<usize> {
    let ink = ui.theme.text;
    ui.label(label, x + 2.0, *y + 14.0, 12.0, ink);
    let picked = ui.combo(Rect::new(x + 86.0, *y, w - 86.0, 28.0), items, selected, ui::id(("inspector", label)));
    *y += 34.0;
    picked
}

fn note(ui: &mut Ui, x: f32, w: f32, y: &mut f32, text: &str) {
    let muted = ui.theme.muted;
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && ui.width(&candidate, 11.0, Face::Regular) > w {
            ui.label(&line, x, *y + 8.0, 11.0, muted);
            *y += 15.0;
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    ui.label(&line, x, *y + 8.0, 11.0, muted);
    *y += 18.0;
}

fn percent(value: f64) -> String {
    format!("{}%", (value * 100.0).round())
}

fn degrees(value: f64) -> String {
    format!("{}\u{00B0}", value.round())
}

// ── Wallpapers ───────────────────────────────────────────────────────────

fn wallpaper_root() -> PathBuf {
    app_dir().join("Wallpapers")
}

fn images_under(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "__MACOSX" {
                images_under(&path, found);
            }
        } else if !name.starts_with('.')
            && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"].iter().any(|x| e.eq_ignore_ascii_case(x))
            })
        {
            found.push(path);
        }
    }
}

fn recent_wallpapers() -> Vec<String> {
    std::fs::read_to_string(app_dir().join("recent-wallpapers.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| Path::new(p).is_file())
        .collect()
}

fn add_recent(path: &str) {
    let mut list = recent_wallpapers();
    list.retain(|p| !p.eq_ignore_ascii_case(path));
    list.insert(0, path.to_string());
    list.truncate(RECENT_LIMIT);
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = write_atomic(&app_dir().join("recent-wallpapers.json"), text.as_bytes());
    }
}

/// (menu label, path) for installed packs and recently used files.
fn wallpaper_list() -> Vec<(String, PathBuf)> {
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut list = Vec::new();
    for (id, title, _) in PACKS {
        let mut found = Vec::new();
        images_under(&wallpaper_root().join(id), &mut found);
        list.extend(found.into_iter().map(|p| (format!("{title} \u{2014} {}", stem(&p)), p)));
    }
    for recent in recent_wallpapers() {
        let path = PathBuf::from(recent);
        list.push((format!("Recent \u{2014} {}", stem(&path)), path));
    }
    list
}

fn download_packs() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    for (id, title, url) in PACKS {
        let folder = wallpaper_root().join(id);
        let mut existing = Vec::new();
        images_under(&folder, &mut existing);
        if !existing.is_empty() {
            continue;
        }
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let archive = wallpaper_root().join(format!("{id}.zip"));
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let run = |program: &str, args: &[&std::ffi::OsStr]| {
            std::process::Command::new(format!(r"{system}\System32\{program}"))
                .args(args)
                .creation_flags(NO_WINDOW)
                .status()
                .map_err(|e| e.to_string())
                .and_then(|s| if s.success() { Ok(()) } else { Err(format!("{title}: {program} failed ({s})")) })
        };
        run("curl.exe", &["-fsSL".as_ref(), "-o".as_ref(), archive.as_os_str(), url.as_ref()])?;
        let extracted = run("tar.exe", &["-xf".as_ref(), archive.as_os_str(), "-C".as_ref(), folder.as_os_str()]);
        let _ = std::fs::remove_file(&archive);
        extracted?;
    }
    Ok(())
}

fn thumbnail(state: &mut EditorState, path: &Path) -> Option<Rc<Pixmap>> {
    state
        .thumbs
        .entry(path.to_string_lossy().into_owned())
        .or_insert_with(|| decode(path).ok().map(|image| Rc::new(to_pixmap(&downscale_max(&image, 128)))))
        .clone()
}

// ── Name prompt ──────────────────────────────────────────────────────────

struct Prompt {
    label: &'static str,
    value: String,
    on_save: Option<Box<dyn FnOnce(String)>>,
    focused: bool,
}

fn prompt(cx: &mut Cx, title: &str, label: &'static str, initial: &str, on_save: impl FnOnce(String) + 'static) {
    cx.open(
        Spec { kind: Kind::Prompt, title: title.into(), shape: Shape::Framed { w: 320.0, h: 118.0, min_w: 320.0, min_h: 118.0 } },
        Prompt { label, value: initial.into(), on_save: Some(Box::new(on_save)), focused: false },
    );
}

impl View for Prompt {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = ui.theme;
        ui.clear(t.raised);
        let key = ui::id("prompt");
        if !self.focused {
            self.focused = true;
            ui.state.focus = Some(key);
        }
        let enter = ui.input.keys.contains(&0x0D);
        let escape = ui.input.keys.contains(&0x1B);
        ui.text(self.label, 18.0, 22.0, 12.0, t.text, Face::Semibold);
        let width = ui.w - 36.0;
        ui.text_field(Rect::new(18.0, 36.0, width, 30.0), &mut self.value, "", key);
        let save = ui.button(Rect::new(ui.w - 172.0, 76.0, 74.0, 30.0), "Save", Style::Accent) || enter;
        let cancel = ui.button(Rect::new(ui.w - 92.0, 76.0, 74.0, 30.0), "Cancel", Style::Normal) || escape;
        if save && !self.value.trim().is_empty() {
            if let Some(on_save) = self.on_save.take() {
                let value = self.value.trim().to_string();
                cx.close();
                cx.later(move || on_save(value));
            }
        } else if cancel {
            cx.close();
        }
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

// ── Column ───────────────────────────────────────────────────────────────

pub fn draw(ui: &mut Ui, cx: &mut Cx, state: &mut EditorState, panel: Rect, flash: &mut Option<(String, Instant)>) {
    let t = ui.theme;
    ui.fill(panel, 0.0, t.bg);
    ui.fill(Rect::new(panel.x, panel.y, 1.0, panel.h), 0.0, t.border_soft);
    let key = ui::id("inspector-scroll");
    let mut scroll = ui.state.scroll.get(&key).copied().unwrap_or(0.0);
    if panel.contains(ui.input.x, ui.input.y) {
        scroll -= ui.input.wheel * 60.0;
    }
    ui.clip(panel);
    let window = cx.window;
    let start = panel.y + 12.0 - scroll.max(0.0);
    let end = {
        let mut column = Section { ui: &mut *ui, x: panel.x + 13.0, w: panel.w - 28.0, y: start };
        annotation_cards(&mut column, cx, state, window, flash);
        background_cards(&mut column, cx, state, window);
        column.y
    };
    let content = end - start + 12.0;
    let overflow = (content - panel.h).max(0.0);
    let clamped = scroll.clamp(0.0, overflow);
    if (clamped - scroll).abs() > 0.5 {
        ui.changed = true;
    }
    ui.state.scroll.insert(key, clamped);
    if overflow > 0.0 {
        let thumb = (panel.h * panel.h / content).max(30.0);
        ui.fill(Rect::new(panel.right() - 8.0, panel.y + (panel.h - thumb - 8.0) * clamped / overflow + 4.0, 4.0, thumb), 2.0, t.groove);
    }
    ui.unclip();
}

fn on_editor(window: WindowId, work: impl FnOnce(&mut EditorView) + 'static) {
    win::with(|app| {
        app.view_of::<EditorView, _>(window, |view, _| work(view));
    });
}

fn annotation_cards(column: &mut Section, cx: &mut Cx, state: &mut EditorState, window: WindowId, flash: &mut Option<(String, Instant)>) {
    let mut heights = std::mem::take(&mut state.heights);
    column.card(&mut heights, "Markup Preset", None, |ui, x, w, y| {
        let names: Vec<&str> = state.presets.iter().map(|p| p.name.as_str()).collect();
        let mut picked = ui.combo(Rect::new(x, *y, w - 62.0, 28.0), &names, state.preset_index, ui::id("markup-preset"));
        let fixed = |name: &str| name == AnnotationPreset::CURRENT || name == AnnotationPreset::DEFAULT;
        let deletable = state.presets.get(state.preset_index).is_some_and(|p| !fixed(&p.name));
        let delete = ui.icon_button(Rect::new(x + w - 58.0, *y, 28.0, 28.0), '\u{E74D}', "Delete selected preset", deletable, false);
        let add = ui.icon_button(Rect::new(x + w - 28.0, *y, 28.0, 28.0), '\u{E710}', "Save current settings as a preset", true, false);
        *y += 30.0;
        if delete {
            state.presets.remove(state.preset_index);
            AnnotationPreset::save_all(&state.presets);
            state.presets = AnnotationPreset::load_all();
            state.preset_index = 0;
            picked = None;
        }
        if let Some(index) = picked {
            state.preset_index = index;
            if let Some(preset) = state.presets.get(index).filter(|p| p.name != AnnotationPreset::CURRENT).cloned() {
                if let Some(&color) = usize::try_from(preset.color_index).ok().and_then(|i| Rgba::PALETTE.get(i)) {
                    set_color(state, color);
                }
                if preset.stroke_width > 0.0 {
                    state.stroke = preset.stroke_width;
                }
                if preset.density > 0.0 {
                    state.density = preset.density;
                }
                if preset.tool() != Tool::Select {
                    state.pick_tool(preset.tool());
                }
            }
        }
        if add {
            prompt(cx, "Save preset", "Preset name", "My preset", move |name| {
                on_editor(window, move |view| {
                    let s = &mut view.state;
                    if s.presets.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
                        view.flash("A preset already has that name.");
                        return;
                    }
                    let preset = AnnotationPreset {
                        name: name.clone(),
                        tool: Tool::BY_VALUE.iter().position(|&t| t == s.tool).unwrap_or(1) as u8,
                        color_index: Rgba::PALETTE.iter().position(|&c| c == s.color).map_or(-1, |i| i as i32),
                        stroke_width: s.stroke,
                        density: s.density,
                    };
                    s.presets.insert(s.presets.len().saturating_sub(1).max(1), preset);
                    AnnotationPreset::save_all(&s.presets);
                    s.presets = AnnotationPreset::load_all();
                    s.preset_index = s.presets.iter().position(|p| p.name == name).unwrap_or(0);
                });
            });
        }
    });
    let _ = flash;

    let selected = state.model.selected().cloned();
    let tool = selected.as_ref().map_or(state.tool, |a| a.tool);
    if tool.supports_color() {
        column.card(&mut heights, "Style", None, |ui, x, w, y| {
            let current = selected.as_ref().map_or(state.color, |a| a.color);
            let t = ui.theme;
            let per_row = (((w + 6.0) / 29.0).floor() as usize).max(1);
            for (i, color) in Rgba::PALETTE.into_iter().enumerate() {
                let r = Rect::new(x + (i % per_row) as f32 * 29.0, *y + 1.5 + (i / per_row) as f32 * 30.0, 23.0, 23.0);
                if ui.click(ui::id(("palette", i)), r) {
                    set_color(state, color);
                }
                ui.circle(r.cx(), r.cy(), 11.5, color.to_bytes());
                let active = color == current;
                ui.ring(r.cx(), r.cy(), if active { 11.5 } else { 11.0 }, if active { 2.0 } else { 1.0 }, if active { t.accent } else { t.border });
                ui.tooltip(r, "Set annotation color");
            }
            *y += Rgba::PALETTE.len().div_ceil(per_row) as f32 * 30.0 + 8.0;
            if !tool.is_redaction() && tool != Tool::Text {
                let mut value = selected.as_ref().filter(|a| a.stroke_width > 0.0).map_or(state.stroke, |a| a.stroke_width);
                let shown = format!("{}", (value * 1000.0).round());
                if slider(ui, x, w, y, "Stroke", &mut value, (0.002, 0.02), shown) {
                    state.stroke = value;
                    edit_selected(state, |a| a.stroke_width = value);
                }
            }
        });
    }
    if tool.is_redaction() {
        column.card(&mut heights, "Smart Redaction", None, |ui, x, w, y| {
            let mode = (tool == Tool::Blur) as usize;
            if let Some(i) = ui.segmented(Rect::new(x, *y, w, 28.0), &["Pixelate", "Blur"], Some(mode), ui::id("redaction")) {
                let picked = if i == 0 { Tool::Pixelate } else { Tool::Blur };
                edit_selected(state, |a| a.tool = picked);
                state.tool = if state.model.selected.is_some() { state.tool } else { picked };
            }
            *y += 34.0;
            let mut value = selected.as_ref().filter(|a| a.density >= 0.0).map_or(state.density, |a| a.density);
            let shown = percent(value);
            if slider(ui, x, w, y, "Strength", &mut value, (0.02, 1.0), shown) {
                state.density = value;
                edit_selected(state, |a| a.density = value);
            }
        });
    }
    if tool == Tool::Text {
        column.card(&mut heights, "Text", None, |ui, x, w, y| {
            let mut value = selected.as_ref().filter(|a| a.tool == Tool::Text).map_or(state.font_size, |a| a.font_size);
            let shown = format!("{}", (value * 1000.0).round());
            if slider(ui, x, w, y, "Size", &mut value, (0.008, 0.08), shown) {
                state.font_size = value;
                edit_selected(state, |a| a.font_size = value);
            }
        });
    }
    state.heights = heights;
}

fn edit_selected(state: &mut EditorState, edit: impl FnOnce(&mut screenstop_core::Annotation)) {
    if state.model.selected.is_some() {
        state.model.begin_batch();
        if let Some(annotation) = state.model.selected_mut() {
            edit(annotation);
        }
        state.model.touch();
    }
}

fn set_color(state: &mut EditorState, color: Rgba) {
    state.color = color;
    if state.model.selected().is_some_and(|a| a.tool.supports_color()) {
        edit_selected(state, |a| a.color = color);
    }
}

const CAMERA_PRESETS: [(&str, fn(&mut CameraSettings)); 5] = [
    ("Straight on", |_| {}),
    ("Tilted", |c| {
        c.tilt_x_degrees = 12.0;
        c.rotation_y_degrees = -18.0;
    }),
    ("Perspective left", |c| {
        c.rotation_y_degrees = -28.0;
        c.tilt_x_degrees = 6.0;
    }),
    ("Perspective right", |c| {
        c.rotation_y_degrees = 28.0;
        c.tilt_x_degrees = 6.0;
    }),
    ("Overhead", |c| {
        c.tilt_x_degrees = 32.0;
        c.zoom = 0.92;
    }),
];

fn background_cards(column: &mut Section, cx: &mut Cx, state: &mut EditorState, window: WindowId) {
    let mut heights = std::mem::take(&mut state.heights);
    let original = state.background.clone().unwrap_or_default();
    let mut s = original.clone();

    column.card(&mut heights, "Background Presets", None, |ui, x, w, y| {
        let names: Vec<&str> = std::iter::once("None").chain(state.library.presets.iter().map(|p| p.name.as_str())).collect();
        let selected = state.library.presets.iter().position(|p| p.matches(&s)).map_or(0, |i| i + 1);
        if let Some(i) = ui.combo(Rect::new(x, *y, w, 28.0), &names, selected, ui::id("background-preset")) {
            s = match i.checked_sub(1).and_then(|i| state.library.presets.get(i)) {
                Some(preset) => preset.background.clone(),
                None => BackgroundSettings::default(),
            };
            s.camera.upgrade_projection();
        }
        *y += 34.0;
        if ui.button(Rect::new(x, *y, w, 26.0), "Save Preset\u{2026}", Style::Normal) {
            let settings = s.clone();
            prompt(cx, "Save Background Preset", "Preset name", "My preset", move |name| {
                on_editor(window, move |view| {
                    if !view.state.library.save_preset(&name, &settings) {
                        view.flash("A preset already has that name.");
                    }
                });
            });
        }
        *y += 30.0;
    });

    column.card(&mut heights, "Background", None, |ui, x, w, y| {
        let t = ui.theme;
        let kinds = [StyleKind::None, StyleKind::Solid, StyleKind::Gradient, StyleKind::Wallpaper];
        let current = kinds.iter().position(|&k| k == s.style.kind);
        if let Some(i) = ui.segmented(Rect::new(x, *y, w, 28.0), &["None", "Color", "Gradient", "Image"], current, ui::id("bg-kind")) {
            s.style = match kinds[i] {
                StyleKind::None => BackgroundStyle::default(),
                StyleKind::Solid => BackgroundStyle::solid(s.style.color_id.as_deref().unwrap_or(SOLIDS[0].id)),
                StyleKind::Gradient => BackgroundStyle::gradient(s.style.gradient_id.as_deref().unwrap_or(GRADIENTS[0].id)),
                StyleKind::Wallpaper => BackgroundStyle::wallpaper(s.style.wallpaper_path.as_deref().unwrap_or("")),
            };
        }
        *y += 36.0;
        match s.style.kind {
            StyleKind::None => note(ui, x, w, y, "No background. Pick Color, Gradient, or Image."),
            StyleKind::Solid => {
                let per_row = (((w + 6.0) / 30.0).floor() as usize).max(1);
                for (i, preset) in SOLIDS.iter().enumerate() {
                    let r = Rect::new(x + (i % per_row) as f32 * 30.0, *y + (i / per_row) as f32 * 30.0, 24.0, 24.0);
                    if ui.click(ui::id(("solid", i)), r) {
                        s.style = BackgroundStyle::solid(preset.id);
                    }
                    let [cr, cg, cb] = preset.rgb.map(|v| (v * 255.0) as u8);
                    ui.circle(r.cx(), r.cy(), 12.0, [cr, cg, cb, 255]);
                    let active = s.style.color_id.as_deref() == Some(preset.id);
                    ui.ring(r.cx(), r.cy(), 11.5, if active { 2.5 } else { 1.0 }, if active { t.accent } else { t.border });
                    ui.tooltip(r, preset.title);
                }
                *y += SOLIDS.len().div_ceil(per_row) as f32 * 30.0;
            }
            StyleKind::Gradient => {
                let per_row = (((w + 6.0) / 46.0).floor() as usize).max(1);
                for (i, gradient) in GRADIENTS.iter().enumerate() {
                    let r = Rect::new(x + (i % per_row) as f32 * 46.0, *y + (i / per_row) as f32 * 32.0, 40.0, 26.0);
                    if ui.click(ui::id(("gradient", i)), r) {
                        s.style = BackgroundStyle::gradient(gradient.id);
                    }
                    let colors = gradient.stops.map(|c| {
                        let [cr, cg, cb] = c.map(|v| (v * 255.0) as u8);
                        [cr, cg, cb, 255]
                    });
                    let point = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
                    ui.gradient(r, 6.0, point(gradient.start), point(gradient.end), &colors);
                    let active = s.style.gradient_id.as_deref() == Some(gradient.id);
                    ui.stroke(r, 6.0, if active { 2.5 } else { 1.0 }, if active { t.accent } else { t.border });
                    ui.tooltip(r, gradient.title);
                }
                *y += GRADIENTS.len().div_ceil(per_row) as f32 * 32.0;
            }
            StyleKind::Wallpaper => wallpaper_picker(ui, cx, state, &mut s, window, x, w, y),
        }
    });

    column.card(&mut heights, "Layout", None, |ui, x, w, y| {
        let shown = percent(s.padding);
        slider(ui, x, w, y, "Padding", &mut s.padding, (0.0, 0.4), shown);
        let shown = percent(s.corner_radius);
        slider(ui, x, w, y, "Corner radius", &mut s.corner_radius, (0.0, 0.12), shown);
        let ratios: Vec<&str> = AspectRatio::ALL.iter().map(|r| r.title()).collect();
        let current = AspectRatio::ALL.iter().position(|&r| r == s.aspect_ratio).unwrap_or(0);
        if let Some(i) = picker(ui, x, w, y, "Aspect ratio", &ratios, current) {
            s.aspect_ratio = AspectRatio::ALL[i];
        }
        let places: Vec<&str> = Alignment::ALL.iter().map(|a| a.title()).collect();
        let current = Alignment::ALL.iter().position(|&a| a == s.alignment).unwrap_or(0);
        if let Some(i) = picker(ui, x, w, y, "Position", &places, current) {
            s.alignment = Alignment::ALL[i];
        }
    });

    column.card(&mut heights, "Shadow", None, |ui, x, w, y| {
        let shown = percent(s.shadow);
        slider(ui, x, w, y, "Shadow", &mut s.shadow, (0.0, 1.0), shown);
        let styles = [ShadowStyle::Soft, ShadowStyle::Long, ShadowStyle::Glow, ShadowStyle::Crisp];
        let titles = styles.map(ShadowStyle::title);
        let current = styles.iter().position(|&v| v == s.shadow_style).unwrap_or(0);
        if let Some(i) = picker(ui, x, w, y, "Style", &titles, current) {
            s.shadow_style = styles[i];
        }
    });

    column.card(&mut heights, "Camera", None, |ui, x, w, y| {
        let mut px = x;
        for (name, apply) in CAMERA_PRESETS {
            let width = ui.width(name, 12.5, Face::Regular) + 18.0;
            if px + width > x + w {
                px = x;
                *y += 30.0;
            }
            if ui.button(Rect::new(px, *y, width, 25.0), name, Style::Normal) {
                s.camera = CameraSettings::default();
                apply(&mut s.camera);
            }
            px += width + 6.0;
        }
        *y += 30.0;
        if ui.button(Rect::new(x, *y, 100.0, 24.0), "Reset camera", Style::Ghost) {
            s.camera = CameraSettings::default();
        }
        *y += 30.0;

        let muted = ui.theme.muted;
        let group = |ui: &mut Ui, y: &mut f32, title: &str| {
            ui.text(title, x + 2.0, *y + 8.0, 11.0, muted, Face::Semibold);
            *y += 20.0;
        };
        let c = &mut s.camera;
        let mut changed = false;
        group(ui, y, "Camera angle");
        let shown = degrees(c.tilt_x_degrees);
        changed |= slider(ui, x, w, y, "Tilt X", &mut c.tilt_x_degrees, (-45.0, 45.0), shown);
        let shown = degrees(c.tilt_y_degrees);
        changed |= slider(ui, x, w, y, "Tilt Y", &mut c.tilt_y_degrees, (-45.0, 45.0), shown);
        let shown = degrees(c.roll_degrees);
        changed |= slider(ui, x, w, y, "Roll", &mut c.roll_degrees, (-45.0, 45.0), shown);
        group(ui, y, "Framing");
        let shown = degrees(c.field_of_view_degrees);
        changed |= slider(ui, x, w, y, "Field of view", &mut c.field_of_view_degrees, (18.0, 80.0), shown);
        let shown = format!("{:.2}\u{00D7}", c.zoom);
        changed |= slider(ui, x, w, y, "Zoom", &mut c.zoom, (0.4, 2.5), shown);
        let offset = |v: f64| if v.abs() < 0.005 { "0%".to_string() } else { format!("{:+}%", (v * 100.0).round()) };
        let shown = offset(c.pan_x);
        changed |= slider(ui, x, w, y, "Pan X", &mut c.pan_x, (-0.5, 0.5), shown);
        let shown = offset(c.pan_y);
        changed |= slider(ui, x, w, y, "Pan Y", &mut c.pan_y, (-0.5, 0.5), shown);
        group(ui, y, "Card rotation");
        let shown = degrees(c.rotation_x_degrees);
        changed |= slider(ui, x, w, y, "Rotate X", &mut c.rotation_x_degrees, (-60.0, 60.0), shown);
        let shown = degrees(c.rotation_y_degrees);
        changed |= slider(ui, x, w, y, "Rotate Y", &mut c.rotation_y_degrees, (-60.0, 60.0), shown);
        if changed {
            c.upgrade_projection();
        }
        note(ui, x, w, y, "Camera perspective previews live and is included when you save or export.");
    });

    let mut blur_on = s.progressive_blur.is_enabled;
    if column.card(&mut heights, "Focus Blur", Some(&mut blur_on), |ui, x, w, y| {
        let t = ui.theme;
        let b = &mut s.progressive_blur;
        let applies = (b.edge_mode == BlurEdgeMode::Bleed) as usize;
        if let Some(i) = picker(ui, x, w, y, "Applies to", &["Screenshot", "Scene"], applies) {
            b.edge_mode = if i == 0 { BlurEdgeMode::Clipped } else { BlurEdgeMode::Bleed };
        }
        let mode = (b.mode == BlurMode::Directional) as usize;
        if let Some(i) = ui.segmented(Rect::new(x, *y, w, 28.0), &["Radial", "Directional"], Some(mode), ui::id("blur-mode")) {
            b.mode = if i == 0 { BlurMode::Radial } else { BlurMode::Directional };
        }
        *y += 34.0;
        let shown = format!("{:.0}", b.strength);
        slider(ui, x, w, y, "Strength", &mut b.strength, (0.0, 48.0), shown);
        let shown = percent(b.falloff);
        slider(ui, x, w, y, "Falloff", &mut b.falloff, (0.05, 1.0), shown);
        let shown = percent(b.focus_size);
        slider(ui, x, w, y, "Focus size", &mut b.focus_size, (0.05, 1.0), shown);
        if b.mode == BlurMode::Directional {
            let shown = degrees(b.direction_degrees);
            slider(ui, x, w, y, "Direction", &mut b.direction_degrees, (-90.0, 90.0), shown);
        }
        ui.text("Focus position", x + 2.0, *y + 8.0, 11.0, t.text, Face::Semibold);
        let readout = format!("{}, {}", (b.focus_x * 100.0).round(), (b.focus_y * 100.0).round());
        ui.text_right(&readout, x + w, *y + 8.0, 11.0, t.muted, Face::Regular);
        *y += 20.0;

        let pad = Rect::new(x, *y, w, 120.0);
        let key = ui::id("focus-pad");
        if ui.input.pressed && ui.hovering(pad) {
            ui.state.active = Some(key);
            if ui.input.double {
                (b.focus_x, b.focus_y) = (0.5, 0.5);
                ui.state.active = None;
            }
        }
        if ui.state.active == Some(key) {
            if ui.input.down || ui.input.released {
                b.focus_x = (((ui.input.x - pad.x) / pad.w) as f64).clamp(0.0, 1.0);
                b.focus_y = (((ui.input.y - pad.y) / pad.h) as f64).clamp(0.0, 1.0);
                ui.changed = true;
            }
            if ui.input.released {
                ui.state.active = None;
            }
        }
        ui.fill(pad, 8.0, t.field);
        ui.stroke(pad, 8.0, 1.0, t.border_soft);
        ui.fill(Rect::new(pad.cx(), pad.y + 1.0, 1.0, pad.h - 2.0), 0.0, t.border_soft);
        ui.fill(Rect::new(pad.x + 1.0, pad.cy(), pad.w - 2.0, 1.0), 0.0, t.border_soft);
        let geometry = BlurGeometry::new(RectD::new(0.0, 0.0, pad.w as f64, pad.h as f64), b);
        let (fx, fy) = (pad.x + geometry.focus.0 as f32, pad.y + geometry.focus.1 as f32);
        if b.mode == BlurMode::Radial {
            let radius = geometry.radial_radius.max(2.0) as f32;
            let radius = radius.min(fx - pad.x).min(pad.right() - fx).min(fy - pad.y).min(pad.bottom() - fy).max(2.0);
            ui.circle(fx, fy, radius, ui::alpha(t.accent, 24));
            ui.ring(fx, fy, radius, 1.0, ui::alpha(t.accent, 120));
        } else {
            let half = geometry.half_width.max(1.5) as f32;
            let angle = (b.direction_degrees as f32).to_radians();
            let (nx, ny) = (-angle.sin() * half, angle.cos() * half);
            let (dx, dy) = (angle.cos() * 60.0, angle.sin() * 60.0);
            for side in [1.0, -1.0] {
                let (ox, oy) = (fx + nx * side, fy + ny * side);
                ui.line((ox - dx, oy - dy), (ox + dx, oy + dy), 1.0, ui::alpha(t.accent, 160));
            }
        }
        ui.circle(fx, fy, 6.2, WHITE);
        ui.circle(fx, fy, 4.6, t.accent);
        *y += 126.0;
        note(ui, x, w, y, "Drag the pad to move the sharp focal area; double-click to center it.");
    }) {
        s.progressive_blur.is_enabled = blur_on;
    }

    let mut border_on = s.border.is_enabled;
    if column.card(&mut heights, "Border", Some(&mut border_on), |ui, x, w, y| {
        let t = ui.theme;
        let style = (s.border.style == BorderStyle::Solid) as usize;
        if let Some(i) = picker(ui, x, w, y, "Style", &["Glass", "Solid"], style) {
            s.border.style = if i == 0 { BorderStyle::Glass } else { BorderStyle::Solid };
        }
        if ui.button(Rect::new(x, *y, w, 25.0), "Glassmorphism preset", Style::Normal) {
            s.border = Border {
                is_enabled: true,
                style: BorderStyle::Glass,
                color: Color { red: 1.0, green: 1.0, blue: 1.0, alpha: 1.0 },
                thickness: 0.006,
                opacity: 0.5,
            };
            s.shadow = 0.5;
        }
        *y += 31.0;
        let shown = percent(s.border.thickness);
        slider(ui, x, w, y, "Thickness", &mut s.border.thickness, (0.0, 0.06), shown);
        let shown = percent(s.border.opacity);
        slider(ui, x, w, y, "Opacity", &mut s.border.opacity, (0.0, 1.0), shown);
        let per_row = ((w / 26.0).floor() as usize).max(1);
        for (i, (_, title, color)) in SWATCHES.iter().enumerate() {
            let r = Rect::new(x + (i % per_row) as f32 * 26.0, *y + 2.0 + (i / per_row) as f32 * 26.0, 22.0, 22.0);
            if ui.click(ui::id(("border-color", i)), r) {
                s.border.color = *color;
            }
            ui.circle(r.cx(), r.cy(), 11.0, color.bytes());
            let active = s.border.color.close_to(*color);
            ui.ring(r.cx(), r.cy(), 10.5, if active { 2.5 } else { 1.0 }, if active { t.accent } else { t.border });
            ui.tooltip(r, title);
        }
        *y += SWATCHES.len().div_ceil(per_row) as f32 * 26.0 + 4.0;
    }) {
        s.border.is_enabled = border_on;
    }

    let mut mark_on = s.watermark.is_enabled;
    if column.card(&mut heights, "Watermark", Some(&mut mark_on), |ui, x, w, y| {
        let m = &mut s.watermark;
        ui.text_field(Rect::new(x, *y, w, 28.0), &mut m.text, "Add a watermark", ui::id("watermark-text"));
        *y += 34.0;
        let shown = percent(m.opacity);
        slider(ui, x, w, y, "Opacity", &mut m.opacity, (0.0, 0.75), shown);
        let shown = format!("{:.0}", m.font_size);
        slider(ui, x, w, y, "Size", &mut m.font_size, (12.0, 200.0), shown);
        let shown = format!("{:.0}", m.density);
        slider(ui, x, w, y, "Density", &mut m.density, (2.0, 12.0), shown);
        let shown = degrees(m.rotation_degrees);
        slider(ui, x, w, y, "Rotation", &mut m.rotation_degrees, (0.0, 90.0), shown);
    }) {
        s.watermark.is_enabled = mark_on;
    }

    if s != original {
        state.background = Some(s);
        state.background_revision += 1;
    }
    state.heights = heights;
}

#[allow(clippy::too_many_arguments)]
fn wallpaper_picker(
    ui: &mut Ui,
    cx: &mut Cx,
    state: &mut EditorState,
    s: &mut BackgroundSettings,
    window: WindowId,
    x: f32,
    w: f32,
    y: &mut f32,
) {
    let t = ui.theme;
    let list = state.wallpapers.get_or_insert_with(wallpaper_list).clone();
    let current = s.style.wallpaper_path.clone().unwrap_or_default();
    let names: Vec<&str> = std::iter::once("(none)").chain(list.iter().map(|(n, _)| n.as_str())).collect();
    let selected = list.iter().position(|(_, p)| p.to_string_lossy().eq_ignore_ascii_case(&current)).map_or(0, |i| i + 1);
    let mut chosen: Option<PathBuf> = None;
    if let Some(i) = ui.combo(Rect::new(x, *y, w, 28.0), &names, selected, ui::id("wallpaper")) {
        match i.checked_sub(1) {
            Some(i) => chosen = list.get(i).map(|(_, p)| p.clone()),
            None => s.style = BackgroundStyle::default(),
        }
    }
    *y += 36.0;

    let mut sources: Vec<PathBuf> = recent_wallpapers().into_iter().map(PathBuf::from).collect();
    let mut first_pack = Vec::new();
    images_under(&wallpaper_root().join(PACKS[0].0), &mut first_pack);
    for path in first_pack {
        if !sources.contains(&path) {
            sources.push(path);
        }
    }
    sources.truncate(6);
    let mut browse = false;
    if sources.is_empty() {
        note(ui, x, w, y, "No wallpapers installed yet.");
    } else {
        let per_row = (((w + 6.0) / 58.0).floor() as usize).max(1);
        for i in 0..=sources.len() {
            let r = Rect::new(x + (i % per_row) as f32 * 58.0, *y + (i / per_row) as f32 * 40.0, 52.0, 34.0);
            let Some(path) = sources.get(i) else {
                if ui.click(ui::id("wallpaper-add"), r) {
                    browse = true;
                }
                ui.fill(r, 6.0, t.panel);
                ui.stroke(r, 6.0, 1.0, if ui.hovering(r) { t.muted } else { t.border });
                ui.icon('\u{E710}', r.cx(), r.cy(), 12.0, t.muted);
                ui.tooltip(r, "Choose a wallpaper from this computer");
                continue;
            };
            if ui.click(ui::id(("wallpaper-tile", i)), r) {
                chosen = Some(path.clone());
            }
            ui.fill(r, 6.0, t.panel);
            if let Some(thumb) = thumbnail(state, path) {
                ui.image_cover(&thumb, r, 6.0);
            }
            let active = path.to_string_lossy().eq_ignore_ascii_case(&current);
            ui.stroke(r, 6.0, if active { 2.0 } else { 1.0 }, if active { t.accent } else { t.border });
        }
        *y += (sources.len() + 1).div_ceil(per_row) as f32 * 40.0;
    }

    browse |= ui.button(Rect::new(x, *y, 86.0, 26.0), "Choose\u{2026}", Style::Normal);
    let label = if state.downloading { "Downloading\u{2026}" } else { "Get Wallpapers" };
    let get = ui.button(Rect::new(x + 92.0, *y, 124.0, 26.0), label, Style::Normal);
    ui.tooltip(Rect::new(x + 92.0, *y, 124.0, 26.0), "Download the built-in wallpaper packs");
    *y += 30.0;

    if let Some(path) = chosen {
        let text = path.to_string_lossy().into_owned();
        add_recent(&text);
        s.style = BackgroundStyle::wallpaper(&text);
        state.wallpapers = None;
    }
    if browse {
        cx.later(move || {
            let Some(path) = shell::pick_image(Some(win::to_hwnd(window))) else { return };
            on_editor(window, move |view| {
                let text = path.to_string_lossy().into_owned();
                add_recent(&text);
                let mut settings = view.state.background.clone().unwrap_or_default();
                settings.style = BackgroundStyle::wallpaper(&text);
                view.state.background = Some(settings);
                view.state.background_revision += 1;
                view.state.wallpapers = None;
            });
        });
    }
    if get && !state.downloading {
        state.downloading = true;
        std::thread::spawn(move || {
            let result = download_packs();
            win::post(move |app| {
                app.view_of::<EditorView, _>(window, |view, _| {
                    view.state.downloading = false;
                    view.state.wallpapers = None;
                });
                if let Err(err) = result {
                    hud::show(&mut app.cx, "Could Not Download Wallpapers", &err);
                }
            });
        });
    }
}
