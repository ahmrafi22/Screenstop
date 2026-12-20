//! Undoable annotation list, zoom/pan math, and crop remapping.

use crate::{Annotation, NormPoint, NormRect, Tool};

const MAX_UNDO: usize = 100;

#[derive(Default)]
pub struct EditorModel {
    pub annotations: Vec<Annotation>,
    pub selected: Option<usize>,
    undo: Vec<Vec<Annotation>>,
    redo: Vec<Vec<Annotation>>,
    batch: Option<Vec<Annotation>>,
    /// Bumped on every visible change, so views know when to re-render.
    pub revision: u64,
}

impl EditorModel {
    pub fn new(annotations: Vec<Annotation>) -> Self {
        Self { annotations, ..Self::default() }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn selected(&self) -> Option<&Annotation> {
        self.selected.and_then(|i| self.annotations.get(i))
    }
    pub fn selected_mut(&mut self) -> Option<&mut Annotation> {
        self.selected.and_then(|i| self.annotations.get_mut(i))
    }

    pub fn select(&mut self, index: Option<usize>) {
        if self.selected != index {
            self.selected = index;
            self.touch();
        }
    }

    pub fn begin_batch(&mut self) {
        if self.batch.is_none() {
            self.batch = Some(self.annotations.clone());
        }
    }

    /// Records one undo step, unless nothing actually changed.
    pub fn end_batch(&mut self) {
        if let Some(before) = self.batch.take() {
            if before != self.annotations {
                self.push_undo(before);
            }
            self.touch();
        }
    }

    pub fn add(&mut self, annotation: Annotation) {
        let before = self.annotations.clone();
        self.push_undo(before);
        self.annotations.push(annotation);
        self.selected = Some(self.annotations.len() - 1);
        self.touch();
    }

    pub fn remove_selected(&mut self) {
        let Some(index) = self.selected.filter(|&i| i < self.annotations.len()) else { return };
        let before = self.annotations.clone();
        self.push_undo(before);
        self.annotations.remove(index);
        self.selected = None;
        self.touch();
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.annotations, previous));
            self.selected = None;
            self.touch();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.annotations, next));
            self.selected = None;
            self.touch();
        }
    }

    pub fn hit_test(&self, nx: f64, ny: f64, tolerance: f64) -> Option<usize> {
        self.annotations.iter().rposition(|a| a.hit_test(nx, ny, tolerance))
    }

    pub fn renumber_markers(&mut self) {
        let mut next = 1;
        for annotation in &mut self.annotations {
            if annotation.tool == Tool::NumberedCircle {
                annotation.number = next;
                next += 1;
            }
        }
        self.touch();
    }

    fn push_undo(&mut self, snapshot: Vec<Annotation>) {
        self.undo.push(snapshot);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub canvas_w: f64,
    pub canvas_h: f64,
    pub image_w: f64,
    pub image_h: f64,
    pub zoom: f64,
    pan_x: f64,
    pan_y: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self { canvas_w: 0.0, canvas_h: 0.0, image_w: 0.0, image_h: 0.0, zoom: 1.0, pan_x: 0.0, pan_y: 0.0, offset_x: 0.0, offset_y: 0.0 }
    }
}

impl Viewport {
    pub fn fit_scale(&self) -> f64 {
        if self.image_w > 0.0 && self.image_h > 0.0 {
            (self.canvas_w / self.image_w).min(self.canvas_h / self.image_h)
        } else {
            1.0
        }
    }
    pub fn display_w(&self) -> f64 {
        self.image_w * self.fit_scale() * self.zoom
    }
    pub fn display_h(&self) -> f64 {
        self.image_h * self.fit_scale() * self.zoom
    }

    pub fn recompute(&mut self) {
        if self.image_w <= 0.0 || self.image_h <= 0.0 || self.canvas_w < 4.0 || self.canvas_h < 4.0 {
            return;
        }
        let (dw, dh) = (self.display_w(), self.display_h());
        self.pan_x = clamp_pan(self.pan_x, dw, self.canvas_w);
        self.pan_y = clamp_pan(self.pan_y, dh, self.canvas_h);
        self.offset_x = (self.canvas_w - dw) / 2.0 + self.pan_x;
        self.offset_y = (self.canvas_h - dh) / 2.0 + self.pan_y;
    }

    pub fn set_zoom(&mut self, zoom: f64) {
        self.zoom_at(self.canvas_w / 2.0, self.canvas_h / 2.0, zoom);
    }

    pub fn zoom_at(&mut self, x: f64, y: f64, zoom: f64) {
        let (dw, dh) = (self.display_w(), self.display_h());
        if dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let (nx, ny) = ((x - self.offset_x) / dw, (y - self.offset_y) / dh);
        self.zoom = zoom.clamp(1.0, 8.0);
        let (dw, dh) = (self.display_w(), self.display_h());
        self.pan_x = x - nx * dw - (self.canvas_w - dw) / 2.0;
        self.pan_y = y - ny * dh - (self.canvas_h - dh) / 2.0;
        self.recompute();
    }

    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.pan_x += dx;
        self.pan_y += dy;
        self.recompute();
    }

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.recompute();
    }
}

fn clamp_pan(pan: f64, display: f64, canvas: f64) -> f64 {
    if display <= canvas {
        return 0.0;
    }
    let centered = (canvas - display) / 2.0;
    let margin = 80.0f64.min(display * 0.15);
    pan.clamp(margin - display - centered, canvas - margin - centered)
}

pub fn validate_crop(request: NormRect) -> Option<NormRect> {
    let c = request.clamp_unit();
    if c.width < 0.02 || c.height < 0.02 {
        None
    } else {
        Some(c)
    }
}

pub fn crop_annotations(annotations: &mut [Annotation], crop: NormRect) {
    let remap = |p: NormPoint| NormPoint::new((p.x - crop.x) / crop.width, (p.y - crop.y) / crop.height);
    for annotation in annotations {
        match annotation.tool {
            Tool::Arrow | Tool::Line => {
                annotation.start = remap(annotation.start);
                annotation.end = remap(annotation.end);
            }
            Tool::Freehand => {
                for point in &mut annotation.points {
                    *point = remap(*point);
                }
            }
            _ => {
                let a = remap(NormPoint::new(annotation.rect.x, annotation.rect.y));
                let b = remap(NormPoint::new(annotation.rect.right(), annotation.rect.bottom()));
                annotation.rect = NormRect::from_points(a.x, a.y, b.x, b.y).clamp_unit();
            }
        }
    }
}
