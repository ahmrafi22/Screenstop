//! `--self-test <dir>`: renders every screen offscreen and checks the core
//! flows, without touching the clipboard, tray, hotkeys, or user settings.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use screenstop_capture::{capture_rect, RgbaImage};
use screenstop_core::{
    Annotation, AnnotationDocument, BackgroundSettings, BackgroundStyle, Border, BorderStyle, CameraSettings, CardLayout,
    Hotkey, NormPoint, NormRect, Settings, Tool,
};
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{encode_png, from_pixmap, render_document, Face, Typeface};

use crate::app::Captured;
use crate::theme::Theme;
use crate::ui::{Input, Ui, UiState};
use crate::views::{self, editor::EditorView, library::LibraryView, preview, settings::Pane, settings::SettingsView};
use crate::win::{Cmd, Cx, View};

fn context(fonts: Rc<Typeface>, dark: bool) -> Cx {
    Cx {
        settings: Settings::default(),
        fonts,
        theme: Theme::new(dark),
        cards: CardLayout::default(),
        stack: Vec::new(),
        window: 0,
        scale: 1.0,
        cmds: VecDeque::new(),
    }
}

/// Paints until the layout settles, and returns the last frame.
fn frame(view: &mut dyn View, cx: &mut Cx, w: u32, h: u32, input: &Input) -> (Pixmap, f64) {
    let mut state = UiState::default();
    let mut pixmap = Pixmap::new(w, h).expect("pixmap");
    let mut millis = 0.0;
    for _ in 0..4 {
        pixmap.data_mut().fill(0);
        let started = Instant::now();
        let mut ui = Ui::new(&mut pixmap, cx.fonts.clone(), cx.theme, input, &mut state, 1.0);
        view.paint(&mut ui, cx);
        ui.finish();
        millis = started.elapsed().as_secs_f64() * 1000.0;
    }
    (pixmap, millis)
}

struct Report {
    text: String,
    failed: bool,
}

impl Report {
    fn line(&mut self, message: impl AsRef<str>) {
        let _ = writeln!(self.text, "{}", message.as_ref());
    }
    fn check(&mut self, name: &str, ok: bool) {
        self.failed |= !ok;
        self.line(format!("{} {name}", if ok { "ok  " } else { "FAIL" }));
    }
}

fn save(dir: &Path, name: &str, image: &RgbaImage, report: &mut Report) {
    let result = encode_png(image).and_then(|png| std::fs::write(dir.join(name), png).map_err(|e| e.to_string()));
    report.check(name, result.is_ok());
}

/// A stand-in for a screenshot: a window with text and coloured blocks.
fn sample(fonts: &Typeface) -> RgbaImage {
    let mut px = Pixmap::new(960, 600).expect("pixmap");
    px.fill(screenstop_render::tiny_skia::Color::from_rgba8(244, 245, 248, 255));
    screenstop_render::fill_rounded(&mut px, 0.0, 0.0, 960.0, 56.0, 0.0, [36, 40, 52, 255], None);
    for (i, color) in [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]].into_iter().enumerate() {
        screenstop_render::fill_rounded(&mut px, 20.0 + i as f32 * 24.0, 22.0, 13.0, 13.0, 6.5, color, None);
    }
    fonts.draw(&mut px, "Quarterly report", 40.0, 110.0, 34.0, [28, 28, 30, 255], Face::Bold, None);
    for (i, line) in ["Revenue grew eighteen percent.", "Contact: sample@example.com", "Next review on Friday morning."].iter().enumerate() {
        fonts.draw(&mut px, line, 40.0, 180.0 + i as f32 * 46.0, 24.0, [60, 60, 70, 255], Face::Regular, None);
    }
    for (i, height) in [90.0f32, 150.0, 120.0, 210.0, 180.0].into_iter().enumerate() {
        let color = [10, 132, 255, 255 - i as u8 * 30];
        screenstop_render::fill_rounded(&mut px, 520.0 + i as f32 * 76.0, 520.0 - height, 52.0, height, 8.0, color, None);
    }
    from_pixmap(&px)
}

fn annotations() -> Vec<Annotation> {
    let mut arrow = Annotation::new(Tool::Arrow);
    arrow.start = NormPoint::new(0.46, 0.22);
    arrow.end = NormPoint::new(0.6, 0.5);
    let mut ring = Annotation::new(Tool::Ellipse);
    ring.rect = NormRect::new(0.75, 0.46, 0.2, 0.42);
    let mut mark = Annotation::new(Tool::Highlight);
    mark.color = screenstop_core::Rgba::PALETTE[3];
    mark.rect = NormRect::new(0.04, 0.28, 0.36, 0.04);
    let mut hide = Annotation::new(Tool::Pixelate);
    hide.rect = NormRect::new(0.13, 0.355, 0.27, 0.055);
    let mut step = Annotation::new(Tool::NumberedCircle);
    step.number = 1;
    step.rect = NormRect::new(0.45, 0.14, 0.05, 0.08);
    vec![arrow, ring, mark, hide, step]
}

fn gradient_background() -> BackgroundSettings {
    BackgroundSettings { style: BackgroundStyle::gradient("aurora"), ..Default::default() }
}

pub fn run(out: &Path) -> i32 {
    let _ = std::fs::create_dir_all(out);
    let fonts = Rc::new(Typeface::load());
    let mut report = Report { text: String::new(), failed: false };
    let work = std::env::temp_dir().join(format!("Screenstop-rs-selftest-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&work);
    let image = sample(&fonts);

    // Rendering flows.
    let source = work.join("Screenstop_sample.png");
    let png = encode_png(&image).unwrap_or_default();
    report.check("write sample", std::fs::write(&source, &png).is_ok());
    let document = AnnotationDocument { version: 1, annotations: annotations(), background: Some(gradient_background()) };
    report.check("sidecar saves", document.save(&source).is_ok());
    let loaded = AnnotationDocument::load(&source);
    report.check("sidecar round-trips", loaded.as_ref().is_some_and(|d| d.annotations == document.annotations && d.background == document.background));
    let started = Instant::now();
    let composed = render_document(&image, &document, &fonts);
    report.line(format!("     export with background: {:.0} ms", started.elapsed().as_secs_f64() * 1000.0));
    report.check("background enlarges the canvas", composed.width > image.width && composed.height > image.height);
    save(out, "export-background.png", &composed, &mut report);

    let mut fancy = document.clone();
    if let Some(b) = &mut fancy.background {
        b.style = BackgroundStyle::gradient("cobalt");
        b.camera = CameraSettings { rotation_y_degrees: -22.0, tilt_x_degrees: 8.0, ..Default::default() };
        b.border = Border { is_enabled: true, style: BorderStyle::Glass, opacity: 0.5, ..Default::default() };
        b.watermark.is_enabled = true;
        b.watermark.text = "Screenstop".into();
        b.padding = 0.14;
    }
    let started = Instant::now();
    let tilted = render_document(&image, &fancy, &fonts);
    report.line(format!("     export with camera and watermark: {:.0} ms", started.elapsed().as_secs_f64() * 1000.0));
    save(out, "export-camera.png", &tilted, &mut report);

    let mut blurred = document.clone();
    if let Some(b) = &mut blurred.background {
        b.progressive_blur.is_enabled = true;
    }
    save(out, "export-blur.png", &render_document(&image, &blurred, &fonts), &mut report);

    // Screens, light and dark.
    for dark in [false, true] {
        let mode = if dark { "dark" } else { "light" };
        let mut cx = context(fonts.clone(), dark);
        let idle = Input { x: -1.0, y: -1.0, ..Default::default() };
        for (pane, name) in [(Pane::General, "general"), (Pane::Capture, "capture"), (Pane::Card, "overlay"), (Pane::About, "about")] {
            let mut view = SettingsView::new(pane, &cx.settings);
            let (px, _) = frame(&mut view, &mut cx, 764, 561, &idle);
            save(out, &format!("settings-{name}-{mode}.png"), &from_pixmap(&px), &mut report);
        }

        let mut library = LibraryView::new(work.clone());
        library.load_thumbnails_now();
        let (px, _) = frame(&mut library, &mut cx, 884, 601, &idle);
        save(out, &format!("library-{mode}.png"), &from_pixmap(&px), &mut report);

        match EditorView::load(source.clone()) {
            Ok(mut editor) => {
                editor.state.model.selected = Some(1);
                let (px, millis) = frame(&mut editor, &mut cx, 1164, 741, &idle);
                report.line(format!("     editor repaint ({mode}): {millis:.1} ms"));
                save(out, &format!("editor-{mode}.png"), &from_pixmap(&px), &mut report);
            }
            Err(err) => report.check(&format!("editor opens: {err}"), false),
        }
    }

    // Preview cards, overlay, and the tray menu.
    let mut cx = context(fonts.clone(), false);
    let captured = Captured { staging: source.clone(), saved: None };
    cx.stack.push(preview::Entry::new(captured, "area", &image));
    let mut cards = preview::PreviewView::default();
    cards.demonstrate(None);
    let idle = Input { x: -1.0, y: -1.0, ..Default::default() };
    let (px, _) = frame(&mut cards, &mut cx, 248, 184, &idle);
    save(out, "preview.png", &from_pixmap(&px), &mut report);
    cards.demonstrate(cx.stack.first().map(|e| e.key));
    let over = Input { x: 124.0, y: 92.0, ..Default::default() };
    let (px, _) = frame(&mut cards, &mut cx, 248, 184, &over);
    save(out, "preview-hover.png", &from_pixmap(&px), &mut report);

    let screen = screenstop_render::resize(&image, 1280, 800);
    let mut area = views::overlay::AreaView::new(screen, false);
    area.demonstrate((300, 200), (900, 560));
    let (px, millis) = frame(&mut area, &mut cx, 1280, 800, &idle);
    report.line(format!("     area overlay repaint: {millis:.1} ms"));
    save(out, "area-overlay.png", &from_pixmap(&px), &mut report);

    let items = vec![
        views::menu::Item { label: "Capture Fullscreen".into(), icon: Some('\u{E7F4}'), shortcut: Hotkey::FULLSCREEN.into(), ..Default::default() },
        views::menu::Item { label: "Capture Area".into(), icon: Some('\u{E7A8}'), shortcut: Hotkey::AREA.into(), ..Default::default() },
        views::menu::Item::separator(),
        views::menu::Item { label: "Settings\u{2026}".into(), icon: Some('\u{E713}'), ..Default::default() },
    ];
    views::menu::open(&mut cx, items, (200, 200), |_| {});
    if let Some(Cmd::Open(spec, mut view)) = cx.cmds.pop_back() {
        if let crate::win::Shape::Layered { rect, .. } = spec.shape {
            let scale = crate::win::scale_at(200, 200);
            let (w, h) = ((rect.width as f32 / scale) as u32, (rect.height as f32 / scale) as u32);
            let (px, _) = frame(view.as_mut(), &mut cx, w, h, &idle);
            save(out, "menu.png", &from_pixmap(&px), &mut report);
        }
    }

    // Services that depend on the machine.
    match capture_rect(0, 0, 64, 64) {
        Ok(shot) => report.check("screen capture", shot.width == 64 && shot.height == 64),
        Err(err) => report.check(&format!("screen capture: {err}"), false),
    }
    match crate::ocr::recognize(&image) {
        Ok(text) => report.check(&format!("text recognition ({} characters)", text.len()), text.contains("Quarterly")),
        Err(err) => report.line(format!("skip text recognition: {err}")),
    }

    let _ = std::fs::remove_dir_all(&work);
    report.line(if report.failed { "FAILED" } else { "all ok" });
    let _ = std::fs::write(out.join("self-test.txt"), &report.text);
    i32::from(report.failed)
}
