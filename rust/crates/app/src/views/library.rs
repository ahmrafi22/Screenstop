//! Everything in the screenshots folder, newest first, grouped by day.

use std::any::Any;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use screenstop_capture::{copy_image, cursor_pos};
use screenstop_core::AnnotationDocument;
use screenstop_render::tiny_skia::Pixmap;
use screenstop_render::{decode, downscale_max, encode_png, load_composited, to_pixmap, Face, Typeface};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;

use crate::shell;
use crate::ui::{self, Input, Rect, Style, Ui};
use crate::views::{hud, menu, pin};
use crate::win::{self, Cx, Kind, Shape, Spec, View, WindowId};

const PAGE: usize = 120;
const TILE_W: f32 = 196.0;
const TILE_H: f32 = 132.0;
const HEADER: f32 = 78.0;

struct Shot {
    path: PathBuf,
    name: String,
    day: String,
    time: String,
}

pub struct LibraryView {
    directory: PathBuf,
    files: Vec<Shot>,
    shown: usize,
    thumbs: HashMap<PathBuf, Rc<Pixmap>>,
    /// Bumped on reload so an older thumbnail thread stops.
    generation: Arc<AtomicU64>,
    loading: bool,
}

pub fn open(cx: &mut Cx) {
    let view = LibraryView::new(shell::export_dir(&cx.settings));
    cx.open(
        Spec {
            kind: Kind::Library,
            title: "Screenstop Screenshots".into(),
            shape: Shape::Framed { w: 884.0, h: 601.0, min_w: 464.0, min_h: 321.0 },
        },
        view,
    );
}

/// Local (year, month, day, weekday, hour, minute, day number).
fn local_time(time: SystemTime) -> (SYSTEMTIME, u64) {
    let ticks = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME::default();
    let mut parts = SYSTEMTIME::default();
    unsafe {
        let _ = FileTimeToLocalFileTime(&utc, &mut local);
        let _ = FileTimeToSystemTime(&local, &mut parts);
    }
    let ticks = (local.dwHighDateTime as u64) << 32 | local.dwLowDateTime as u64;
    (parts, ticks / 864_000_000_000)
}

fn day_label(parts: &SYSTEMTIME, day: u64, today: &(SYSTEMTIME, u64)) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    let month = MONTHS[(parts.wMonth.clamp(1, 12) - 1) as usize];
    match today.1.checked_sub(day) {
        Some(0) => "Today".into(),
        Some(1) => "Yesterday".into(),
        _ if parts.wYear == today.0.wYear => format!("{}, {} {month}", DAYS[parts.wDayOfWeek.min(6) as usize], parts.wDay),
        _ => format!("{} {month} {}", parts.wDay, parts.wYear),
    }
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

impl LibraryView {
    pub fn new(directory: PathBuf) -> Self {
        let mut view = Self {
            directory,
            files: Vec::new(),
            shown: PAGE,
            thumbs: HashMap::new(),
            generation: Arc::default(),
            loading: false,
        };
        view.scan();
        view
    }

    fn scan(&mut self) {
        let _ = std::fs::create_dir_all(&self.directory);
        let mut found: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&self.directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| is_image(&e.path()))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        let today = local_time(SystemTime::now());
        self.files = found
            .into_iter()
            .map(|(modified, path)| {
                let (parts, day) = local_time(modified);
                Shot {
                    name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    day: day_label(&parts, day, &today),
                    time: format!("{:02}:{:02}", parts.wHour, parts.wMinute),
                    path,
                }
            })
            .collect();
        self.thumbs.retain(|path, _| self.files.iter().any(|f| &f.path == path));
        self.loading = false;
    }

    pub fn refresh(&mut self, _cx: &mut Cx) {
        self.scan();
    }

    /// Decodes missing thumbnails one at a time in the background.
    fn load_thumbnails(&mut self, window: WindowId) {
        self.loading = true;
        let wanted: Vec<PathBuf> =
            self.files.iter().take(self.shown).map(|f| f.path.clone()).filter(|p| !self.thumbs.contains_key(p)).collect();
        if wanted.is_empty() {
            return;
        }
        let generation = self.generation.clone();
        let current = generation.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            for path in wanted {
                if generation.load(Ordering::SeqCst) != current {
                    return;
                }
                let Ok(image) = decode(&path) else { continue };
                let thumb = to_pixmap(&downscale_max(&image, 420));
                win::post(move |app| {
                    app.view_of::<LibraryView, _>(window, |view, _| view.thumbs.insert(path, thumb.into()));
                });
            }
        });
    }

    /// Synchronous variant for offscreen rendering.
    pub fn load_thumbnails_now(&mut self) {
        for file in self.files.iter().take(self.shown) {
            if let Ok(image) = decode(&file.path) {
                self.thumbs.insert(file.path.clone(), to_pixmap(&downscale_max(&image, 420)).into());
            }
        }
        self.loading = true;
    }

    fn delete(&mut self, path: &Path, cx: &mut Cx) {
        if shell::recycle(path) {
            let sidecar = AnnotationDocument::sidecar_path(path);
            if sidecar.is_file() {
                shell::recycle(&sidecar);
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            hud::show(cx, "Moved to Recycle Bin", &name);
        } else {
            hud::show(cx, "Could Not Delete", "The file is in use or protected.");
        }
        self.scan();
    }
}

fn copy(path: PathBuf) {
    std::thread::spawn(move || {
        let result = load_composited(&path, &Typeface::load()).and_then(|image| copy_image(&image, &encode_png(&image)?));
        win::post(move |app| match result {
            Ok(()) => hud::show(&mut app.cx, "Copied", ""),
            Err(err) => hud::show(&mut app.cx, "Copy Failed", &err),
        });
    });
}

fn pin_file(path: &Path, cx: &mut Cx) {
    match load_composited(path, &cx.fonts) {
        Ok(image) => pin::open(cx, image, None),
        Err(err) => hud::show(cx, "Pin Failed", &err),
    }
}

fn context_menu(cx: &mut Cx, path: PathBuf) {
    let window = cx.window;
    let items = vec![
        menu::Item::new("Open in Markup"),
        menu::Item::new("Copy"),
        menu::Item::new("Copy Text"),
        menu::Item::new("Pin"),
        menu::Item::new("Show in Explorer"),
        menu::Item::separator(),
        menu::Item::new("Move to Recycle Bin"),
    ];
    menu::open(cx, items, cursor_pos(), move |index| {
        win::with(|app| match index {
            0 => app.open_editor(path),
            1 => copy(path),
            2 => match load_composited(&path, &app.cx.fonts) {
                Ok(image) => app.recognize_text(image),
                Err(err) => hud::show(&mut app.cx, "Copy Text Failed", &err),
            },
            3 => pin_file(&path, &mut app.cx),
            4 => shell::reveal(&path),
            6 => {
                app.view_of::<LibraryView, _>(window, |view, cx| view.delete(&path, cx));
            }
            _ => {}
        });
    });
}

impl View for LibraryView {
    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if !self.loading {
            self.load_thumbnails(cx.window);
        }
        let t = ui.theme;
        ui.clear(t.bg);
        let (width, height) = (ui.w, ui.h);

        // Lay out first so the scroll range is known.
        let columns = (((width - 34.0) / (TILE_W + 12.0)).floor() as usize).max(1);
        let mut headings: Vec<(f32, &str)> = Vec::new();
        let mut tiles: Vec<(Rect, usize)> = Vec::new();
        let (mut y, mut column, mut day) = (0.0f32, 0usize, "");
        for (index, file) in self.files.iter().take(self.shown).enumerate() {
            if file.day != day {
                if column > 0 {
                    y += TILE_H + 12.0;
                    column = 0;
                }
                day = &file.day;
                headings.push((y + 16.0, day));
                y += 34.0;
            }
            tiles.push((Rect::new(22.0 + column as f32 * (TILE_W + 12.0), y, TILE_W + 4.0, TILE_H + 4.0), index));
            column += 1;
            if column == columns {
                column = 0;
                y += TILE_H + 12.0;
            }
        }
        if column > 0 {
            y += TILE_H + 12.0;
        }
        let more = self.files.len() > self.shown;
        let content = y + if more { 52.0 } else { 16.0 };

        let key = ui::id("library-scroll");
        let overflow = (content - (height - HEADER)).max(0.0);
        let scroll = (ui.state.scroll.get(&key).copied().unwrap_or(0.0) - ui.input.wheel * 72.0).clamp(0.0, overflow);
        ui.state.scroll.insert(key, scroll);
        let top = HEADER - scroll;

        ui.clip(Rect::new(0.0, HEADER, width, height - HEADER));
        let mut action: Option<(usize, u8)> = None;
        for (heading_y, label) in &headings {
            ui.text(label, 24.0, top + heading_y, 14.0, t.text, Face::Semibold);
        }
        for &(rect, index) in &tiles {
            let r = rect.offset(0.0, top);
            if r.bottom() < HEADER || r.y > height {
                continue;
            }
            let file = &self.files[index];
            let surface = r.inset(2.0);
            let hot = ui.hovering(r);
            ui.fill(surface, 12.0, t.panel);
            if let Some(thumb) = self.thumbs.get(&file.path) {
                ui.image_cover(thumb, surface, 12.0);
            }
            if !hot {
                continue;
            }
            ui.stroke(r.inset(1.0), 13.5, 2.0, t.accent);
            let buttons = [('\u{E8C8}', "Copy", 1u8), ('\u{E718}', "Pin", 2), ('\u{E74D}', "Move to Recycle Bin", 3)];
            let mut over_button = false;
            for (i, (glyph, tip, code)) in buttons.into_iter().enumerate() {
                let b = Rect::new(surface.right() - 6.0 - 28.0 * (3 - i) as f32 - 4.0 * (2 - i) as f32, surface.bottom() - 34.0, 28.0, 28.0);
                over_button |= ui.hovering(b);
                if ui.click(ui::id((&file.path, code)), b) {
                    action = Some((index, code));
                }
                ui.fill(b, 14.0, t.glass);
                ui.icon(glyph, b.cx(), b.cy(), 12.0, t.text);
                ui.tooltip(b, tip);
            }
            if !over_button {
                if ui.click(ui::id((&file.path, 0u8)), r) {
                    action = Some((index, 0));
                }
                ui.tooltip(r, &format!("{}  \u{00B7}  {}", file.name, file.time));
            }
            if ui.input.right {
                action = Some((index, 4));
            }
        }
        if more {
            let r = Rect::new(width / 2.0 - 55.0, top + y + 6.0, 110.0, 30.0);
            if ui.button(r, "Show More", Style::Normal) {
                self.shown += PAGE;
                self.loading = false;
            }
        }
        if self.files.is_empty() {
            let cx0 = width / 2.0;
            ui.icon('\u{E91B}', cx0, HEADER + 133.0, 46.0, t.muted);
            ui.text_center("No Screenshots Yet", Rect::new(0.0, HEADER + 168.0, width, 24.0), 18.0, t.text, Face::Semibold);
            ui.text_center("Screenshots you save appear here.", Rect::new(0.0, HEADER + 196.0, width, 18.0), 12.5, t.muted, Face::Regular);
        }
        if overflow > 0.0 {
            let view = height - HEADER;
            let thumb = (view * view / content).max(30.0);
            ui.fill(Rect::new(width - 9.0, HEADER + (view - thumb - 8.0) * scroll / overflow + 4.0, 5.0, thumb), 2.5, t.groove);
        }
        ui.unclip();

        ui.text("Screenshots", 22.0, 35.0, 26.0, t.text, Face::Bold);
        let count = if self.files.len() == 1 { "1 item".to_string() } else { format!("{} items", self.files.len()) };
        ui.label(&count, 23.0, 62.0, 12.0, t.muted);
        if ui.button(Rect::new(width - 119.0, 26.0, 97.0, 30.0), "Open Folder", Style::Normal) {
            shell::open_folder(&self.directory);
        }
        if ui.button(Rect::new(width - 195.0, 26.0, 68.0, 30.0), "Refresh", Style::Normal) {
            self.scan();
        }

        if let Some((index, code)) = action {
            let path = self.files[index].path.clone();
            match code {
                0 => {
                    if path.is_file() {
                        cx.with(move |app| app.open_editor(path));
                    } else {
                        self.scan();
                    }
                }
                1 => copy(path),
                2 => pin_file(&path, cx),
                3 => self.delete(&path, cx),
                _ => context_menu(cx, path),
            }
        }
    }

    fn key(&mut self, vk: u32, _input: &Input, cx: &mut Cx) -> bool {
        match vk {
            0x74 => self.scan(),
            0x1B => cx.close(),
            _ => return false,
        }
        true
    }

    fn settings_changed(&mut self, cx: &mut Cx) {
        let directory = shell::export_dir(&cx.settings);
        if directory != self.directory {
            self.directory = directory;
            self.scan();
        }
    }

    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}
