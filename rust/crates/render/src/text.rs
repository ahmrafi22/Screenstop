//! Segoe text and Fluent icons: outlines from ttf-parser, filled by tiny-skia,
//! with a glyph cache.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    Semibold,
    Bold,
    Mono,
    Icon,
}

struct Glyph {
    advance: f32,
    /// Bitmap origin relative to the pen position on the baseline.
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    bitmap: Vec<u8>,
}

/// Font files, read when first needed. Outlines are decoded one glyph at a
/// time, so memory stays at the size of the files actually used.
pub struct Typeface {
    faces: [OnceCell<Vec<u8>>; 5],
    fallback: [OnceCell<Option<Vec<u8>>>; 3],
    cache: RefCell<HashMap<(Face, char, u32), Rc<Glyph>>>,
}

const FILES: [&[&str]; 5] = [
    &["segoeui.ttf", "arial.ttf"],
    &["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"],
    &["segoeuib.ttf", "arialbd.ttf"],
    &["consolab.ttf", "consola.ttf", "cour.ttf"],
    &["SegoeIcons.ttf", "segmdl2.ttf", "seguisym.ttf"],
];

const FALLBACKS: [&str; 3] = ["seguisym.ttf", "msyh.ttc", "seguiemj.ttf"];

impl Typeface {
    pub fn load() -> Self {
        Self { faces: Default::default(), fallback: Default::default(), cache: RefCell::default() }
    }

    fn data(&self, face: Face) -> &[u8] {
        self.faces[face as usize]
            .get_or_init(|| FILES[face as usize].iter().find_map(|name| read(name)).expect("a Windows system font is required"))
    }

    fn glyph(&self, face: Face, ch: char, size: f32) -> Rc<Glyph> {
        let key = (face, ch, (size * 8.0).round() as u32);
        if let Some(glyph) = self.cache.borrow().get(&key) {
            return glyph.clone();
        }
        let mut data = self.data(face);
        if face != Face::Icon && !covers(data, ch) {
            for (slot, name) in self.fallback.iter().zip(FALLBACKS) {
                if let Some(other) = slot.get_or_init(|| read(name)) {
                    if covers(other, ch) {
                        data = other;
                        break;
                    }
                }
            }
        }
        let glyph = Rc::new(rasterize(data, ch, key.2 as f32 / 8.0));
        let mut cache = self.cache.borrow_mut();
        if cache.len() > 4000 {
            cache.clear();
        }
        cache.insert(key, glyph.clone());
        glyph
    }

    pub fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        text.chars().map(|ch| self.glyph(face, ch, size).advance).sum()
    }

    /// Draws with the baseline at `baseline`.
    pub fn draw_baseline(&self, pixmap: &mut Pixmap, text: &str, x: f32, baseline: f32, size: f32, color: [u8; 4], face: Face, clip: Option<&Mask>) {
        let mut cursor = x;
        for ch in text.chars() {
            let glyph = self.glyph(face, ch, size);
            let left = cursor.round() as i32 + glyph.left;
            blit(pixmap, &glyph.bitmap, glyph.width, left, baseline.round() as i32 + glyph.top, color, clip);
            cursor += glyph.advance;
        }
    }

    /// `y` is the vertical center of the line.
    pub fn draw(&self, pixmap: &mut Pixmap, text: &str, x: f32, y: f32, size: f32, color: [u8; 4], face: Face, clip: Option<&Mask>) {
        self.draw_baseline(pixmap, text, x, y + size * 0.35, size, color, face, clip);
    }

    /// Centers the glyph's ink box on `(cx, cy)`.
    pub fn draw_icon(&self, pixmap: &mut Pixmap, icon: char, cx: f32, cy: f32, size: f32, color: [u8; 4], clip: Option<&Mask>) {
        let glyph = self.glyph(Face::Icon, icon, size);
        let left = (cx - glyph.width as f32 / 2.0).round() as i32;
        let top = (cy - glyph.height as f32 / 2.0).round() as i32;
        blit(pixmap, &glyph.bitmap, glyph.width, left, top, color, clip);
    }
}

fn read(name: &str) -> Option<Vec<u8>> {
    let root = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let bytes = std::fs::read(format!(r"{root}\Fonts\{name}")).ok()?;
    ttf_parser::Face::parse(&bytes, 0).is_ok().then_some(bytes)
}

fn covers(data: &[u8], ch: char) -> bool {
    ttf_parser::Face::parse(data, 0).is_ok_and(|font| font.glyph_index(ch).is_some())
}

/// Collects a glyph outline in pixels, with y pointing down from the baseline.
struct Outline {
    path: PathBuilder,
    scale: f32,
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(x * self.scale, -y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(x * self.scale, -y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.quad_to(x1 * s, -y1 * s, x * s, -y * s);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.cubic_to(x1 * s, -y1 * s, x2 * s, -y2 * s, x * s, -y * s);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

fn rasterize(data: &[u8], ch: char, size: f32) -> Glyph {
    let mut glyph = Glyph { advance: 0.0, left: 0, top: 0, width: 0, height: 0, bitmap: Vec::new() };
    let Ok(font) = ttf_parser::Face::parse(data, 0) else { return glyph };
    let id = font.glyph_index(ch).unwrap_or(ttf_parser::GlyphId(0));
    let scale = size / font.units_per_em() as f32;
    glyph.advance = font.glyph_hor_advance(id).unwrap_or(0) as f32 * scale;
    let mut outline = Outline { path: PathBuilder::new(), scale };
    font.outline_glyph(id, &mut outline);
    let Some(path) = outline.path.finish() else { return glyph };
    let bounds = path.bounds();
    let (left, top) = (bounds.left().floor(), bounds.top().floor());
    let width = (bounds.right().ceil() - left).max(0.0) as u32;
    let height = (bounds.bottom().ceil() - top).max(0.0) as u32;
    if let Some(mut mask) = Mask::new(width, height) {
        mask.fill_path(&path, FillRule::Winding, true, Transform::from_translate(-left, -top));
        (glyph.left, glyph.top) = (left as i32, top as i32);
        (glyph.width, glyph.height) = (width as usize, height as usize);
        glyph.bitmap = mask.data().to_vec();
    }
    glyph
}

fn blit(pixmap: &mut Pixmap, bitmap: &[u8], width: usize, left: i32, top: i32, color: [u8; 4], clip: Option<&Mask>) {
    if width == 0 || color[3] == 0 {
        return;
    }
    let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
    let data = pixmap.data_mut();
    for (row, line) in bitmap.chunks_exact(width).enumerate() {
        let y = top + row as i32;
        if y < 0 || y >= ph {
            continue;
        }
        for (col, &coverage) in line.iter().enumerate() {
            let x = left + col as i32;
            if coverage == 0 || x < 0 || x >= pw {
                continue;
            }
            let index = (y * pw + x) as usize;
            let mut a = (coverage as u32 * color[3] as u32 + 127) / 255;
            if let Some(clip) = clip {
                a = (a * clip.data()[index] as u32 + 127) / 255;
            }
            let keep = 255 - a;
            let px = &mut data[index * 4..index * 4 + 4];
            for c in 0..3 {
                px[c] = ((color[c] as u32 * a + px[c] as u32 * keep + 127) / 255) as u8;
            }
            px[3] = (a + (px[3] as u32 * keep + 127) / 255).min(255) as u8;
        }
    }
}
