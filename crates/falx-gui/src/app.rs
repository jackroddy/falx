//! The window: a column of pages that follows the file on disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Color32, ColorImage, Key, Modifiers, TextureHandle, TextureOptions, ViewportCommand, vec2,
};
use falx::render;

use crate::load::{Loaded, load};

const DISK_CHECK: Duration = Duration::from_millis(500);

/// How long the zoom must hold still before the pages are drawn again.
const ZOOM_SETTLE: Duration = Duration::from_millis(150);

const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 8.0;

/// The step of Ctrl+= and Ctrl+-.
const ZOOM_STEP: f32 = 1.25;

/// Points between the pages, and between the pages and the window edge.
const GAP: f32 = 12.0;

const GREY: Color32 = Color32::from_gray(0x60);
const RED: Color32 = Color32::from_rgb(0xb0, 0x20, 0x20);

pub struct App {
    file: Option<PathBuf>,

    /// The modification time of `file` when it was last read.
    seen: Option<SystemTime>,
    last_check: Instant,

    /// The last document that loaded, and the textures drawn from it.
    loaded: Option<Loaded>,
    textures: Vec<TextureHandle>,

    /// Pixels to each page point of the textures.
    drawn_scale: f32,

    /// The message of the last failed load, cleared by a good one.
    error: Option<String>,

    /// Points on screen to each page point, or `None` to fit the width.
    zoom: Option<f32>,

    /// The scale last asked for, and when it first was.
    wanted_scale: f32,
    wanted_since: Instant,

    title: String,
}

impl App {
    pub fn new(file: Option<PathBuf>) -> App {
        let mut app = App {
            file: None,
            seen: None,
            last_check: Instant::now(),
            loaded: None,
            textures: Vec::new(),
            drawn_scale: 0.0,
            error: None,
            zoom: None,
            wanted_scale: 0.0,
            wanted_since: Instant::now(),
            title: String::new(),
        };
        match file {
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
        self.textures.clear();
        self.reload();
    }

    fn reload(&mut self) {
        let Some(file) = &self.file else { return };
        self.seen = modified(file);
        match load(file) {
            Ok(loaded) => {
                self.loaded = Some(loaded);
                self.error = None;
                // stale until the next frame draws it
                self.drawn_scale = 0.0;
            }
            Err(message) => self.error = Some(message),
        }
    }

    fn draw_pages(&mut self, ctx: &egui::Context, scale: f32) {
        let Some(loaded) = &self.loaded else { return };
        let Loaded {
            pages,
            fonts,
            images,
        } = loaded;
        self.textures = pages
            .iter()
            .enumerate()
            .map(|(k, page)| {
                let raster = render::raster(page, fonts, images, scale);
                let size = [raster.width as usize, raster.height as usize];
                let image = ColorImage::from_rgba_unmultiplied(size, &raster.rgba);
                ctx.load_texture(format!("page-{k}"), image, TextureOptions::LINEAR)
            })
            .collect();
        self.drawn_scale = scale;
    }

    /// Redraw the pages if they are missing or drawn at a scale that is no
    /// longer wanted. A scale that keeps changing waits for `ZOOM_SETTLE`.
    fn keep_pages_sharp(&mut self, ctx: &egui::Context, scale: f32) {
        if scale != self.wanted_scale {
            self.wanted_scale = scale;
            self.wanted_since = Instant::now();
        }
        if !scale_is_stale(self.drawn_scale, scale) {
            return;
        }
        let waited = self.wanted_since.elapsed();
        if self.textures.is_empty() || self.drawn_scale == 0.0 || waited >= ZOOM_SETTLE {
            self.draw_pages(ctx, scale);
        } else {
            ctx.request_repaint_after(ZOOM_SETTLE - waited);
        }
    }

    fn zoom_keys(&mut self, ctx: &egui::Context, fit: f32) {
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
        }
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
                ui.label(egui::RichText::new(error).color(Color32::WHITE).monospace());
            });
        }
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open…").clicked() {
                    self.choose();
                }
                ui.label(self.name());
                if let Some(zoom) = self.zoom {
                    ui.label(format!("{:.0}%", zoom * 100.0));
                } else {
                    ui.label("fit width");
                }
            });
        });
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_check.elapsed() >= DISK_CHECK {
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
        let ctx = ui.ctx().clone();
        self.bar(ui);

        let widest = self
            .loaded
            .as_ref()
            .and_then(|l| l.pages.iter().map(|p| p.width).reduce(f32::max))
            .unwrap_or(1.0);
        let fit = fit_zoom(ui.available_width(), widest);
        self.zoom_keys(&ctx, fit);
        let zoom = self.zoom.unwrap_or(fit);
        self.keep_pages_sharp(&ctx, zoom * ctx.pixels_per_point());

        let frame = egui::Frame::new().fill(GREY);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let Some(loaded) = &self.loaded else { return };
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = GAP;
                ui.add_space(GAP);
                ui.vertical_centered(|ui| {
                    for (page, texture) in loaded.pages.iter().zip(&self.textures) {
                        let size = vec2(page.width, page.height) * zoom;
                        ui.add(egui::Image::new((texture.id(), size)));
                    }
                });
                ui.add_space(GAP);
            });
        });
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

/// The zoom at which the widest page, with a gap on each side, fills `width`.
fn fit_zoom(width: f32, widest_page: f32) -> f32 {
    clamp_zoom((width - 2.0 * GAP) / widest_page)
}

fn clamp_zoom(zoom: f32) -> f32 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Whether pages drawn at scale `drawn` are too far from `wanted` to show.
fn scale_is_stale(drawn: f32, wanted: f32) -> bool {
    (drawn - wanted).abs() > 0.005 * wanted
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
    fn zoom_stays_in_range() {
        assert_eq!(clamp_zoom(100.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(0.0), MIN_ZOOM);
        assert_eq!(fit_zoom(0.0, 612.0), MIN_ZOOM);
    }

    #[test]
    fn small_scale_drift_is_not_stale() {
        assert!(!scale_is_stale(2.0, 2.0));
        assert!(!scale_is_stale(2.0, 2.005));
        assert!(scale_is_stale(2.0, 2.5));
        assert!(scale_is_stale(0.0, 2.0));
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
