//! The column of pages: the pages near the view, drawn by the raster
//! threads and laid side by side into one app-drawn pane. Each document
//! keeps its own `Pages`, and every document shares one `Pane`.

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use falx::colour::Colour;
use falx::layout::{self, Page};
use una::{Buffer, Format, Image, Span, Style, Surface, Ui};

use crate::config::Settings;
use crate::geometry::{Point, Rect};
use crate::load::Loaded;
use crate::rasters::{Rasters, Slot, scale_is_stale};
use crate::timing;
use crate::wake::Wake;

/// How many threads draw pages.
const RASTER_THREADS: usize = 3;

/// How many pages beyond those near the view keep their rasters, so a
/// short scroll back finds them drawn.
const KEEP: usize = 2;

/// How long the zoom must hold still before the pages are drawn again,
/// in milliseconds.
const ZOOM_SETTLE: u64 = 150;

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;

/// The step of the zoom commands, and of one wheel notch with Ctrl held.
const ZOOM_STEP: f32 = 1.25;

/// The longest side of a page's raster, in pixels.
const MAX_SIDE: f32 = 8192.0;

/// Pixels between the pages, and between the pages and the pane's edge.
const GAP: f32 = 12.0;

/// How far the buffer reaches above and below the view, in pane heights.
const REACH_DOWN: f32 = 1.0;

/// How far the buffer reaches left and right of the view, in pane widths.
const REACH_ACROSS: f32 = 0.5;

/// Lines of the chrome font that one wheel notch scrolls.
const NOTCH: f32 = 3.0;

/// The rectangle over the source under the editor's cursor, premultiplied.
const CURSOR: [u8; 4] = [0x60, 0x48, 0x00, 0x60];

/// A change of zoom asked for by a command.
#[derive(Clone, Copy, Debug)]
pub enum Zoom {
    In,
    Out,
    Fit,
}

/// The raster threads and the surface the pages of the shown document
/// are laid on.
pub struct Pane {
    rasters: Rasters,
    surface: Surface,
}

impl Pane {
    pub fn start(wake: Wake, settings: Settings) -> Pane {
        Pane {
            rasters: Rasters::start(wake, RASTER_THREADS, settings.palette),
            surface: Surface::new(),
        }
    }

    /// Drop every request and result asked for so far.
    pub fn begin(&mut self) {
        self.rasters.begin();
    }

    /// Whether the raster threads have pages to draw.
    pub fn drawing(&self) -> bool {
        self.rasters.pending()
    }
}

/// One document's pages: their rasters and thumbnails, its zoom and
/// where its view is.
pub struct Pages {
    paper: Colour,
    background: Colour,

    /// One slot for each page: the page drawn near the view, and `None`
    /// for a page too far from it to keep.
    drawn: Vec<Option<Raster>>,

    /// One slot for each page: its thumbnail, once drawn.
    thumbs: Vec<Option<Thumb>>,

    /// Pixels on screen to each page point, or `None` to fit the width.
    zoom: Option<f32>,

    /// The zoom the last frame laid the pages out at.
    shown_zoom: f32,

    /// The scale last asked for, and when it first was, in the
    /// milliseconds of `Ui::now_ms`.
    wanted_scale: f32,
    wanted_since: u64,

    /// The pane's offset into the column, and its size, as of the last frame.
    view: View,

    /// The buffer on the surface, or `None` before the first, and while
    /// another document's pages are on it.
    laid: Option<Laid>,

    /// Whether a raster landed or the pages changed since the buffer was
    /// laid out.
    stale: bool,
}

/// A page drawn to pixels, and the pixels to each page point it was
/// drawn at.
struct Raster {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    scale: f32,

    /// Whether the page still draws as the raster does. After a load
    /// changes the page the raster stays on screen until a new one
    /// replaces it.
    current: bool,
}

/// A page drawn for the sidebar, held by una.
struct Thumb {
    image: Image,
    scale: f32,

    /// Whether the page still draws as the thumbnail does.
    current: bool,
}

/// The offset into the column of pages, and the pane that shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    offset: Point,
    rect: Rect,
}

/// What the buffer on the surface was laid out from.
#[derive(Clone, Copy, PartialEq)]
struct Laid {
    /// The part of the column the buffer holds, in whole pixels at `zoom`.
    area: Rect,
    zoom: f32,
    pane: (f32, f32),
    highlight: Option<(usize, layout::Rect)>,
}

impl Pages {
    pub fn new(settings: Settings) -> Pages {
        Pages {
            paper: settings.palette.paper,
            background: settings.background,
            drawn: Vec::new(),
            thumbs: Vec::new(),
            zoom: None,
            shown_zoom: 1.0,
            wanted_scale: 0.0,
            wanted_since: 0,
            view: View {
                offset: Point::default(),
                rect: Rect::new(Point::default(), 0.0, 0.0),
            },
            laid: None,
            stale: false,
        }
    }

    /// Lay the pages out again at the next `show`, since the surface
    /// holds another document's.
    pub fn forget_laid(&mut self) {
        self.laid = None;
    }

    /// Take a new load of `count` pages. A page for which `unchanged`
    /// holds keeps its raster and thumbnail, and the others keep theirs
    /// on screen until they are drawn again. The pane's requests for the
    /// old load are the caller's to drop.
    pub fn adopt(&mut self, count: usize, unchanged: impl Fn(usize) -> bool) {
        self.drawn.resize_with(count, || None);
        for (k, slot) in self.drawn.iter_mut().enumerate() {
            if let Some(raster) = slot
                && !unchanged(k)
            {
                raster.current = false;
            }
        }
        self.thumbs.resize_with(count, || None);
        for (k, slot) in self.thumbs.iter_mut().enumerate() {
            if let Some(thumb) = slot
                && !unchanged(k)
            {
                thumb.current = false;
            }
        }
        self.stale = true;
    }

    /// Keep the pages the threads of `pane` finished drawing, and load
    /// each thumbnail into una.
    pub fn receive(&mut self, ui: &mut Ui, pane: &mut Pane) {
        for drawing in pane.rasters.finished() {
            match drawing.slot {
                Slot::Page(k) => {
                    if let Some(slot) = self.drawn.get_mut(k) {
                        *slot = Some(Raster {
                            width: drawing.width,
                            height: drawing.height,
                            rgba: drawing.rgba,
                            scale: drawing.scale,
                            current: true,
                        });
                        self.stale = true;
                    }
                }
                Slot::Thumb(k) => {
                    if let Some(slot) = self.thumbs.get_mut(k) {
                        let (width, height) = (drawing.width as u32, drawing.height as u32);
                        *slot = Some(Thumb {
                            image: ui.load_image(width, height, &drawing.rgba),
                            scale: drawing.scale,
                            current: true,
                        });
                    }
                }
            }
        }
    }

    /// Ask for the thumbnail of each page of `loaded` at `width` pixels
    /// wide, where it is missing, out of date or drawn at another width.
    pub fn keep_thumbs(&mut self, pane: &mut Pane, loaded: &Arc<Loaded>, width: i32) {
        self.thumbs.resize_with(loaded.pages.len(), || None);
        for (k, page) in loaded.pages.iter().enumerate() {
            let scale = thumb_scale(width, page);
            let drawn = self.thumbs[k].as_ref();
            if drawn.is_none_or(|t| !t.current || scale_is_stale(t.scale, scale)) {
                pane.rasters.ask(loaded, Slot::Thumb(k), scale);
            }
        }
    }

    /// The thumbnail of page `k`, once drawn.
    /// The colour of a page before it is drawn.
    pub fn paper(&self) -> Colour {
        self.paper
    }

    pub fn thumb(&self, k: usize) -> Option<&Image> {
        self.thumbs.get(k)?.as_ref().map(|t| &t.image)
    }

    pub fn zoom_label(&self) -> String {
        match self.zoom {
            Some(zoom) => format!("{:.0}%", zoom * 100.0),
            None => "fit width".into(),
        }
    }

    /// Zoom on the middle of the pane.
    pub fn step_zoom(&mut self, step: Zoom, pages: &[Page]) {
        let current = self.zoom.unwrap_or(self.shown_zoom);
        let zoom = match step {
            Zoom::In => Some(clamp_zoom(current * ZOOM_STEP)),
            Zoom::Out => Some(clamp_zoom(current / ZOOM_STEP)),
            Zoom::Fit => None,
        };
        self.zoom_to(zoom, self.view.rect.center(), pages);
    }

    /// Set the zoom, keeping the page point under `anchor` in place.
    fn zoom_to(&mut self, zoom: Option<f32>, anchor: Point, pages: &[Page]) {
        let before = self.shown_zoom;
        self.zoom = zoom;
        let after = self.zoom.unwrap_or_else(|| self.fit(pages));
        if after != before {
            let (heights, widest) = (heights(pages), widest(pages));
            self.view.offset = zoomed_offset(self.view, anchor, before, after, &heights, widest);
            self.shown_zoom = after;
        }
    }

    fn fit(&self, pages: &[Page]) -> f32 {
        fit_zoom(self.view.rect.width, widest(pages).max(1.0))
    }

    /// The page that fills the most of the pane.
    pub fn current(&self, pages: &[Page]) -> Option<usize> {
        current_page(self.view, self.shown_zoom, &heights(pages))
    }

    /// Scroll so that page `k` is at the top of the pane.
    pub fn scroll_to_page(&mut self, k: usize, pages: &[Page]) {
        self.view.offset.y = page_top(&heights(pages), k, self.shown_zoom) - GAP;
    }

    /// Show the pane with its scroll bars, scrolled by the bars and the
    /// wheel and zoomed by Ctrl+wheel and a pinch. The answer is the source offset
    /// under a click, if there was one.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        pane: &mut Pane,
        loaded: Option<&Arc<Loaded>>,
        highlight: Option<(usize, layout::Rect)>,
    ) -> Option<usize> {
        let pages = loaded.map_or(&[][..], |l| &l.pages[..]);
        let (heights, widest) = (heights(pages), widest(pages));
        let bars = self.bars(&heights, widest);
        let shown = ui.scrolled_surface(&mut pane.surface, bars.0, bars.1);
        let (width, height) = (shown.size.0 as f32, shown.size.1 as f32);
        self.view.rect = Rect::new(Point::default(), width, height);
        if let Some(x) = shown.scrolled_to.0 {
            self.view.offset.x = x as f32;
        }
        if let Some(y) = shown.scrolled_to.1 {
            self.view.offset.y = y as f32;
        }

        let signal = shown.signal;
        let (across, down) = (signal.scrolled.0 as f32, signal.scrolled.1 as f32);
        if let Some(pinch) = signal.pinched {
            let zoom = clamp_zoom(self.shown_zoom * pinch.scale as f32);
            let anchor = Point::new(pinch.at.0 as f32, pinch.at.1 as f32);
            self.zoom_to(Some(zoom), anchor, pages);
        } else if ui.mods().ctrl && down != 0.0 {
            let zoom = clamp_zoom(self.shown_zoom * ZOOM_STEP.powf(-down));
            let anchor = signal.at.map_or(self.view.rect.center(), |(x, y)| {
                Point::new(x as f32, y as f32)
            });
            self.zoom_to(Some(zoom), anchor, pages);
        } else {
            let style = Style::small(ui.palette());
            let line = style.px(ui, style.mockup) as f32;
            self.view.offset.x += across * NOTCH * line;
            self.view.offset.y += down * NOTCH * line;
        }
        let zoom = self.zoom.unwrap_or_else(|| self.fit(pages));
        self.shown_zoom = zoom;
        let size = column_size(&heights, widest, zoom, self.view.rect);
        let offset = &mut self.view.offset;
        offset.x = offset.x.clamp(0.0, size.x - width);
        offset.y = offset.y.clamp(0.0, size.y - height);

        // the bars were built before the wheel moved the view
        if self.bars(&heights, widest) != bars {
            ui.wake_at(ui.now_ms());
        }

        let loaded = loaded?;
        let top = self.view.offset.y;
        let near = pages_between(top - height, top + 2.0 * height, zoom, &heights);
        self.keep_sharp(ui, &mut pane.rasters, loaded, near);
        if shown.size.0 > 0 && shown.size.1 > 0 {
            self.present(ui, &mut pane.surface, pages, highlight);
        }

        let (x, y) = signal.at.filter(|_| signal.clicked)?;
        let at = Point::new(x as f32, y as f32);
        let column = column_width(widest, zoom, width);
        (0..pages.len()).find_map(|k| {
            let corner = page_corner(pages, &heights, k, column, zoom);
            let origin = Point::new(corner.x - self.view.offset.x, corner.y - self.view.offset.y);
            let (x, y) = page_point(at, origin, zoom);
            let page = &pages[k];
            let inside = (0.0..page.width).contains(&x) && (0.0..page.height).contains(&y);
            inside
                .then(|| layout::source_at(page, x, y))
                .flatten()
                .map(|span| span.start)
        })
    }

    /// The scroll bars' spans across and down the column, in pixels. At
    /// fit width the column never overflows across, so there is no bar.
    fn bars(&self, heights: &[f32], widest: f32) -> (Option<Span>, Option<Span>) {
        let size = column_size(heights, widest, self.shown_zoom, self.view.rect);
        let span = |content: f32, start: f32, view: f32| Span {
            content: content as f64,
            start: start as f64,
            view: view as f64,
        };
        let (offset, rect) = (self.view.offset, self.view.rect);
        let across = self.zoom.map(|_| span(size.x, offset.x, rect.width));
        let down = Some(span(size.y, offset.y, rect.height));
        (across, down)
    }

    /// Ask for the pages in `near` that are missing, out of date, or drawn
    /// at a scale that is no longer wanted, and drop the pages far from
    /// them. A page drawn at another scale waits for the scale to hold
    /// still for `ZOOM_SETTLE`.
    fn keep_sharp(
        &mut self,
        ui: &mut Ui,
        rasters: &mut Rasters,
        loaded: &Arc<Loaded>,
        near: Range<usize>,
    ) {
        let count = loaded.pages.len();
        self.drawn.resize_with(count, || None);
        let scale = self.shown_zoom;
        let now = ui.now_ms();
        if scale != self.wanted_scale {
            self.wanted_scale = scale;
            self.wanted_since = now;
        }
        let keep = near.start.saturating_sub(KEEP)..(near.end + KEEP).min(count);
        for (k, slot) in self.drawn.iter_mut().enumerate() {
            if !keep.contains(&k) {
                *slot = None;
                rasters.forget(Slot::Page(k));
            }
        }
        let settled = self.wanted_since + ZOOM_SETTLE;
        for k in near {
            let page = &loaded.pages[k];
            let wanted = capped_scale(scale, page.width, page.height, MAX_SIDE);
            let ask = match &self.drawn[k] {
                None => true,
                Some(raster) if !raster.current => true,
                Some(raster) if scale_is_stale(raster.scale, wanted) => {
                    if now < settled {
                        ui.wake_at(settled);
                    }
                    now >= settled
                }
                Some(_) => false,
            };
            if ask {
                rasters.ask(loaded, Slot::Page(k), wanted);
            }
        }
    }

    /// Point the surface at the view, after laying the pages out into a
    /// new buffer if the last one is short of the view or out of date.
    /// While the zoom moves, the surface stretches the last buffer, until
    /// the zoom settles or the view nears the buffer's edge.
    fn present(
        &mut self,
        ui: &mut Ui,
        surface: &mut Surface,
        pages: &[Page],
        highlight: Option<(usize, layout::Rect)>,
    ) {
        let (heights, widest) = (heights(pages), widest(pages));
        let zoom = self.shown_zoom;
        let pane = (self.view.rect.width, self.view.rect.height);
        let reach = (REACH_ACROSS * pane.0, REACH_DOWN * pane.1);
        let settles = self.wanted_since + ZOOM_SETTLE;
        let settled = ui.now_ms() >= settles;
        let relay = match self.laid {
            None => true,
            Some(laid) => {
                if laid.zoom != zoom && !settled {
                    ui.wake_at(settles);
                }
                let changed = laid.zoom != zoom || self.stale || laid.highlight != highlight;
                let shown = shown_area(self.view, zoom, laid.zoom, &heights, widest);
                let size = column_size(&heights, widest, laid.zoom, self.view.rect);
                let (held, area) = (laid.area, shown);
                let short = falls_short(
                    (area.min.x, area.width),
                    (held.min.x, held.width),
                    reach.0 / 2.0,
                    size.x,
                ) || falls_short(
                    (area.min.y, area.height),
                    (held.min.y, held.height),
                    reach.1 / 2.0,
                    size.y,
                );
                laid.pane != pane || short || (settled && changed)
            }
        };
        if relay {
            let size = column_size(&heights, widest, zoom, self.view.rect);
            let offset = self.view.offset;
            let (x, width) = reach_of((offset.x.round(), pane.0), reach.0, size.x);
            let (y, height) = reach_of((offset.y.round(), pane.1), reach.1, size.y);
            let area = Rect::new(Point::new(x, y), width, height);
            let start = Instant::now();
            let buffer = self.lay(pages, &heights, widest, area, zoom, highlight);
            if timing::on() {
                let took = start.elapsed().as_secs_f64() * 1e3;
                eprintln!("lay {width} by {height}: {took:.1} ms");
            }
            surface.present(buffer);
            self.laid = Some(Laid {
                area,
                zoom,
                pane,
                highlight,
            });
            self.stale = false;
        }
        if let Some(laid) = self.laid {
            let shown = shown_area(self.view, zoom, laid.zoom, &heights, widest);
            surface.view(
                (shown.min.x - laid.area.min.x) as f64,
                (shown.min.y - laid.area.min.y) as f64,
                shown.width as f64,
                shown.height as f64,
            );
        }
    }

    /// The pixels of `area` of the column at `zoom`: the background, with the pages
    /// on it and the cursor's rectangle over them.
    fn lay(
        &self,
        pages: &[Page],
        heights: &[f32],
        widest: f32,
        area: Rect,
        zoom: f32,
        highlight: Option<(usize, layout::Rect)>,
    ) -> Buffer {
        let (width, height) = (area.width as usize, area.height as usize);
        let mut buffer = Buffer::new(width as u32, height as u32, Format::Rgba);
        let pixels = buffer.pixels();
        let background = opaque(self.background);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&background);
        }
        let column = column_width(widest, zoom, self.view.rect.width);
        let origin = |k: usize| {
            let corner = page_corner(pages, heights, k, column, zoom);
            Point::new(corner.x - area.min.x, corner.y - area.min.y)
        };
        let bottom = area.min.y + area.height;
        for k in pages_between(area.min.y, bottom, zoom, heights) {
            let page = Rect::new(
                origin(k),
                (pages[k].width * zoom).ceil().max(1.0),
                (pages[k].height * zoom).ceil().max(1.0),
            );
            let raster = self.drawn.get(k).and_then(Option::as_ref);
            blit(pixels, width, height, page, raster, self.paper);
        }
        if let Some((k, rect)) = highlight
            && k < pages.len()
        {
            let rect = screen_rect(rect, origin(k), zoom);
            blend(pixels, width, height, rect, CURSOR);
        }
        buffer
    }
}

/// Whole pixel bounds of `rect` inside a pane `width` by `height`, as
/// column and row ranges.
fn clipped(rect: Rect, width: usize, height: usize) -> (Range<usize>, Range<usize>) {
    let span = |from: f32, length: f32, limit: usize| {
        let start = from.round().clamp(0.0, limit as f32) as usize;
        let end = (from + length).round().clamp(0.0, limit as f32) as usize;
        start..end.max(start)
    };
    (
        span(rect.min.x, rect.width, width),
        span(rect.min.y, rect.height, height),
    )
}

fn opaque(colour: Colour) -> [u8; 4] {
    [colour.red, colour.green, colour.blue, 0xff]
}

/// Draw a page whose screen rectangle is `page` into `pixels`, a pane
/// `width` pixels wide, by the nearest pixel of `raster`, or in `paper`
/// while it has none.
fn blit(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    page: Rect,
    raster: Option<&Raster>,
    paper: Colour,
) {
    let (columns, rows) = clipped(page, width, height);
    let left = page.min.x.round() as isize;
    let top = page.min.y.round() as isize;
    let Some(raster) = raster else {
        let paper = opaque(paper);
        for y in rows {
            let row = &mut pixels[(y * width + columns.start) * 4..(y * width + columns.end) * 4];
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&paper);
            }
        }
        return;
    };
    let across = raster.width as f32 / page.width;
    let down = raster.height as f32 / page.height;
    let sources: Vec<usize> = columns
        .clone()
        .map(|x| ((((x as isize - left) as f32 + 0.5) * across) as usize).min(raster.width - 1))
        .collect();
    let same_width = raster.width == page.width as usize;
    for y in rows {
        let sy = ((((y as isize - top) as f32 + 0.5) * down) as usize).min(raster.height - 1);
        let from = &raster.rgba[sy * raster.width * 4..(sy + 1) * raster.width * 4];
        let to = &mut pixels[(y * width + columns.start) * 4..(y * width + columns.end) * 4];
        if same_width {
            let start = sources.first().copied().unwrap_or(0) * 4;
            to.copy_from_slice(&from[start..start + to.len()]);
        } else {
            for (pixel, &sx) in to.as_chunks_mut::<4>().0.iter_mut().zip(&sources) {
                pixel.copy_from_slice(&from[sx * 4..sx * 4 + 4]);
            }
        }
    }
}

/// Lay `color`, premultiplied, over the pixels under `rect`.
fn blend(pixels: &mut [u8], width: usize, height: usize, rect: Rect, color: [u8; 4]) {
    let (columns, rows) = clipped(rect, width, height);
    let keep = 255 - color[3] as u32;
    for y in rows {
        for x in columns.clone() {
            let pixel = &mut pixels[(y * width + x) * 4..(y * width + x) * 4 + 4];
            for (channel, add) in pixel.iter_mut().zip(color) {
                *channel = (add as u32 + *channel as u32 * keep / 255) as u8;
            }
        }
    }
}

fn heights(pages: &[Page]) -> Vec<f32> {
    pages.iter().map(|p| p.height).collect()
}

/// The width of the widest page, in page points, or 0 with no pages.
fn widest(pages: &[Page]) -> f32 {
    pages.iter().map(|p| p.width).fold(0.0, f32::max)
}

/// The width of the column of pages at `zoom` in a pane `pane` wide: the
/// widest page with a gap on each side, or the pane if that is wider.
fn column_width(widest: f32, zoom: f32, pane: f32) -> f32 {
    (widest * zoom + 2.0 * GAP).max(pane)
}

/// The size of the column of pages at `zoom` in `pane`, in whole pixels,
/// and never smaller than the pane.
fn column_size(heights: &[f32], widest: f32, zoom: f32, pane: Rect) -> Point {
    let width = column_width(widest, zoom, pane.width).ceil();
    let height = page_top(heights, heights.len(), zoom)
        .ceil()
        .max(pane.height);
    Point::new(width, height)
}

/// The top left corner of page `k` in a column `column` pixels wide at
/// `zoom`.
fn page_corner(pages: &[Page], heights: &[f32], k: usize, column: f32, zoom: f32) -> Point {
    let x = (column - pages[k].width * zoom) / 2.0;
    Point::new(x, page_top(heights, k, zoom))
}

/// The page point under the pane point `pos`, for a page whose top left
/// corner is at `origin` and that is drawn at `zoom` pixels to each page
/// point.
fn page_point(pos: Point, origin: Point, zoom: f32) -> (f32, f32) {
    ((pos.x - origin.x) / zoom, (pos.y - origin.y) / zoom)
}

/// The pane rectangle that shows `rect`, given in page points, on a page
/// drawn as in `page_point`.
fn screen_rect(rect: layout::Rect, origin: Point, zoom: f32) -> Rect {
    let min = Point::new(origin.x + rect.x * zoom, origin.y + rect.y * zoom);
    Rect::new(min, rect.width * zoom, rect.height * zoom)
}

/// The top of page `k` in the column, with the pages `heights` tall
/// stacked at `zoom` with a gap above each.
fn page_top(heights: &[f32], k: usize, zoom: f32) -> f32 {
    GAP + heights[..k].iter().map(|h| h * zoom + GAP).sum::<f32>()
}

/// The page that fills the most of `view`, for pages `heights` tall
/// stacked at `zoom`.
fn current_page(view: View, zoom: f32, heights: &[f32]) -> Option<usize> {
    let (top, bottom) = (view.offset.y, view.offset.y + view.rect.height);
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

/// The point of the column at zoom `after` that shows what the point `at`
/// shows at zoom `before`, for a column of pages `heights` tall and at
/// most `widest` wide in a pane `pane` wide.
fn rezoomed(at: Point, before: f32, after: f32, heights: &[f32], widest: f32, pane: f32) -> Point {
    let ratio = after / before;

    // every page is centred in the column, so a point keeps its distance
    // from the column's middle in page points
    let middle = |zoom: f32| column_width(widest, zoom, pane) / 2.0;
    let x = middle(after) + (at.x - middle(before)) * ratio;

    // a point keeps its page, and its distance below that page's top in
    // page points
    let k = (0..heights.len())
        .rev()
        .find(|&k| page_top(heights, k, before) <= at.y)
        .unwrap_or(0);
    let y = page_top(heights, k, after) + (at.y - page_top(heights, k, before)) * ratio;
    Point::new(x, y)
}

/// The offset that keeps the page point under `anchor` under it when the
/// zoom goes from `before` to `after`.
fn zoomed_offset(
    view: View,
    anchor: Point,
    before: f32,
    after: f32,
    heights: &[f32],
    widest: f32,
) -> Point {
    let at = Point::new(anchor.x - view.rect.min.x, anchor.y - view.rect.min.y);
    let content = Point::new(view.offset.x + at.x, view.offset.y + at.y);
    let moved = rezoomed(content, before, after, heights, widest, view.rect.width);
    Point::new((moved.x - at.x).max(0.0), (moved.y - at.y).max(0.0))
}

/// The part of the column at zoom `laid` that shows what `view`, a view
/// of the column at zoom `zoom`, shows. At the same zoom it is the view
/// moved to whole pixels, so each pixel of the buffer fills one pixel of
/// the pane.
fn shown_area(view: View, zoom: f32, laid: f32, heights: &[f32], widest: f32) -> Rect {
    let (width, height) = (view.rect.width, view.rect.height);
    let offset = view.offset;
    if zoom == laid {
        return Rect::new(
            Point::new(offset.x.round(), offset.y.round()),
            width,
            height,
        );
    }
    let corner = |at: Point| rezoomed(at, zoom, laid, heights, widest, width);
    let first = corner(offset);
    let last = corner(Point::new(offset.x + width, offset.y + height));
    Rect::new(first, last.x - first.x, last.y - first.y)
}

/// The start and length, in whole pixels, of the buffer along one axis
/// for a view of `shown`, as start and length: the view and `reach` more
/// each way, moved to stay inside a column `extent` long.
fn reach_of(shown: (f32, f32), reach: f32, extent: f32) -> (f32, f32) {
    let extent = extent.ceil();
    let length = (shown.1 + 2.0 * reach).ceil().min(extent);
    let start = (shown.0 - reach).floor().clamp(0.0, extent - length);
    (start, length)
}

/// Whether a buffer that holds `held` of a column `extent` long, as start
/// and length along one axis, misses part of `shown`, or comes within
/// `slack` of it at an end where the column goes on.
fn falls_short(shown: (f32, f32), held: (f32, f32), slack: f32, extent: f32) -> bool {
    let (from, to) = (held.0, held.0 + held.1);
    let first = if from > 0.0 { from + slack } else { from };
    let last = if to < extent.ceil() { to - slack } else { to };

    // half a pixel either way, as `shown_area` rounds the view to whole
    // pixels and a stretched view's ends carry rounding error
    shown.0 < first - 0.5 || shown.0 + shown.1 > last + 0.5
}

/// The zoom at which the widest page, with a gap on each side, fills `width`.
fn fit_zoom(width: f32, widest_page: f32) -> f32 {
    clamp_zoom((width - 2.0 * GAP) / widest_page)
}

fn clamp_zoom(zoom: f32) -> f32 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The pages `heights` tall, stacked at `zoom`, that reach into the
/// column between `from` and `to`.
fn pages_between(from: f32, to: f32, zoom: f32, heights: &[f32]) -> Range<usize> {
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

/// `scale`, lowered if needed so the page's longer side is no more than
/// `max_side` pixels.
/// The scale that draws `page` `width` pixels wide.
fn thumb_scale(width: i32, page: &Page) -> f32 {
    width as f32 / page.width
}

/// The size in pixels of the thumbnail of `page` drawn `width` pixels wide.
pub fn thumb_size(width: i32, page: &Page) -> (i32, i32) {
    let scale = thumb_scale(width, page);
    let side = |length: f32| (length * scale).ceil().max(1.0) as i32;
    (side(page.width), side(page.height))
}

fn capped_scale(scale: f32, width: f32, height: f32, max_side: f32) -> f32 {
    scale.min(max_side / width).min(max_side / height)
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
        let origin = Point::new(100.0, 50.0);
        assert_eq!(page_point(origin, origin, 2.0), (0.0, 0.0));
        assert_eq!(
            page_point(Point::new(140.0, 90.0), origin, 2.0),
            (20.0, 20.0)
        );
        assert_eq!(
            page_point(Point::new(90.0, 50.0), origin, 0.5),
            (-20.0, 0.0)
        );
    }

    #[test]
    fn page_rectangles_scale_onto_the_screen() {
        let origin = Point::new(100.0, 50.0);
        let rect = layout::Rect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 8.0,
        };
        let shown = screen_rect(rect, origin, 1.5);
        assert_eq!(shown.min, Point::new(115.0, 80.0));
        assert_eq!((shown.width, shown.height), (45.0, 12.0));
        let centre = page_point(shown.center(), origin, 1.5);
        assert_eq!(centre, (25.0, 24.0));
    }

    #[test]
    fn zooming_keeps_the_anchored_point_still() {
        let heights = [792.0, 792.0, 792.0];
        let view = View {
            offset: Point::new(0.0, 1000.0),
            rect: Rect::new(Point::new(0.0, 40.0), 800.0, 600.0),
        };
        let anchor = Point::new(400.0, 340.0);
        let offset = zoomed_offset(view, anchor, 1.0, 2.0, &heights, 612.0);
        // the anchor sat 300 into the view, at content y 1300: page 1
        // starts at 12 + 792 + 12 = 816, so 484 points down page 1
        let top = page_top(&heights, 1, 2.0);
        assert_eq!(offset.y + 300.0, top + 484.0 * 2.0);
        let back = View {
            offset,
            rect: view.rect,
        };
        let again = zoomed_offset(back, anchor, 2.0, 1.0, &heights, 612.0);
        assert!((again.y - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn zooming_keeps_the_anchored_point_on_the_same_spot_of_its_page() {
        let heights = [792.0];
        let pages_at = |zoom: f32| {
            let column = column_width(612.0, zoom, 800.0);
            Point::new((column - 612.0 * zoom) / 2.0, page_top(&heights, 0, zoom))
        };
        let view = View {
            offset: Point::default(),
            rect: Rect::new(Point::default(), 800.0, 600.0),
        };
        // at a zoom of 1 the page is centred in the pane, and at 3 it is
        // wider than the pane
        let anchor = Point::new(300.0, 200.0);
        let offset = zoomed_offset(view, anchor, 1.0, 3.0, &heights, 612.0);
        let before = page_point(anchor, pages_at(1.0), 1.0);
        let corner = pages_at(3.0);
        let origin = Point::new(corner.x - offset.x, corner.y - offset.y);
        let after = page_point(anchor, origin, 3.0);
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
    }

    #[test]
    fn zooming_near_the_top_does_not_scroll_above_it() {
        let view = View {
            offset: Point::default(),
            rect: Rect::new(Point::default(), 800.0, 600.0),
        };
        let offset = zoomed_offset(view, Point::new(0.0, 300.0), 1.0, 0.5, &[792.0], 612.0);
        assert_eq!(offset.y, 0.0);
    }

    #[test]
    fn at_the_zoom_it_was_laid_at_the_buffer_shows_whole_pixels_one_to_one() {
        let view = View {
            offset: Point::new(0.4, 1000.6),
            rect: Rect::new(Point::default(), 800.0, 600.0),
        };
        let shown = shown_area(view, 1.5, 1.5, &[792.0; 4], 612.0);
        assert_eq!(shown.min, Point::new(0.0, 1001.0));
        assert_eq!((shown.width, shown.height), (800.0, 600.0));
    }

    #[test]
    fn while_zooming_in_the_view_takes_a_smaller_part_of_the_buffer() {
        let heights = [792.0; 4];
        let view = View {
            offset: Point::new(0.0, 1000.0),
            rect: Rect::new(Point::default(), 800.0, 600.0),
        };
        let shown = shown_area(view, 2.0, 1.0, &heights, 612.0);
        assert!((shown.height - 300.0).abs() < 1.0);
        assert!(shown.width < 800.0);
        let back = rezoomed(shown.min, 1.0, 2.0, &heights, 612.0, 800.0);
        assert!((back.x - 0.0).abs() < 1e-3 && (back.y - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn the_buffer_reaches_past_the_view_and_stays_inside_the_column() {
        assert_eq!(reach_of((1000.0, 600.0), 600.0, 10_000.0), (400.0, 1800.0));
        assert_eq!(reach_of((100.0, 600.0), 600.0, 10_000.0), (0.0, 1800.0));
        assert_eq!(reach_of((9400.0, 600.0), 600.0, 10_000.0), (8200.0, 1800.0));
        assert_eq!(reach_of((0.0, 600.0), 600.0, 900.5), (0.0, 901.0));
        assert_eq!(reach_of((0.4, 600.0), 600.0, 10_000.0), (0.0, 1800.0));
    }

    #[test]
    fn the_buffer_is_laid_again_as_the_view_nears_an_edge_the_column_goes_past() {
        let held = (400.0, 1800.0);
        assert!(!falls_short((1000.0, 600.0), held, 300.0, 10_000.0));
        assert!(!falls_short((700.0, 600.0), held, 300.0, 10_000.0));
        assert!(falls_short((699.0, 600.0), held, 300.0, 10_000.0));
        assert!(falls_short((1301.0, 600.0), held, 300.0, 10_000.0));
        // at the ends of the column the view may reach the buffer's edge,
        // but not pass it
        assert!(!falls_short((0.0, 600.0), (0.0, 1800.0), 300.0, 10_000.0));
        assert!(!falls_short((1200.0, 600.0), (0.0, 1800.0), 300.0, 1800.0));
        assert!(falls_short((1300.0, 600.0), (0.0, 1800.0), 300.0, 1800.0));
    }

    #[test]
    fn the_current_page_fills_most_of_the_view() {
        let heights = [100.0, 100.0, 100.0];
        let view = |y: f32| View {
            offset: Point::new(0.0, y),
            rect: Rect::new(Point::default(), 200.0, 80.0),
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
        // pages start every 112 points, so 800..1400 reaches pages 7
        // to 12
        assert_eq!(pages_between(800.0, 1400.0, 1.0, &heights), 7..13);
        assert_eq!(pages_between(-200.0, 400.0, 1.0, &heights), 0..4);
        assert_eq!(pages_between(-200.0, 400.0, 1.0, &[]), 0..0);
    }

    #[test]
    fn a_raster_never_outgrows_the_limit() {
        assert_eq!(capped_scale(2.0, 612.0, 792.0, 8192.0), 2.0);
        let capped = capped_scale(16.0, 612.0, 792.0, 8192.0);
        assert!(792.0 * capped <= 8192.0);
        assert!(capped < 16.0);
    }

    #[test]
    fn a_thumbnail_is_drawn_at_the_size_its_placeholder_takes() {
        let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let source = crate::load::read(&examples.join("figures.falx"))
            .ok()
            .unwrap();
        let mut cache = crate::load::ImageCache::default();
        let loaded = crate::load::load(&source, &examples, &mut cache)
            .ok()
            .unwrap();
        for width in [97, 120, 150, 151] {
            let page = &loaded.pages[0];
            let scale = thumb_scale(width, page);
            let raster = falx::render::raster(
                page,
                &loaded.fonts,
                &loaded.images,
                falx::colour::Palette::default(),
                scale,
            );
            let drawn = (raster.width as i32, raster.height as i32);
            assert_eq!(thumb_size(width, page), drawn);
            assert!((width..=width + 1).contains(&drawn.0));
        }
    }

    #[test]
    fn zoom_stays_in_range() {
        assert_eq!(clamp_zoom(100.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(0.0), MIN_ZOOM);
        assert_eq!(fit_zoom(0.0, 612.0), MIN_ZOOM);
    }

    #[test]
    fn a_page_is_stretched_from_its_raster_and_clipped_to_the_pane() {
        // a 2 by 1 raster, red then blue, shown 4 by 2 with its left
        // column off the pane
        let raster = Raster {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
            scale: 1.0,
            current: true,
        };
        let mut pixels = vec![0; 3 * 2 * 4];
        let page = Rect::new(Point::new(-1.0, 0.0), 4.0, 2.0);
        blit(&mut pixels, 3, 2, page, Some(&raster), Colour::WHITE);
        let row: Vec<u8> = [[255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]].concat();
        assert_eq!(pixels, [row.clone(), row].concat());
    }

    #[test]
    fn a_raster_at_the_page_size_lands_pixel_for_pixel() {
        let rgba: Vec<u8> = (0..3 * 2 * 4).map(|n| n as u8).collect();
        let raster = Raster {
            width: 3,
            height: 2,
            rgba: rgba.clone(),
            scale: 1.0,
            current: true,
        };
        let mut pixels = vec![0; 5 * 3 * 4];
        let page = Rect::new(Point::new(1.4, 0.6), 3.0, 2.0);
        blit(&mut pixels, 5, 3, page, Some(&raster), Colour::WHITE);
        for y in 0..2 {
            let at = ((y + 1) * 5 + 1) * 4;
            assert_eq!(&pixels[at..at + 12], &rgba[y * 12..y * 12 + 12]);
        }
    }

    #[test]
    fn a_page_without_a_raster_is_its_paper() {
        let mut pixels = vec![0; 2 * 2 * 4];
        blit(
            &mut pixels,
            2,
            2,
            Rect::new(Point::new(1.0, 1.0), 5.0, 5.0),
            None,
            Colour::new(1, 2, 3),
        );
        assert_eq!(&pixels[..12], &[0; 12]);
        assert_eq!(&pixels[12..], &[1, 2, 3, 255]);
    }
}
