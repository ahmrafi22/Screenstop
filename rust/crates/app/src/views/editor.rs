//! Markup editor: toolbar, zoomable canvas, and inspector.

use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use screenstop_capture::{copy_image, RgbaImage};
use screenstop_core::{
    build_file_name, crop_annotations, local_stamp, validate_crop, Annotation, AnnotationDocument, AnnotationPreset,
    BackgroundLibrary, BackgroundSettings, EditorModel, ExportFormat, FrameGeometry, Layout, NormPoint, NormRect,
    Projection, RectD, Rgba, Settings, Tool, Viewport,
};
use screenstop_render::tiny_skia::{FillRule, FilterQuality, Paint, PathBuilder, Pattern, Pixmap, SpreadMode, Transform};
use screenstop_render::{
    aligned_image, card_bounds, compose, decode, draw_annotations, draw_backing, draw_content, draw_style, encode, encode_png,
    render_document, resize, rounded_path, text_rect, to_pixmap, Face, Typeface,
};

use crate::shell;
use crate::ui::{self, Input, Rect, Style, Ui, WHITE};
use crate::views::{hud, inspector, pin};
use crate::win::{self, Cursor, Cx, Kind, Shape, Spec, View};

const TOOLBAR: f32 = 59.0;
pub const PANEL: f32 = 308.0;
const SELECTION: [u8; 4] = [0x31, 0x82, 0xED, 255];
const HANDLE_FILL: [u8; 4] = [0x2A, 0x2A, 0x2C, 255];
const MARKER_DIAMETER: f64 = 0.05;
const MIN_DRAG: f32 = 3.0;
const FREEHAND_STEP: f32 = 2.0;

/// Everything the canvas and the inspector share.
pub struct EditorState {
    pub path: PathBuf,
    pub image: RgbaImage,
    pub image_revision: u64,
    pub model: EditorModel,
    pub tool: Tool,
    pub color: Rgba,
    pub stroke: f64,
    pub font_size: f64,
    pub density: f64,
    pub background: Option<BackgroundSettings>,
    pub background_revision: u64,
    pub presets: Vec<AnnotationPreset>,
    pub preset_index: usize,
    pub library: BackgroundLibrary,
    pub thumbs: HashMap<String, Option<Rc<Pixmap>>>,
    pub wallpapers: Option<Vec<(String, PathBuf)>>,
    pub downloading: bool,
    pub heights: HashMap<&'static str, f32>,
}

impl EditorState {
    pub fn pick_tool(&mut self, tool: Tool) {
        self.tool = tool;
        if tool != Tool::Select {
            self.model.select(None);
        }
    }

    pub fn document(&self) -> AnnotationDocument {
        AnnotationDocument { version: 1, annotations: self.model.annotations.clone(), background: self.background.clone() }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Drawing,
    Freehand,
    Moving,
    Resizing,
    ArrowStart,
    ArrowEnd,
    Crop,
}

/// Where the composed layer sits on screen.
#[derive(Clone, Copy)]
struct Stage {
    /// The whole layer in window DIPs.
    frame: Rect,
    /// Image rectangle inside the layer, in layer pixels.
    image: RectD,
    projection: Option<Projection>,
    layer_w: f64,
}

impl Stage {
    fn dip_per_px(&self) -> f64 {
        self.frame.w as f64 / self.layer_w.max(1.0)
    }

    fn to_norm(&self, x: f32, y: f32) -> NormPoint {
        let s = self.dip_per_px();
        let (mut px, mut py) = ((x - self.frame.x) as f64 / s, (y - self.frame.y) as f64 / s);
        if let Some(projection) = &self.projection {
            (px, py) = projection.inverse.apply(px, py);
        }
        NormPoint::new(
            ((px - self.image.x) / self.image.w.max(1.0)).clamp(0.0, 1.0),
            ((py - self.image.y) / self.image.h.max(1.0)).clamp(0.0, 1.0),
        )
    }

    fn to_screen(&self, p: NormPoint) -> (f32, f32) {
        let mut x = self.image.x + p.x * self.image.w;
        let mut y = self.image.y + p.y * self.image.h;
        if let Some(projection) = &self.projection {
            (x, y) = projection.forward.apply(x, y);
        }
        let s = self.dip_per_px();
        (self.frame.x + (x * s) as f32, self.frame.y + (y * s) as f32)
    }

    /// Window DIPs expressed as a fraction of the image width.
    fn norm_of(&self, dips: f32) -> f64 {
        dips as f64 / (self.image.w * self.dip_per_px()).max(1.0)
    }
}

struct Layer {
    key: (u64, u64, u64, u64, u32, u32, bool),
    pixmap: Pixmap,
    image: RectD,
    projection: Option<Projection>,
}

pub struct EditorView {
    pub state: EditorState,
    viewport: Viewport,
    stage: Option<Stage>,
    drag: Drag,
    draft: Option<Annotation>,
    draft_revision: u64,
    start: NormPoint,
    last: NormPoint,
    resize_origin: NormRect,
    cropping: bool,
    crop_draft: Option<NormRect>,
    pending_crop: Option<NormRect>,
    /// Anchor and current text of the label being typed.
    text: Option<(NormPoint, String)>,
    caret: usize,
    select_all: bool,
    pan_from: Option<(f32, f32)>,
    flash: Option<(String, Instant)>,
    preview: Option<(u64, Pixmap)>,
    backdrop: Option<((u64, u64, u32, u32), Pixmap)>,
    layer: Option<Layer>,
    canvas: Rect,
}

impl EditorView {
    pub fn load(path: PathBuf) -> Result<Self, String> {
        let image = decode(&path)?;
        let document = AnnotationDocument::load(&path).unwrap_or_default();
        let mut viewport = Viewport::default();
        (viewport.image_w, viewport.image_h) = (image.width as f64, image.height as f64);
        Ok(Self {
            state: EditorState {
                path,
                image,
                image_revision: 1,
                model: EditorModel::new(document.annotations),
                tool: Tool::Rectangle,
                color: Rgba::RED,
                stroke: 0.006,
                font_size: 0.03,
                density: 0.23,
                background: document.background,
                background_revision: 1,
                presets: AnnotationPreset::load_all(),
                preset_index: 0,
                library: BackgroundLibrary::load(),
                thumbs: HashMap::new(),
                wallpapers: None,
                downloading: false,
                heights: HashMap::new(),
            },
            viewport,
            stage: None,
            drag: Drag::None,
            draft: None,
            draft_revision: 0,
            start: NormPoint::default(),
            last: NormPoint::default(),
            resize_origin: NormRect::new(0.0, 0.0, 0.0, 0.0),
            cropping: false,
            crop_draft: None,
            pending_crop: None,
            text: None,
            caret: 0,
            select_all: false,
            pan_from: None,
            flash: None,
            preview: None,
            backdrop: None,
            layer: None,
            canvas: Rect::default(),
        })
    }

    pub fn flash(&mut self, message: impl Into<String>) {
        self.flash = Some((message.into(), Instant::now()));
    }

    fn commit_text(&mut self, fonts: &Typeface) {
        let Some((anchor, text)) = self.text.take() else { return };
        if text.trim().is_empty() {
            return;
        }
        let mut annotation = Annotation::new(Tool::Text);
        annotation.color = self.state.color;
        annotation.font_size = self.state.font_size;
        annotation.text = text.replace('\r', "");
        annotation.rect = text_rect(&annotation, self.state.image.width, self.state.image.height, fonts)
            .translate(anchor.x, anchor.y)
            .clamp_unit();
        self.state.model.add(annotation);
    }

    fn flattened(&mut self, fonts: &Typeface) -> RgbaImage {
        self.commit_text(fonts);
        render_document(&self.state.image, &self.state.document(), fonts)
    }

    fn copy(&mut self, fonts: &Typeface) {
        let image = self.flattened(fonts);
        match encode_png(&image).and_then(|png| copy_image(&image, &png)) {
            Ok(()) => self.flash("Copied to the clipboard"),
            Err(err) => self.flash(format!("Copy failed: {err}")),
        }
    }

    fn save(&mut self, cx: &mut Cx) {
        self.commit_text(&cx.fonts);
        match self.state.document().save(&self.state.path) {
            Ok(()) => self.flash("Edits saved \u{00B7} this window stays open so you can still export"),
            Err(err) => hud::show(cx, "Could Not Save", &err),
        }
    }

    fn export(&mut self, cx: &mut Cx) {
        let image = self.flattened(&cx.fonts);
        let owner = cx.window;
        let folder = shell::export_dir(&cx.settings);
        let quality = cx.settings.compression_quality;
        cx.later(move || {
            let name = build_file_name("screenstop-{date}-{time}", &local_stamp(), "edit", "png");
            let Some(path) = shell::save_image_as(Some(win::to_hwnd(owner)), &folder, &name) else { return };
            let jpeg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
            let format = if jpeg { ExportFormat::Jpeg } else { ExportFormat::Png };
            let result = encode(&image, format, quality).and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
            win::with(|app| {
                app.view_of::<EditorView, _>(owner, |view, _| match result {
                    Ok(()) => view.flash("Exported"),
                    Err(err) => view.flash(format!("Export failed: {err}")),
                })
            });
        });
    }

    fn apply_crop(&mut self) {
        let Some(crop) = self.pending_crop.take() else { return };
        let image = &self.state.image;
        let (w, h) = (image.width as f64, image.height as f64);
        let x = (crop.x * w).round() as u32;
        let y = (crop.y * h).round() as u32;
        let cw = ((crop.width * w).round() as u32).min(image.width - x);
        let ch = ((crop.height * h).round() as u32).min(image.height - y);
        if let Ok(cropped) = image.crop(x, y, cw, ch) {
            let mut annotations = self.state.model.annotations.clone();
            crop_annotations(&mut annotations, crop);
            self.state.model = EditorModel::new(annotations);
            self.state.image = cropped;
            self.state.image_revision += 1;
            self.viewport.image_w = cw as f64;
            self.viewport.image_h = ch as f64;
            self.viewport.reset();
        }
    }

    // ── Layer ────────────────────────────────────────────────────────────

    /// Builds (or reuses) the composed picture at the size it is shown.
    fn compose_layer(&mut self, scale: f32, settings: &Settings, fonts: &Typeface) {
        let state = &self.state;
        let (iw, ih) = (state.image.width as f64, state.image.height as f64);
        let background = state.background.as_ref().filter(|b| b.has_renderable_content());
        let (sw, sh) = match background {
            Some(b) => {
                let layout = Layout::make(iw, ih, b);
                (layout.canvas_w, layout.canvas_h)
            }
            None => (iw, ih),
        };
        self.viewport.image_w = sw;
        self.viewport.image_h = sh;
        self.viewport.recompute();
        let cap = if settings.low_resolution_editor_preview { 1920.0 } else { 4096.0 };
        let ps = (self.viewport.display_w() * scale as f64 / sw).min(cap / sw.max(sh)).min(1.0);
        let pw = (iw * ps).round().max(1.0) as u32;
        let ph = (ih * ps).round().max(1.0) as u32;

        let key = (state.model.revision, self.draft_revision, state.background_revision, state.image_revision, pw, ph, self.cropping);
        if self.layer.as_ref().is_some_and(|l| l.key == key) {
            return;
        }
        let preview_key = state.image_revision << 40 | (pw as u64) << 20 | ph as u64;
        if self.preview.as_ref().is_none_or(|(k, _)| *k != preview_key) {
            self.preview = Some((preview_key, to_pixmap(&resize(&state.image, pw, ph))));
        }
        let source = &self.preview.as_ref().expect("preview").1;
        let mut annotated = source.clone();
        let mut annotations = state.model.annotations.clone();
        annotations.extend(self.draft.clone());
        draw_annotations(&mut annotated, source, &annotations, fonts, None);

        let full = RectD::new(0.0, 0.0, pw as f64, ph as f64);
        let (pixmap, image, projection) = match background {
            None => (annotated, full, None),
            Some(background) => {
                let mut b = background.clone();
                b.watermark.font_size *= pw as f64 / iw;
                // Blur would hide what is being cropped.
                if self.cropping {
                    b.progressive_blur.is_enabled = false;
                }
                let layout = Layout::make(pw as f64, ph as f64, &b);
                let content = screenstop_render::from_pixmap(&annotated);
                let image_rect = aligned_image(&layout, &content);
                let border = b.border.pixel_thickness(pw as f64, ph as f64);
                let geometry = FrameGeometry::new(image_rect, image_rect.inset(-border, -border), &b);
                let (cw, ch) = (layout.canvas_w.ceil().max(1.0), layout.canvas_h.ceil().max(1.0));
                let canvas = RectD::new(0.0, 0.0, cw, ch);
                let projection = b
                    .camera
                    .has_effect()
                    .then(|| Projection::new(card_bounds(&b, &geometry, canvas), image_rect, cw, ch, &b.camera));
                let simple = projection.is_none() && !b.progressive_blur.is_active() && !b.watermark.is_visible();
                let pixmap = if simple {
                    // The backdrop only changes with the background, so drawing
                    // stays cheap while annotating.
                    let backdrop_key = (state.background_revision, state.image_revision, pw, ph);
                    if self.backdrop.as_ref().is_none_or(|(k, _)| *k != backdrop_key) {
                        let mut base = Pixmap::new(cw as u32, ch as u32).expect("backdrop");
                        draw_style(&mut base, &b.style, canvas, None);
                        draw_backing(&mut base, &b, &geometry, b.is_enabled(), None);
                        self.backdrop = Some((backdrop_key, base));
                    }
                    let mut pixmap = self.backdrop.as_ref().expect("backdrop").1.clone();
                    draw_content(&mut pixmap, &annotated, &geometry);
                    pixmap
                } else {
                    to_pixmap(&compose(&content, &b, fonts))
                };
                (pixmap, image_rect, projection)
            }
        };
        self.layer = Some(Layer { key, pixmap, image, projection });
    }

    fn paint_canvas(&mut self, ui: &mut Ui, cx: &Cx) {
        let t = ui.theme;
        let canvas = self.canvas;
        ui.fill(canvas, 0.0, t.canvas);
        self.viewport.canvas_w = canvas.w as f64;
        self.viewport.canvas_h = canvas.h as f64;
        self.compose_layer(ui.scale, &cx.settings, &cx.fonts);
        let Some(layer) = &self.layer else { return };
        let v = &self.viewport;
        let frame = Rect::new(canvas.x + v.offset_x as f32, canvas.y + v.offset_y as f32, v.display_w() as f32, v.display_h() as f32);
        let stage = Stage { frame, image: layer.image, projection: layer.projection, layer_w: layer.pixmap.width() as f64 };
        self.stage = Some(stage);

        // Only the visible part of the picture is rasterized.
        let s = ui.scale;
        let x0 = frame.x.max(canvas.x);
        let y0 = frame.y.max(canvas.y);
        let x1 = frame.right().min(canvas.right());
        let y1 = frame.bottom().min(canvas.bottom());
        if let Some(visible) = rounded_path(x0 * s, y0 * s, (x1 - x0) * s, (y1 - y0) * s, [0.0; 4]) {
            let zoom = frame.w * s / layer.pixmap.width() as f32;
            let exact = (zoom - 1.0).abs() < 0.002;
            let (ox, oy) = (frame.x * s, frame.y * s);
            let place = if exact {
                Transform::from_translate(ox.round(), oy.round())
            } else {
                Transform::from_row(zoom, 0.0, 0.0, zoom, ox, oy)
            };
            let quality = if exact { FilterQuality::Nearest } else { FilterQuality::Bilinear };
            let paint = Paint {
                shader: Pattern::new(layer.pixmap.as_ref(), SpreadMode::Pad, quality, 1.0, place),
                anti_alias: false,
                ..Paint::default()
            };
            ui.px.fill_path(&visible, &paint, FillRule::Winding, Transform::identity(), None);
        }

        ui.clip(canvas);
        if self.cropping || self.pending_crop.is_some() {
            self.paint_crop(ui, stage);
        } else {
            self.paint_selection(ui, stage);
        }
        ui.unclip();
    }

    fn paint_crop(&self, ui: &mut Ui, stage: Stage) {
        let crop = self.crop_draft.or(self.pending_crop).unwrap_or_else(|| NormRect::new(0.0, 0.0, 1.0, 1.0));
        let (ax, ay) = stage.to_screen(NormPoint::new(0.0, 0.0));
        let (bx, by) = stage.to_screen(NormPoint::new(1.0, 1.0));
        let (x0, y0) = stage.to_screen(NormPoint::new(crop.x, crop.y));
        let (x1, y1) = stage.to_screen(NormPoint::new(crop.right(), crop.bottom()));
        let dim = [0, 0, 0, 140];
        ui.fill(Rect::new(ax, ay, bx - ax, y0 - ay), 0.0, dim);
        ui.fill(Rect::new(ax, y1, bx - ax, by - y1), 0.0, dim);
        ui.fill(Rect::new(ax, y0, x0 - ax, y1 - y0), 0.0, dim);
        ui.fill(Rect::new(x1, y0, bx - x1, y1 - y0), 0.0, dim);
        let r = Rect::new(x0, y0, x1 - x0, y1 - y0);
        ui.stroke(r, 0.0, 2.0, SELECTION);
        for i in 1..3 {
            let f = i as f32 / 3.0;
            for (a, b) in [((r.x + r.w * f, r.y), (r.x + r.w * f, r.bottom())), ((r.x, r.y + r.h * f), (r.right(), r.y + r.h * f))] {
                let mut p = PathBuilder::new();
                p.move_to(a.0, a.1);
                p.line_to(b.0, b.1);
                if let Some(path) = p.finish() {
                    ui.stroke_path(&path, 1.0, [255, 255, 255, 70], Some(6.0));
                }
            }
        }
    }

    fn paint_selection(&self, ui: &mut Ui, stage: Stage) {
        let Some(selected) = self.state.model.selected() else { return };
        let b = selected.bounds();
        let corners = [(b.x, b.y), (b.right(), b.y), (b.right(), b.bottom()), (b.x, b.bottom())]
            .map(|(x, y)| stage.to_screen(NormPoint::new(x, y)));
        let mut p = PathBuilder::new();
        p.move_to(corners[0].0, corners[0].1);
        for c in &corners[1..] {
            p.line_to(c.0, c.1);
        }
        p.close();
        if let Some(path) = p.finish() {
            ui.stroke_path(&path, 1.5, SELECTION, Some(6.0));
        }
        let handles = if selected.tool.uses_endpoints() {
            vec![stage.to_screen(selected.start), stage.to_screen(selected.end)]
        } else {
            vec![corners[2]]
        };
        for (x, y) in handles {
            ui.circle(x, y, 4.0, HANDLE_FILL);
            ui.ring(x, y, 4.0, 1.5, SELECTION);
        }
    }

    // ── Pointer ──────────────────────────────────────────────────────────

    fn press(&mut self, x: f32, y: f32, cx: &mut Cx) {
        let Some(stage) = self.stage else { return };
        if self.text.is_some() {
            self.commit_text(&cx.fonts);
            return;
        }
        let norm = stage.to_norm(x, y);
        self.start = norm;
        self.last = norm;
        if self.cropping {
            self.crop_draft = None;
            self.drag = Drag::Crop;
            return;
        }
        let state = &mut self.state;
        match state.tool {
            Tool::Select => {
                let tolerance = stage.norm_of(12.0);
                let near = |p: NormPoint| (p.x - norm.x).abs() <= tolerance && (p.y - norm.y).abs() <= tolerance;
                if let Some(selected) = state.model.selected().cloned() {
                    let handle = if selected.tool.uses_endpoints() {
                        if near(selected.start) {
                            Some(Drag::ArrowStart)
                        } else if near(selected.end) {
                            Some(Drag::ArrowEnd)
                        } else {
                            None
                        }
                    } else {
                        near(NormPoint::new(selected.rect.right(), selected.rect.bottom())).then_some(Drag::Resizing)
                    };
                    if let Some(handle) = handle {
                        state.model.begin_batch();
                        self.resize_origin = selected.rect;
                        self.drag = handle;
                        return;
                    }
                }
                let hit = state.model.hit_test(norm.x, norm.y, stage.norm_of(6.0));
                state.model.select(hit);
                if hit.is_some() {
                    state.model.begin_batch();
                    self.drag = Drag::Moving;
                }
            }
            Tool::Text => self.drag = Drag::Drawing,
            tool => {
                let mut draft = Annotation::new(tool);
                draft.color = state.color;
                draft.stroke_width = state.stroke;
                draft.font_size = state.font_size;
                if tool.is_redaction() {
                    draft.density = state.density;
                }
                if tool == Tool::Freehand {
                    draft.points.push(norm);
                    self.drag = Drag::Freehand;
                } else {
                    if tool.uses_endpoints() {
                        draft.start = norm;
                        draft.end = norm;
                    } else {
                        draft.rect = NormRect::new(norm.x, norm.y, 0.0, 0.0);
                    }
                    self.drag = Drag::Drawing;
                }
                self.draft = Some(draft);
                self.draft_revision += 1;
            }
        }
    }

    fn drag_to(&mut self, x: f32, y: f32) {
        let Some(stage) = self.stage else { return };
        let norm = stage.to_norm(x, y);
        let (start, last) = (self.start, self.last);
        match self.drag {
            Drag::None => return,
            Drag::Crop => self.crop_draft = validate_crop(NormRect::from_points(start.x, start.y, norm.x, norm.y)),
            Drag::Drawing => {
                if let Some(draft) = &mut self.draft {
                    if draft.tool.uses_endpoints() {
                        draft.end = norm;
                    } else {
                        draft.rect = NormRect::from_points(start.x, start.y, norm.x, norm.y);
                    }
                    self.draft_revision += 1;
                }
            }
            Drag::Freehand => {
                if let Some(draft) = &mut self.draft {
                    let far = draft.points.last().is_none_or(|&p| {
                        let (a, b) = (stage.to_screen(p), stage.to_screen(norm));
                        (a.0 - b.0).hypot(a.1 - b.1) >= FREEHAND_STEP
                    });
                    if far {
                        draft.points.push(norm);
                        self.draft_revision += 1;
                    }
                }
            }
            drag => {
                let origin = self.resize_origin;
                if let Some(selected) = self.state.model.selected_mut() {
                    match drag {
                        Drag::Moving => {
                            selected.translate(norm.x - last.x, norm.y - last.y);
                            // Keep it inside the picture.
                            let b = selected.bounds();
                            let fix_x = if b.x < 0.0 { -b.x } else { (1.0 - b.right()).min(0.0) };
                            let fix_y = if b.y < 0.0 { -b.y } else { (1.0 - b.bottom()).min(0.0) };
                            selected.translate(fix_x, fix_y);
                        }
                        Drag::Resizing => {
                            selected.rect = NormRect::from_points(origin.x, origin.y, norm.x, norm.y).clamp_unit();
                        }
                        Drag::ArrowStart => selected.start = norm,
                        Drag::ArrowEnd => selected.end = norm,
                        _ => {}
                    }
                    self.state.model.touch();
                }
            }
        }
        self.last = norm;
    }

    fn release(&mut self, x: f32, y: f32) {
        let Some(stage) = self.stage else { return };
        let norm = stage.to_norm(x, y);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::None => {}
            Drag::Crop => {
                self.crop_draft = None;
                let request = NormRect::from_points(self.start.x, self.start.y, norm.x, norm.y);
                if let Some(crop) = validate_crop(request) {
                    self.pending_crop = Some(crop);
                    self.cropping = false;
                }
            }
            Drag::Drawing if self.state.tool == Tool::Text => {
                self.text = Some((norm, String::new()));
                self.caret = 0;
            }
            Drag::Drawing => {
                let Some(mut draft) = self.draft.take() else { return };
                self.draft_revision += 1;
                let min = stage.norm_of(MIN_DRAG);
                let mut click = (norm.x - self.start.x).abs() < min && (norm.y - self.start.y).abs() < min;
                if draft.tool == Tool::NumberedCircle && click {
                    let image = &self.state.image;
                    let diameter = MARKER_DIAMETER * image.width.max(image.height) as f64;
                    let (w, h) = (diameter / image.width as f64, diameter / image.height as f64);
                    draft.rect = NormRect::new(self.start.x - w / 2.0, self.start.y - h / 2.0, w, h);
                    click = false;
                }
                if click {
                    return;
                }
                if !draft.tool.uses_endpoints() {
                    draft.rect = draft.rect.clamp_unit();
                }
                let marker = draft.tool == Tool::NumberedCircle;
                self.state.model.add(draft);
                if marker {
                    self.state.model.renumber_markers();
                }
            }
            Drag::Freehand => {
                if let Some(draft) = self.draft.take() {
                    self.draft_revision += 1;
                    if draft.points.len() >= 2 {
                        self.state.model.add(draft);
                    }
                }
            }
            _ => self.state.model.end_batch(),
        }
    }

    // ── Chrome ───────────────────────────────────────────────────────────

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = ui.theme;
        let width = ui.w;
        ui.fill(Rect::new(0.0, 0.0, width, TOOLBAR), 0.0, t.raised);
        ui.hline(0.0, TOOLBAR - 1.0, width);
        let model = &self.state.model;
        let (can_undo, can_redo) = (model.can_undo(), model.can_redo());
        if ui.icon_button(Rect::new(12.0, 12.0, 34.0, 34.0), '\u{E7A7}', "Undo (Ctrl+Z)", can_undo, false) {
            self.commit_text(&cx.fonts);
            self.state.model.undo();
        }
        if ui.icon_button(Rect::new(48.0, 12.0, 34.0, 34.0), '\u{E7A6}', "Redo (Ctrl+Y)", can_redo, false) {
            self.commit_text(&cx.fonts);
            self.state.model.redo();
        }

        let save = Rect::new(width - 88.0, 13.0, 76.0, 32.0);
        let export = Rect::new(save.x - 80.0, 13.0, 72.0, 32.0);
        let first = export.x - 9.0 - 32.0 * 4.0;
        let icon = |i: usize| Rect::new(first + i as f32 * 32.0, 13.0, 32.0, 32.0);
        if ui.icon_button(icon(0), '\u{E7A8}', "Crop (drag a region, then Apply)", true, self.cropping) {
            self.commit_text(&cx.fonts);
            self.cropping = true;
            self.pending_crop = None;
            self.state.model.select(None);
        }
        if ui.icon_button(icon(1), '\u{E8C8}', "Copy image (Ctrl+C)", true, false) {
            self.copy(&cx.fonts);
        }
        if ui.icon_button(icon(2), '\u{E718}', "Pin on top of other windows", true, false) {
            let image = self.flattened(&cx.fonts);
            pin::open(cx, image, None);
        }
        if ui.icon_button(icon(3), '\u{E8D2}', "Copy the text in this image", true, false) {
            let image = self.flattened(&cx.fonts);
            cx.with(move |app| app.recognize_text(image));
        }
        if ui.button(export, "Export\u{2026}", Style::Normal) {
            self.export(cx);
        }
        let saved = ui.button(save, "     Save", Style::Accent);
        ui.icon('\u{E74E}', save.x + 22.0, save.cy(), 13.0, WHITE);
        ui.tooltip(save, "Save edits and keep editing (Ctrl+S). Use Export\u{2026} to write a PNG.");
        if saved {
            self.save(cx);
        }

        let capsule_w = Tool::DRAW.len() as f32 * 34.0 + 8.0;
        let space = (90.0, first - 8.0);
        let capsule = Rect::new(
            ((space.0 + space.1 - capsule_w) / 2.0).max(space.0).round(),
            9.0,
            capsule_w,
            40.0,
        );
        ui.fill(capsule, 20.0, t.panel);
        for (i, tool) in Tool::DRAW.into_iter().enumerate() {
            let r = Rect::new(capsule.x + 5.0 + i as f32 * 34.0, capsule.y + 4.0, 32.0, 32.0);
            let on = self.state.tool == tool && !self.cropping;
            if ui.click(ui::id(("tool", i)), r) {
                self.pick(tool, &cx.fonts);
            }
            if on {
                ui.fill(r, 16.0, t.accent);
            } else if ui.hovering(r) {
                ui.fill(r, 16.0, t.panel_hover);
            }
            let ground = if on { t.accent } else { t.raised };
            tool_icon(ui, tool, r.cx(), r.cy(), if on { WHITE } else { t.text }, ground);
            ui.tooltip(r, &format!("{} ({})", tool.title(), tool.key()));
        }
    }

    fn pick(&mut self, tool: Tool, fonts: &Typeface) {
        self.commit_text(fonts);
        self.cropping = false;
        self.pending_crop = None;
        self.crop_draft = None;
        self.draft = None;
        self.drag = Drag::None;
        self.state.pick_tool(tool);
        self.flash = None;
        self.draft_revision += 1;
    }

    /// Floating controls over the canvas. Returns their rectangles so presses
    /// on them do not start drawing.
    fn floating(&mut self, ui: &mut Ui, cx: &mut Cx) -> Vec<Rect> {
        let t = ui.theme;
        let canvas = self.canvas;
        let mut blocked = Vec::new();

        let hint = match &self.flash {
            Some((message, at)) if at.elapsed().as_secs() < 3 => message.clone(),
            _ if self.cropping => "Drag over the area to keep \u{00B7} Esc cancels".into(),
            _ => self.state.tool.hint().to_string(),
        };
        let w = ui.width(&hint, 11.0, Face::Regular) + 24.0;
        let chip = Rect::new(canvas.x + 14.0, canvas.bottom() - 40.0, w, 26.0);
        ui.fill(chip, 13.0, [28, 28, 30, 200]);
        ui.text_center(&hint, chip, 11.0, WHITE, Face::Regular);

        let zoom = Rect::new(canvas.right() - 174.0, canvas.bottom() - 50.0, 160.0, 38.0);
        blocked.push(zoom);
        ui.fill(zoom, 19.0, t.glass);
        if ui.icon_button(Rect::new(zoom.x + 4.0, zoom.y + 4.0, 30.0, 30.0), '\u{E738}', "Zoom out (Ctrl+\u{2212} or wheel)", true, false) {
            self.viewport.set_zoom(self.viewport.zoom / 1.25);
        }
        let percent = format!("{}%", (self.viewport.zoom * 100.0).round());
        ui.text_center(&percent, Rect::new(zoom.x + 36.0, zoom.y, 48.0, 38.0), 12.0, t.text, Face::Regular);
        if ui.icon_button(Rect::new(zoom.x + 86.0, zoom.y + 4.0, 30.0, 30.0), '\u{E710}', "Zoom in (Ctrl++ or wheel)", true, false) {
            self.viewport.set_zoom(self.viewport.zoom * 1.25);
        }
        let fit = Rect::new(zoom.x + 119.0, zoom.y + 6.0, 36.0, 26.0);
        if ui.button(fit, "Fit", Style::Ghost) {
            self.viewport.reset();
        }
        ui.tooltip(fit, "Fit to window (Ctrl+0)");

        if self.cropping || self.pending_crop.is_some() {
            let label = match self.pending_crop {
                Some(c) => format!(
                    "Crop to {} \u{00D7} {} px?",
                    (c.width * self.state.image.width as f64).round(),
                    (c.height * self.state.image.height as f64).round()
                ),
                None => "Drag over the area to keep".into(),
            };
            let text = ui.width(&label, 12.0, Face::Regular);
            let bar = Rect::new(canvas.cx() - (text + 180.0) / 2.0, canvas.bottom() - 96.0, text + 180.0, 38.0);
            blocked.push(bar);
            ui.shadow(bar, 19.0, 10.0, 3.0, 0.2);
            ui.fill(bar, 19.0, t.glass);
            ui.label(&label, bar.x + 16.0, bar.cy(), 12.0, t.text);
            if ui.button(Rect::new(bar.right() - 150.0, bar.y + 5.0, 70.0, 28.0), "Apply", Style::Accent) {
                self.apply_crop();
            }
            if ui.button(Rect::new(bar.right() - 74.0, bar.y + 5.0, 68.0, 28.0), "Cancel", Style::Normal) {
                self.cropping = false;
                self.pending_crop = None;
            }
        }

        if let (Some((anchor, _)), Some(stage)) = (&self.text, self.stage) {
            let (x, y) = stage.to_screen(*anchor);
            ui.state.focus = Some(ui::id("canvas-text"));
            let enter = ui.input.keys.contains(&0x0D) && !ui.input.shift;
            let escape = ui.input.keys.contains(&0x1B);
            let (_, value) = self.text.as_mut().expect("text session");
            if !enter && !escape {
                ui::edit_text(value, &mut self.caret, &mut self.select_all, ui.input, true);
            }
            let lines: Vec<String> = value.split('\n').map(str::to_string).collect();
            let widest = lines.iter().map(|l| ui.width(l, 14.0, Face::Regular)).fold(0.0, f32::max);
            let boxed = Rect::new(
                x.min(canvas.right() - 130.0),
                y.min(canvas.bottom() - 30.0 - lines.len() as f32 * 18.0),
                (widest + 20.0).clamp(120.0, 420.0),
                10.0 + lines.len() as f32 * 18.0,
            );
            blocked.push(boxed);
            ui.fill(boxed, 6.0, t.glass);
            ui.stroke(boxed, 6.0, 1.5, t.accent);
            let mut remaining = self.caret;
            for (i, line) in lines.iter().enumerate() {
                let cy = boxed.y + 14.0 + i as f32 * 18.0;
                ui.label(line, boxed.x + 8.0, cy, 14.0, t.text);
                let len = line.chars().count();
                if remaining <= len {
                    let before: String = line.chars().take(remaining).collect();
                    let caret_x = boxed.x + 8.0 + ui.width(&before, 14.0, Face::Regular);
                    ui.fill(Rect::new(caret_x, cy - 8.0, 1.5, 16.0), 0.0, t.accent);
                    remaining = usize::MAX;
                } else if remaining != usize::MAX {
                    remaining -= len + 1;
                }
            }
            if enter {
                self.commit_text(&cx.fonts);
            } else if escape {
                self.text = None;
            }
            if self.text.is_none() {
                ui.state.focus = None;
                ui.changed = true;
            }
        }
        blocked
    }
}

/// Toolbar glyphs on a 16x16 grid, the same outlines the C# app draws.
fn tool_icon(ui: &mut Ui, tool: Tool, x: f32, y: f32, ink: [u8; 4], ground: [u8; 4]) {
    let (ox, oy) = (x - 8.0, y - 8.0);
    let polygon = |points: &[(f32, f32)], close: bool| {
        let mut p = PathBuilder::new();
        p.move_to(ox + points[0].0, oy + points[0].1);
        for q in &points[1..] {
            p.line_to(ox + q.0, oy + q.1);
        }
        if close {
            p.close();
        }
        p.finish()
    };
    let stroke = |ui: &mut Ui, points: &[(f32, f32)], close: bool| {
        if let Some(path) = polygon(points, close) {
            ui.stroke_path(&path, 1.6, ink, None);
        }
    };
    match tool {
        Tool::Select => {
            let arrow = [(4.0, 1.2), (4.0, 12.6), (6.9, 10.1), (8.7, 14.2), (10.6, 13.3), (8.8, 9.3), (12.2, 9.1)];
            if let Some(p) = polygon(&arrow, true) {
                ui.path(&p, ink);
            }
        }
        Tool::Rectangle => stroke(ui, &[(2.0, 3.5), (14.0, 3.5), (14.0, 12.5), (2.0, 12.5)], true),
        Tool::FilledRectangle => ui.fill(Rect::new(ox + 2.0, oy + 3.5, 12.0, 9.0), 0.0, ink),
        Tool::Ellipse => {
            let oval = screenstop_render::tiny_skia::Rect::from_xywh(ox + 1.75, oy + 3.25, 12.5, 9.5).and_then(PathBuilder::from_oval);
            if let Some(p) = oval {
                ui.stroke_path(&p, 1.6, ink, None);
            }
        }
        Tool::Line => stroke(ui, &[(2.5, 13.5), (13.5, 2.5)], false),
        Tool::Arrow => {
            stroke(ui, &[(2.5, 13.5), (13.0, 3.0)], false);
            stroke(ui, &[(6.5, 2.5), (13.5, 2.5), (13.5, 9.5)], false);
        }
        Tool::Freehand => {
            let mut p = PathBuilder::new();
            p.move_to(ox + 1.5, oy + 10.5);
            p.cubic_to(ox + 4.0, oy + 2.0, ox + 7.0, oy + 5.0, ox + 8.0, oy + 9.0);
            p.cubic_to(ox + 9.0, oy + 13.0, ox + 12.0, oy + 12.0, ox + 14.5, oy + 5.0);
            if let Some(p) = p.finish() {
                ui.stroke_path(&p, 1.6, ink, None);
            }
        }
        Tool::NumberedCircle => {
            ui.circle(x, y - 1.0, 6.5, ink);
            ui.text_center("1", Rect::new(x - 6.5, y - 7.5, 13.0, 13.0), 8.5, ground, Face::Bold);
        }
        Tool::Text => {
            let outline = [
                (6.9, 2.8), (9.1, 2.8), (13.2, 13.2), (11.1, 13.2), (10.2, 10.7), (5.8, 10.7), (4.9, 13.2), (2.8, 13.2),
            ];
            if let Some(p) = polygon(&outline, true) {
                ui.path(&p, ink);
            }
            if let Some(p) = polygon(&[(9.55, 8.9), (8.0, 4.7), (6.45, 8.9)], true) {
                ui.path(&p, ground);
            }
        }
        Tool::Highlight => {
            stroke(ui, &[(5.5, 3.0), (2.0, 3.0), (2.0, 13.0), (5.5, 13.0)], false);
            stroke(ui, &[(10.5, 3.0), (14.0, 3.0), (14.0, 13.0), (10.5, 13.0)], false);
            ui.fill(Rect::new(ox + 4.5, oy + 6.5, 7.0, 3.0), 0.0, ink);
        }
        Tool::Pixelate => {
            for row in [3.0, 8.0, 13.0] {
                for col in [3.0, 8.0, 13.0] {
                    ui.circle(ox + col, oy + row, 1.2, ink);
                }
            }
        }
        Tool::Blur => {
            let mut p = PathBuilder::new();
            p.move_to(ox + 8.0, oy + 1.6);
            p.cubic_to(ox + 8.0, oy + 1.6, ox + 12.8, oy + 7.2, ox + 12.8, oy + 10.4);
            p.cubic_to(ox + 12.8, oy + 13.1, ox + 10.65, oy + 15.0, ox + 8.0, oy + 15.0);
            p.cubic_to(ox + 5.35, oy + 15.0, ox + 3.2, oy + 13.1, ox + 3.2, oy + 10.4);
            p.cubic_to(ox + 3.2, oy + 7.2, ox + 8.0, oy + 1.6, ox + 8.0, oy + 1.6);
            p.close();
            if let Some(p) = p.finish() {
                ui.path(&p, ink);
            }
        }
    }
}

pub fn open(cx: &mut Cx, path: PathBuf) {
    match EditorView::load(path.clone()) {
        Ok(view) => cx.open(
            Spec {
                kind: Kind::Editor(path),
                title: "Screenstop Markup".into(),
                shape: Shape::Framed { w: 1164.0, h: 741.0, min_w: 944.0, min_h: 481.0 },
            },
            view,
        ),
        Err(err) => hud::show(cx, "Could Not Open Image", &err),
    }
}

impl View for EditorView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let (width, height) = (ui.w, ui.h);
        self.canvas = Rect::new(0.0, TOOLBAR, (width - PANEL).max(1.0), (height - TOOLBAR).max(1.0));
        let before = (self.state.model.revision, self.state.background_revision, self.viewport.zoom);
        let (pressed, released) = (ui.input.pressed, ui.input.released);
        let (x, y) = (ui.input.x, ui.input.y);

        if ui.input.wheel != 0.0 && self.canvas.contains(x, y) {
            let factor = if ui.input.wheel > 0.0 { 1.2 } else { 1.0 / 1.2 };
            let v = &mut self.viewport;
            v.zoom_at((x - self.canvas.x) as f64, (y - self.canvas.y) as f64, v.zoom * factor);
        }
        if ui.input.middle_down {
            self.pan_from.get_or_insert((x, y));
        } else {
            self.pan_from = None;
        }

        self.paint_canvas(ui, cx);
        let blocked = self.floating(ui, cx);
        self.toolbar(ui, cx);
        inspector::draw(ui, cx, &mut self.state, Rect::new(width - PANEL, TOOLBAR, PANEL, height - TOOLBAR), &mut self.flash);

        // Widgets above had first claim on the press.
        if pressed && ui.state.active.is_none() && self.canvas.contains(x, y) && !blocked.iter().any(|r| r.contains(x, y)) {
            self.press(x, y, cx);
            ui.changed = true;
        }
        if released && self.drag != Drag::None {
            self.release(x, y);
            ui.changed = true;
        }
        // Slider edits of a selected annotation become one undo step.
        if !ui.input.down && self.drag == Drag::None {
            self.state.model.end_batch();
        }
        if before != (self.state.model.revision, self.state.background_revision, self.viewport.zoom) {
            ui.changed = true;
        }
    }

    fn pointer_moved(&mut self, input: &Input, _cx: &mut Cx) {
        if let (Some((px, py)), true) = (self.pan_from, input.middle_down) {
            self.viewport.pan_by((input.x - px) as f64, (input.y - py) as f64);
            self.pan_from = Some((input.x, input.y));
        }
        if input.down {
            self.drag_to(input.x, input.y);
        }
    }

    fn key(&mut self, vk: u32, input: &Input, cx: &mut Cx) -> bool {
        if input.ctrl && !input.alt {
            match vk {
                0x43 => self.copy(&cx.fonts),
                0x53 => self.save(cx),
                0x5A if input.shift => self.state.model.redo(),
                0x5A => self.state.model.undo(),
                0x59 => self.state.model.redo(),
                0xBB | 0x6B => self.viewport.set_zoom(self.viewport.zoom * 1.25),
                0xBD | 0x6D => self.viewport.set_zoom(self.viewport.zoom / 1.25),
                0x30 | 0x60 => self.viewport.reset(),
                _ => return false,
            }
            return true;
        }
        match vk {
            0x2E | 0x08 => self.state.model.remove_selected(),
            0x1B => {
                if self.cropping || self.pending_crop.is_some() {
                    self.cropping = false;
                    self.pending_crop = None;
                    self.crop_draft = None;
                } else {
                    self.draft = None;
                    self.drag = Drag::None;
                    self.draft_revision += 1;
                    self.state.model.select(None);
                }
            }
            0x0D if self.pending_crop.is_some() => self.apply_crop(),
            _ => {
                let tool = char::from_u32(vk).filter(char::is_ascii_alphanumeric).and_then(Tool::from_key);
                match tool {
                    Some(tool) => self.pick(tool, &cx.fonts),
                    None => return false,
                }
            }
        }
        true
    }

    fn interval(&self) -> u32 {
        if self.flash.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs() < 3) || self.state.downloading {
            250
        } else {
            0
        }
    }

    fn tick(&mut self, _cx: &mut Cx) -> bool {
        true
    }

    fn cursor(&self, input: &Input) -> Option<Cursor> {
        if !self.canvas.contains(input.x, input.y) {
            return None;
        }
        Some(if self.pan_from.is_some() {
            Cursor::Move
        } else if self.cropping {
            Cursor::Cross
        } else {
            match self.state.tool {
                Tool::Select => Cursor::Arrow,
                Tool::Text => Cursor::Text,
                _ => Cursor::Cross,
            }
        })
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
