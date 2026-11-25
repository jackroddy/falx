//! The window: a column of pages that follows the file on disk, or the
//! source an editor sends.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Color32, Key, Modifiers, Pos2, Sense, TextureHandle, TextureOptions, Vec2,
    ViewportCommand, vec2,
};
use falx::layout;

use crate::link::{Incoming, Link, Outgoing};
use crate::load::{Failure, Loaded, read};
use crate::loader::{Done, Job, Loader};
use crate::rasters::{Rasters, Slot, scale_is_stale};
use crate::timing;

const DISK_CHECK: Duration = Duration::from_millis(500);

/// How many threads draw pages.
const RASTER_THREADS: usize = 3;

/// A frame that takes longer than this is reported when timing is on.
const SLOW_FRAME: Duration = Duration::from_millis(8);

/// How many pages beyond those near the view keep their textures, so a
/// short scroll back finds them drawn.
const KEEP: usize = 2;

/// How long the zoom must hold still before the pages are drawn again.
const ZOOM_SETTLE: Duration = Duration::from_millis(150);

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;

/// The step of Ctrl+= and Ctrl+-.
const ZOOM_STEP: f32 = 1.25;

/// Points between the pages, and between the pages and the window edge.
const GAP: f32 = 12.0;

/// The width of a page in the sidebar, in screen points.
const THUMB: f32 = 120.0;

const GREY: Color32 = Color32::from_gray(0x60);

/// The outline of the sidebar's page that fills most of the view.
const CURRENT: Color32 = Color32::from_rgb(0x30, 0x80, 0xd0);
const RED: Color32 = Color32::from_rgb(0xb0, 0x20, 0x20);

/// The rectangle over the source under the editor's cursor.
const CURSOR: Color32 = Color32::from_rgba_premultiplied(0x60, 0x48, 0x00, 0x60);

pub struct App {
    /// The file the source belongs to. Images are read from its folder.
    file: Option<PathBuf>,

    /// The editor that sends the source, when falx-gui runs with
    /// `--stdio`. falx-gui then watches no file.
    link: Option<Link>,

    /// The text of the last load, good or not.
    source: String,

    /// The editor's cursor, as a byte offset into `source`.
    cursor: Option<usize>,

    /// The page and the bounds of what the cursor is in.
    highlight: Option<(usize, layout::Rect)>,

    /// The line a click on the render found, when there is no editor.
    notice: Option<String>,

    /// The modification time of `file` when it was last read.
    seen: Option<SystemTime>,
    last_check: Instant,

    /// The thread that loads documents, and the `id` of the last job
    /// sent to it.
    loader: Loader,
    submitted: u64,

    /// Loads with an `id` below this belong to a file that was closed.
    accepted_from: u64,

    /// The threads that draw pages.
    rasters: Rasters,

    /// The last document that loaded, and the textures drawn from it.
    loaded: Option<Arc<Loaded>>,
    /// One slot for each page: the page drawn near the view, and `None`
    /// for a page too far from it to keep.
    textures: Vec<Option<Drawn>>,

    /// The last failed load, cleared by a good one.
    error: Option<Failure>,

    /// Points on screen to each page point, or `None` to fit the width.
    zoom: Option<f32>,

    /// The zoom the last frame drew the pages at.
    shown_zoom: f32,

    /// The scale last asked for, and when it first was.
    wanted_scale: f32,
    wanted_since: Instant,

    title: String,

    /// Whether the close dialog is open.
    closing: bool,

    /// Where the pages' scroll area was in the last frame.
    view: Option<View>,

    /// The scroll offset the next frame starts from, set when the zoom
    /// changes so the same part of the page stays in view.
    scroll_to: Option<Vec2>,

    /// Whether the sidebar of small pages shows.
    sidebar: bool,

    /// One slot for each page of the sidebar, `None` until it is drawn.
    thumbs: Vec<Option<Drawn>>,
}

/// A page drawn into a texture, and the pixels to each page point it was
/// drawn at.
struct Drawn {
    texture: TextureHandle,
    scale: f32,

    /// Whether the page still draws as the texture does. After a load
    /// changes the page the texture stays on screen until a new one
    /// replaces it.
    current: bool,
}

/// A scroll area's offset, and the screen rectangle it shows.
#[derive(Clone, Copy, Debug)]
struct View {
    offset: Vec2,
    rect: egui::Rect,
}

impl App {
    pub fn new(ctx: egui::Context, file: Option<PathBuf>, link: Option<Link>) -> App {
        let mut app = App {
            file: None,
            link,
            source: String::new(),
            cursor: None,
            highlight: None,
            notice: None,
            seen: None,
            last_check: Instant::now(),
            loader: Loader::start(ctx.clone()),
            submitted: 0,
            accepted_from: 1,
            rasters: Rasters::start(ctx, RASTER_THREADS),
            loaded: None,
            textures: Vec::new(),
            error: None,
            zoom: None,
            shown_zoom: 1.0,
            wanted_scale: 0.0,
            wanted_since: Instant::now(),
            title: String::new(),
            closing: false,
            view: None,
            scroll_to: None,
            sidebar: false,
            thumbs: Vec::new(),
        };
        match file {
            _ if app.link.is_some() => {}
            Some(file) => app.open(file),
            None => app.choose(),
        }
        app
    }

    fn choose(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter("falx document", &["falx", "tex"]);
        if let Some(file) = dialog.pick_file() {
            self.open(file);
        }
    }

    fn open(&mut self, file: PathBuf) {
        self.file = Some(file);
        self.loaded = None;
        self.accepted_from = self.submitted + 1;
        self.textures.clear();
        self.thumbs.clear();
        self.rasters.begin();
        self.reload();
    }

    fn reload(&mut self) {
        let Some(file) = &self.file else { return };
        self.seen = modified(file);
        match read(file) {
            Ok(source) => self.submit(source),
            Err(failure) => self.error = Some(failure),
        }
    }

    /// Send `source` to the loader. The pages change when its result
    /// arrives.
    fn submit(&mut self, source: String) {
        let dir = self.file.as_deref().and_then(Path::parent);
        self.submitted += 1;
        self.loader.submit(Job {
            id: self.submitted,
            source,
            dir: dir.unwrap_or(Path::new("")).to_path_buf(),
        });
    }

    /// Show the loads that finished, oldest first, and answer the editor
    /// for the newest source it sent.
    fn receive_loads(&mut self) {
        for done in self.loader.finished() {
            if done.id < self.accepted_from {
                continue;
            }
            let newest = done.id == self.submitted;
            self.apply(done);
            if newest && let Some(link) = &self.link {
                let reply = match &self.error {
                    Some(e) => Outgoing::Error {
                        offset: e.offset,
                        message: e.message.clone(),
                    },
                    None => Outgoing::Ok,
                };
                link.send(&reply);
            }
        }
    }

    /// Show a loaded document, or keep the last pages and note the error.
    fn apply(&mut self, done: Done) {
        match done.outcome {
            Ok(loaded) => {
                self.adopt(Arc::new(loaded));
                self.error = None;
                self.notice = None;
            }
            Err(failure) => self.error = Some(failure),
        }
        self.source = done.source;
        self.locate_cursor();
    }

    /// Make `new` the document. A page that draws as the page at its
    /// index did keeps its textures, and the others keep theirs on
    /// screen until they are drawn again.
    fn adopt(&mut self, new: Arc<Loaded>) {
        let old = self.loaded.replace(new.clone());
        let unchanged = |k| old.as_ref().is_some_and(|old| page_unchanged(old, &new, k));
        for slots in [&mut self.textures, &mut self.thumbs] {
            slots.resize_with(new.pages.len(), || None);
            for (k, slot) in slots.iter_mut().enumerate() {
                if let Some(drawn) = slot
                    && !unchanged(k)
                {
                    drawn.current = false;
                }
            }
        }
        self.rasters.begin();
    }

    /// Turn the pages the threads finished drawing into textures.
    fn upload(&mut self, ctx: &egui::Context) {
        for drawing in self.rasters.finished() {
            let (slots, k, name) = match drawing.slot {
                Slot::Page(k) => (&mut self.textures, k, format!("page-{k}")),
                Slot::Thumb(k) => (&mut self.thumbs, k, format!("thumb-{k}")),
            };
            if let Some(entry) = slots.get_mut(k) {
                let texture = ctx.load_texture(name, drawing.image, TextureOptions::LINEAR);
                *entry = Some(Drawn {
                    texture,
                    scale: drawing.scale,
                    current: true,
                });
            }
        }
    }

    fn locate_cursor(&mut self) {
        self.highlight = match (&self.loaded, self.cursor) {
            (Some(loaded), Some(cursor)) => layout::place_of(&loaded.pages, cursor),
            _ => None,
        };
    }

    /// Take what the editor sent. The reply says whether the newest
    /// source has an error, and goes out when its load finishes. False
    /// once the editor has gone.
    fn talk(&mut self) -> bool {
        let Some(link) = &self.link else { return true };
        let mut newest = None;
        let mut open = true;
        for message in link.received() {
            match message {
                Some(Incoming::Text { text, path }) => newest = Some((text, path)),
                Some(Incoming::Cursor { offset }) => self.cursor = Some(offset),
                None => open = false,
            }
        }
        // only the newest text matters when several came at once
        if let Some((text, path)) = newest {
            self.file = path.filter(|p| !p.is_empty()).map(PathBuf::from);
            self.submit(text);
        }
        self.locate_cursor();
        open
    }

    /// Point the editor at the source of the click, or name its line when
    /// there is no editor.
    fn go_to(&mut self, offset: usize) {
        match &self.link {
            Some(link) => {
                link.send(&Outgoing::Goto { offset });
                self.cursor = Some(offset);
                self.locate_cursor();
            }
            None => {
                let (line, _) = falx::lang::line_column(&self.source, offset);
                self.notice = Some(format!("drawn by line {line}"));
            }
        }
    }

    /// Show the sidebar of small pages, outlining `current`. The answer is
    /// the page clicked, if one was.
    fn sidebar(&mut self, ui: &mut egui::Ui, current: Option<usize>) -> Option<usize> {
        let loaded = self.loaded.clone()?;
        let ppp = ui.ctx().pixels_per_point();
        for (k, page) in loaded.pages.iter().enumerate() {
            let scale = THUMB / page.width * ppp;
            let drawn = self.thumbs.get(k).and_then(Option::as_ref);
            if drawn.is_none_or(|d| !d.current || scale_is_stale(d.scale, scale)) {
                self.rasters.ask(&loaded, Slot::Thumb(k), scale);
            }
        }
        let mut chosen = None;
        egui::Panel::left("pages")
            .resizable(false)
            .exact_size(THUMB + 2.0 * GAP)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.add_space(GAP);
                        ui.vertical_centered(|ui| {
                            for (k, page) in loaded.pages.iter().enumerate() {
                                let size = vec2(THUMB, THUMB * page.height / page.width);
                                let response = match self.thumbs.get(k).and_then(Option::as_ref) {
                                    Some(thumb) => ui.add(
                                        egui::Image::new((thumb.texture.id(), size))
                                            .sense(Sense::click()),
                                    ),
                                    None => {
                                        let (rect, response) =
                                            ui.allocate_exact_size(size, Sense::click());
                                        ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                                        response
                                    }
                                }
                                .on_hover_text(format!("page {}", k + 1));
                                if current == Some(k) {
                                    let stroke = egui::Stroke::new(2.0, CURRENT);
                                    ui.painter().rect_stroke(
                                        response.rect.expand(2.0),
                                        0.0,
                                        stroke,
                                        egui::StrokeKind::Outside,
                                    );
                                }
                                if response.clicked() {
                                    chosen = Some(k);
                                }
                                ui.label((k + 1).to_string());
                                ui.add_space(GAP / 2.0);
                            }
                        });
                    });
            });
        chosen
    }

    /// Ask for the pages in `near` that are missing, out of date, or drawn
    /// at a scale that is no longer wanted, and drop the pages far from
    /// them. A page drawn at another scale waits for the scale to hold
    /// still for `ZOOM_SETTLE`.
    fn keep_pages_sharp(&mut self, ctx: &egui::Context, scale: f32, near: Range<usize>) {
        let Some(loaded) = self.loaded.clone() else {
            return;
        };
        let count = loaded.pages.len();
        self.textures.resize_with(count, || None);
        if scale != self.wanted_scale {
            self.wanted_scale = scale;
            self.wanted_since = Instant::now();
        }
        let keep = near.start.saturating_sub(KEEP)..(near.end + KEEP).min(count);
        for (k, slot) in self.textures.iter_mut().enumerate() {
            if !keep.contains(&k) {
                *slot = None;
                self.rasters.forget(Slot::Page(k));
            }
        }
        let max_side = ctx.input(|i| i.max_texture_side) as f32;
        let waited = self.wanted_since.elapsed();
        for k in near {
            let page = &loaded.pages[k];
            let wanted = capped_scale(scale, page.width, page.height, max_side);
            let ask = match &self.textures[k] {
                None => true,
                Some(drawn) if !drawn.current => true,
                Some(drawn) if scale_is_stale(drawn.scale, wanted) => {
                    if waited < ZOOM_SETTLE {
                        ctx.request_repaint_after(ZOOM_SETTLE - waited);
                    }
                    waited >= ZOOM_SETTLE
                }
                Some(_) => false,
            };
            if ask {
                self.rasters.ask(&loaded, Slot::Page(k), wanted);
            }
        }
    }

    /// Change the zoom from the keys and the wheel. The answer is the
    /// screen point the zoom centres on: the pointer for the wheel, and
    /// `None` for the keys, which centre on the view.
    fn zoom_keys(&mut self, ctx: &egui::Context, fit: f32) -> Option<Pos2> {
        let current = self.zoom.unwrap_or(fit);
        let (wheel, bigger, smaller, reset) = ctx.input_mut(|i| {
            (
                i.zoom_delta(),
                i.consume_key(Modifiers::COMMAND, Key::Equals)
                    || i.consume_key(Modifiers::COMMAND, Key::Plus),
                i.consume_key(Modifiers::COMMAND, Key::Minus),
                i.consume_key(Modifiers::COMMAND, Key::Num0),
            )
        });
        if reset {
            self.zoom = None;
        } else if bigger {
            self.zoom = Some(clamp_zoom(current * ZOOM_STEP));
        } else if smaller {
            self.zoom = Some(clamp_zoom(current / ZOOM_STEP));
        } else if wheel != 1.0 {
            self.zoom = Some(clamp_zoom(current * wheel));
            return ctx.input(|i| i.pointer.hover_pos());
        }
        None
    }

    fn name(&self) -> String {
        match &self.file {
            Some(file) => file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            None => "no file".into(),
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            let frame = egui::Frame::new().fill(RED).inner_margin(6.0);
            egui::Panel::top("error").frame(frame).show(ui, |ui| {
                ui.label(
                    egui::RichText::new(&error.shown)
                        .color(Color32::WHITE)
                        .monospace(),
                );
            });
        }
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.sidebar, "Pages")
                    .on_hover_text("show or hide the pages sidebar");
                if self.link.is_none() && ui.button("Open…").clicked() {
                    self.choose();
                }
                ui.label(self.name());
                if let Some(zoom) = self.zoom {
                    ui.label(format!("{:.0}%", zoom * 100.0));
                } else {
                    ui.label("fit width");
                }
                if let Some(notice) = &self.notice {
                    ui.label(notice);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("×").on_hover_text("close falx-gui").clicked() {
                        self.closing = true;
                    }
                });
            });
        });
    }

    /// Ask whether to close the viewer, and close it on Close. A click on
    /// Cancel or outside the dialog keeps it open.
    fn confirm_close(&mut self, ctx: &egui::Context) {
        let shown = egui::Modal::new(egui::Id::unique("close")).show(ctx, |ui| {
            ui.label("Close falx-gui?");
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.button("Close").clicked(), ui.button("Cancel").clicked()))
                .inner
        });
        let (close, cancel) = shown.inner;
        if close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if close || cancel || shown.backdrop_response.clicked() {
            self.closing = false;
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.talk() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.receive_loads();
        if self.link.is_none() && self.last_check.elapsed() >= DISK_CHECK {
            self.last_check = Instant::now();
            if let Some(file) = &self.file
                && changed(self.seen, modified(file))
            {
                self.reload();
            }
        }
        ctx.request_repaint_after(DISK_CHECK);
        let title = format!("{} - falx", self.name());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let start = Instant::now();
        self.show(ui);
        let took = start.elapsed();
        if timing::on() && took > SLOW_FRAME {
            eprintln!("ui: {:.1} ms", took.as_secs_f64() * 1e3);
        }
    }
}

impl App {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.upload(&ctx);
        self.bar(ui);

        let heights: Vec<f32> = self
            .loaded
            .as_ref()
            .map(|l| l.pages.iter().map(|p| p.height).collect())
            .unwrap_or_default();
        let current = self
            .view
            .and_then(|v| current_page(v, self.shown_zoom, &heights));
        let jump = if self.sidebar {
            self.sidebar(ui, current)
        } else {
            None
        };

        let widest = self
            .loaded
            .as_ref()
            .and_then(|l| l.pages.iter().map(|p| p.width).reduce(f32::max))
            .unwrap_or(1.0);
        let fit = fit_zoom(ui.available_width(), widest);
        let before = self.zoom.unwrap_or(fit);
        let anchor = self.zoom_keys(&ctx, fit);
        let zoom = self.zoom.unwrap_or(fit);
        self.shown_zoom = zoom;
        if zoom != before
            && let Some(view) = self.view
        {
            let anchor = anchor
                .filter(|p| view.rect.contains(*p))
                .unwrap_or(view.rect.center());
            self.scroll_to = Some(zoomed_offset(view, anchor, before, zoom, &heights));
        }
        if let Some(k) = jump {
            let x = self.view.map_or(0.0, |v| v.offset.x);
            self.scroll_to = Some(vec2(x, page_top(&heights, k, zoom) - GAP));
        }
        let view_height = ui.available_height();
        let top = match (self.scroll_to, self.view) {
            (Some(offset), _) => offset.y,
            (None, Some(view)) => view.offset.y,
            (None, None) => 0.0,
        };
        let near = pages_near(top, view_height, zoom, &heights);
        self.keep_pages_sharp(&ctx, zoom * ctx.pixels_per_point(), near);

        let highlight = self.highlight;
        let mut clicked = None;
        let frame = egui::Frame::new().fill(GREY);
        let mut area = egui::ScrollArea::both().auto_shrink(false);
        if let Some(offset) = self.scroll_to.take() {
            area = area.scroll_offset(offset);
        }
        let mut view = None;
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let Some(loaded) = &self.loaded else { return };
            let output = area.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                ui.add_space(GAP);
                ui.vertical_centered(|ui| {
                    for (k, page) in loaded.pages.iter().enumerate() {
                        let size = vec2(page.width, page.height) * zoom;
                        let response = match self.textures.get(k).and_then(Option::as_ref) {
                            Some(drawn) => ui.add(
                                egui::Image::new((drawn.texture.id(), size)).sense(Sense::click()),
                            ),
                            None => {
                                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                                ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                                response
                            }
                        };
                        let origin = response.rect.min;
                        if let Some((index, rect)) = highlight
                            && index == k
                        {
                            let rect = screen_rect(rect, origin, zoom);
                            ui.painter().rect_filled(rect, 0.0, CURSOR);
                        }
                        if response.clicked()
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let (x, y) = page_point(pos, origin, zoom);
                            clicked = layout::source_at(page, x, y).map(|span| span.start);
                        }
                    }
                });
                ui.add_space(GAP);
            });
            view = Some(View {
                offset: output.state.clamped_offset(),
                rect: output.inner_rect,
            });
        });
        self.view = view;
        if let Some(offset) = clicked {
            self.go_to(offset);
        }
        if self.closing {
            self.confirm_close(&ctx);
        }
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// Whether a file seen with modification time `seen` needs reading again
/// now that it has `now`. A file that appears or vanishes has changed.
fn changed(seen: Option<SystemTime>, now: Option<SystemTime>) -> bool {
    seen != now
}

/// The page point under the screen point `pos`, for a page whose top
/// left corner is at `origin` and that is drawn at `zoom` screen points
/// to each page point.
fn page_point(pos: Pos2, origin: Pos2, zoom: f32) -> (f32, f32) {
    ((pos.x - origin.x) / zoom, (pos.y - origin.y) / zoom)
}

/// The screen rectangle that shows `rect`, given in page points, on a
/// page drawn as in `page_point`.
fn screen_rect(rect: layout::Rect, origin: Pos2, zoom: f32) -> egui::Rect {
    let min = origin + vec2(rect.x, rect.y) * zoom;
    egui::Rect::from_min_size(min, vec2(rect.width, rect.height) * zoom)
}

/// The top of page `k` in the scroll area's content, with the pages
/// `heights` tall stacked at `zoom` with a gap above each.
fn page_top(heights: &[f32], k: usize, zoom: f32) -> f32 {
    GAP + heights[..k].iter().map(|h| h * zoom + GAP).sum::<f32>()
}

/// The page that fills the most of `view`, for pages `heights` tall
/// stacked at `zoom`.
fn current_page(view: View, zoom: f32, heights: &[f32]) -> Option<usize> {
    let (top, bottom) = (view.offset.y, view.offset.y + view.rect.height());
    (0..heights.len())
        .map(|k| {
            let start = page_top(heights, k, zoom);
            let end = start + heights[k] * zoom;
            (k, end.min(bottom) - start.max(top))
        })
        .filter(|&(_, shown)| shown > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// The scroll offset that keeps the page point under `anchor` under it
/// when the zoom goes from `before` to `after`.
//
// the vertical position is exact: the anchor's page and its point on
// that page stay the same, and only the pages above it change height.
// the horizontal one scales the content, which ignores the centring of
// pages narrower than the view; egui clamps the offset to 0 there
fn zoomed_offset(view: View, anchor: Pos2, before: f32, after: f32, heights: &[f32]) -> Vec2 {
    let at = anchor - view.rect.min;
    let content = view.offset + at;
    let k = (0..heights.len())
        .rev()
        .find(|&k| page_top(heights, k, before) <= content.y)
        .unwrap_or(0);
    let on_page = (content.y - page_top(heights, k, before)) / before;
    let y = page_top(heights, k, after) + on_page * after - at.y;
    let x = content.x * after / before - at.x;
    vec2(x.max(0.0), y.max(0.0))
}

/// The zoom at which the widest page, with a gap on each side, fills `width`.
fn fit_zoom(width: f32, widest_page: f32) -> f32 {
    clamp_zoom((width - 2.0 * GAP) / widest_page)
}

fn clamp_zoom(zoom: f32) -> f32 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The pages to draw for a view whose top is `top` in the content and
/// that is `height` tall: those it shows, and those a view's height
/// above and below it.
fn pages_near(top: f32, height: f32, zoom: f32, heights: &[f32]) -> Range<usize> {
    let (from, to) = (top - height, top + 2.0 * height);
    let shown = |k: usize| {
        let start = page_top(heights, k, zoom);
        start < to && start + heights[k] * zoom > from
    };
    let first = (0..heights.len()).find(|&k| shown(k));
    let Some(first) = first else { return 0..0 };
    let last = (first..heights.len())
        .take_while(|&k| shown(k))
        .last()
        .unwrap_or(first);
    first..last + 1
}

/// `scale`, lowered if needed so the page's longer side fits in a
/// texture no more than `max_side` pixels on a side.
fn capped_scale(scale: f32, width: f32, height: f32, max_side: f32) -> f32 {
    scale.min(max_side / width).min(max_side / height)
}

/// Whether page `k` of `new` draws as page `k` of `old` did: the same
/// marks in the same places, and the same image files behind its images.
pub fn page_unchanged(old: &Loaded, new: &Loaded, k: usize) -> bool {
    let (Some(was), Some(now)) = (old.pages.get(k), new.pages.get(k)) else {
        return false;
    };
    let same_image = |path: &String| match (old.images.get(path), new.images.get(path)) {
        (Some(a), Some(b)) => Arc::ptr_eq(&a.data, &b.data),
        _ => false,
    };
    was.draws_like(now)
        && now.marks.iter().all(|mark| match &mark.kind {
            layout::Kind::Image { path, .. } => same_image(path),
            _ => true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_leaves_a_gap_on_each_side() {
        assert_eq!(fit_zoom(612.0 + 2.0 * GAP, 612.0), 1.0);
        assert_eq!(fit_zoom(1224.0 + 2.0 * GAP, 612.0), 2.0);
    }

    #[test]
    fn screen_positions_become_page_points() {
        let origin = Pos2::new(100.0, 50.0);
        assert_eq!(page_point(origin, origin, 2.0), (0.0, 0.0));
        assert_eq!(
            page_point(Pos2::new(140.0, 90.0), origin, 2.0),
            (20.0, 20.0)
        );
        assert_eq!(page_point(Pos2::new(90.0, 50.0), origin, 0.5), (-20.0, 0.0));
    }

    #[test]
    fn page_rectangles_scale_onto_the_screen() {
        let origin = Pos2::new(100.0, 50.0);
        let rect = layout::Rect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 8.0,
        };
        let shown = screen_rect(rect, origin, 1.5);
        assert_eq!(shown.min, Pos2::new(115.0, 80.0));
        assert_eq!(shown.size(), vec2(45.0, 12.0));
        let centre = page_point(shown.center(), origin, 1.5);
        assert_eq!(centre, (25.0, 24.0));
    }

    #[test]
    fn zooming_keeps_the_anchored_point_still() {
        let heights = [792.0, 792.0, 792.0];
        let view = View {
            offset: vec2(0.0, 1000.0),
            rect: egui::Rect::from_min_size(Pos2::new(0.0, 40.0), vec2(800.0, 600.0)),
        };
        let anchor = Pos2::new(400.0, 340.0);
        let offset = zoomed_offset(view, anchor, 1.0, 2.0, &heights);
        // the anchor sat 300 into the view, at content y 1300: page 1
        // starts at 12 + 792 + 12 = 816, so 484 points down page 1
        let top = page_top(&heights, 1, 2.0);
        assert_eq!(offset.y + 300.0, top + 484.0 * 2.0);
        let back = View {
            offset,
            rect: view.rect,
        };
        let again = zoomed_offset(back, anchor, 2.0, 1.0, &heights);
        assert!((again.y - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn zooming_near_the_top_does_not_scroll_above_it() {
        let view = View {
            offset: Vec2::ZERO,
            rect: egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
        };
        let offset = zoomed_offset(view, Pos2::new(0.0, 300.0), 1.0, 0.5, &[792.0]);
        assert_eq!(offset, Vec2::ZERO);
    }

    #[test]
    fn the_current_page_fills_most_of_the_view() {
        let heights = [100.0, 100.0, 100.0];
        let view = |y: f32| View {
            offset: vec2(0.0, y),
            rect: egui::Rect::from_min_size(Pos2::ZERO, vec2(200.0, 80.0)),
        };
        // pages start at 12, 124 and 236
        assert_eq!(current_page(view(0.0), 1.0, &heights), Some(0));
        assert_eq!(current_page(view(150.0), 1.0, &heights), Some(1));
        assert_eq!(current_page(view(260.0), 1.0, &heights), Some(2));
        assert_eq!(current_page(view(0.0), 1.0, &[]), None);
    }

    #[test]
    fn only_pages_near_the_view_are_drawn() {
        let heights = [100.0; 20];
        // pages start every 112 points; a 200 point view at 1000 shows
        // pages 8 and 9, and a view-height margin each way reaches
        // 800..1400
        assert_eq!(pages_near(1000.0, 200.0, 1.0, &heights), 7..13);
        assert_eq!(pages_near(0.0, 200.0, 1.0, &heights), 0..4);
        assert_eq!(pages_near(0.0, 200.0, 1.0, &[]), 0..0);
    }

    #[test]
    fn a_texture_never_outgrows_the_limit() {
        assert_eq!(capped_scale(2.0, 612.0, 792.0, 8192.0), 2.0);
        let capped = capped_scale(16.0, 612.0, 792.0, 8192.0);
        assert!(792.0 * capped <= 8192.0);
        assert!(capped < 16.0);
    }

    #[test]
    fn zoom_stays_in_range() {
        assert_eq!(clamp_zoom(100.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(0.0), MIN_ZOOM);
        assert_eq!(fit_zoom(0.0, 612.0), MIN_ZOOM);
    }

    #[test]
    fn a_file_changes_when_its_time_does() {
        let t = SystemTime::UNIX_EPOCH;
        let later = t + Duration::from_secs(1);
        assert!(!changed(Some(t), Some(t)));
        assert!(changed(Some(t), Some(later)));
        assert!(changed(Some(t), None));
        assert!(changed(None, Some(t)));
        assert!(!changed(None, None));
    }
}
