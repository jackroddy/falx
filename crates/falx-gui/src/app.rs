//! The window: a bar, and a column of pages that follows the file on
//! disk or the source an editor sends.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::config::Settings;
use falx::layout;
use una::{
    Align, Answer, Choice, Face, Flow, Length, Look, PickFile, PickMode, Picked, Point, Spec,
    Style, Ui,
};

use crate::link::{Editor, Link, Outgoing};
use crate::load::{Failure, Loaded, read};
use crate::loader::{Done, Loader};
use crate::neovim;
use crate::pages::{Pages, Zoom, thumb_size};
use crate::timing;
use crate::wake::Wake;

/// How often the file is checked for a change, in milliseconds.
const DISK_CHECK: u64 = 500;

/// A frame that takes longer than this is reported when timing is on.
const SLOW_FRAME: Duration = Duration::from_millis(8);

/// The width of a thumbnail in the sidebar, in pixels at the chrome
/// style's mockup size.
const THUMB: i32 = 120;

/// The glyph of the close button, from the icon font.
const CLOSE_ICON: char = '\u{f0156}';

/// The zoom commands' ids, titles and default chords.
const ZOOM_COMMANDS: [(&str, &str, &str, Zoom); 3] = [
    ("view.zoom_in", "Zoom in", "ctrl+=", Zoom::In),
    ("view.zoom_out", "Zoom out", "ctrl+-", Zoom::Out),
    ("view.fit_width", "Fit width", "ctrl+0", Zoom::Fit),
];

pub struct App {
    /// The file the source belongs to. Images are read from its folder.
    file: Option<PathBuf>,

    /// The link an editor sends the source over: stdin with `--stdio`,
    /// else a socket, or nothing when the socket could not be made.
    link: Option<Link>,

    /// The editor linked now. While one is, the file is not checked.
    editor: Editor,

    /// Whether falx-gui runs with `--stdio`, and so never follows a file.
    stdio: bool,

    /// The text of the last load, good or not.
    source: String,

    /// The editor's cursor, as a byte offset into `source`.
    cursor: Option<usize>,

    /// The page and the bounds of what the cursor is in.
    highlight: Option<(usize, layout::Rect)>,

    /// The line a click on the render found when there is no editor,
    /// or why "Edit in neovim" did not open neovim.
    notice: Option<String>,

    /// The modification time of `file` when it was last read.
    seen: Option<SystemTime>,

    /// When the file is next checked, in the milliseconds of `Ui::now_ms`.
    next_check: u64,

    /// The thread that loads documents.
    loader: Loader,

    /// Loads with an `id` below this belong to a file that was closed.
    accepted_from: u64,

    /// The last document that loaded.
    loaded: Option<Arc<Loaded>>,

    /// The last failed load, cleared by a good one.
    error: Option<Failure>,

    pages: Pages,

    title: String,

    /// Whether the close dialog is open.
    closing: bool,

    /// Whether the sidebar of pages shows.
    sidebar: bool,

    /// Whether the file picker shows.
    picking: bool,
}

impl App {
    /// The window's state, with pages drawn in `settings`. With `stdio`,
    /// the source comes from an editor on stdin, and `file` is ignored.
    /// Without it, an editor can link over the socket at `socket`.
    pub fn new(
        wake: Wake,
        file: Option<PathBuf>,
        stdio: bool,
        socket: PathBuf,
        settings: Settings,
    ) -> App {
        let editor = Editor::default();
        let loader = Loader::start(wake.clone(), editor.clone());
        let link = if stdio {
            Some(Link::stdio(wake.clone(), loader.queue(), editor.clone()))
        } else {
            Link::listen(wake.clone(), loader.queue(), editor.clone(), socket)
                .inspect_err(|e| eprintln!("falx-gui: no socket for an editor: {e}"))
                .ok()
        };
        let mut app = App {
            file: None,
            link,
            editor,
            stdio,
            source: String::new(),
            cursor: None,
            highlight: None,
            notice: None,
            seen: None,
            next_check: 0,
            loader,
            accepted_from: 1,
            loaded: None,
            error: None,
            pages: Pages::start(wake.clone(), settings),
            title: String::new(),
            closing: false,
            sidebar: false,
            picking: false,
        };
        match file {
            _ if stdio => {}
            Some(file) => app.open(file),
            None => app.picking = true,
        }
        app
    }

    /// Show the file picker while `picking`, and open the file it
    /// answers with.
    fn pick(&mut self, ui: &mut Ui) {
        if !self.picking {
            return;
        }
        let folder = (self.file.as_deref().and_then(Path::parent))
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let start = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        let request = PickFile {
            title: "Open a falx document",
            mode: PickMode::Open,
            start: &start,
            line: "",
        };
        let Some(picked) = ui.pick_file(ui.id("open"), &request) else {
            return;
        };
        self.picking = false;
        if let Picked::Chosen(files) = picked
            && let Some(file) = files.into_iter().next()
        {
            self.open(file);
        }
    }

    fn open(&mut self, file: PathBuf) {
        self.file = Some(file);
        self.loaded = None;
        self.accepted_from = self.loader.next_id();
        self.pages.clear();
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

    /// Read the file again if it changed since the last check, and ask
    /// for a frame at the next one.
    fn check_disk(&mut self, ui: &mut Ui) {
        if self.editor.is_linked() {
            // the editor's text can differ from the file, so the first
            // check after the editor goes reads the file again
            self.seen = None;
            return;
        }
        if self.file.is_none() {
            return;
        }
        let now = ui.now_ms();
        if now >= self.next_check {
            self.next_check = now + DISK_CHECK;
            if let Some(file) = &self.file
                && changed(self.seen, modified(file))
            {
                self.reload();
            }
        }
        ui.wake_at(self.next_check);
    }

    /// Send `source` to the loader. The pages change when its result
    /// arrives.
    fn submit(&mut self, source: String) {
        self.loader.submit(source, self.file.clone());
    }

    /// Show the loads that finished, oldest first.
    fn receive_loads(&mut self) {
        for done in self.loader.finished() {
            if done.id >= self.accepted_from {
                self.apply(done);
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
        self.file = done.file;
        self.locate_cursor();
    }

    /// Make `new` the document. A page that draws as the page at its
    /// index did keeps its raster.
    fn adopt(&mut self, new: Arc<Loaded>) {
        let old = self.loaded.replace(new.clone());
        let unchanged = |k| old.as_ref().is_some_and(|old| page_unchanged(old, &new, k));
        self.pages.adopt(new.pages.len(), unchanged);
    }

    fn locate_cursor(&mut self) {
        self.highlight = match (&self.loaded, self.cursor) {
            (Some(loaded), Some(cursor)) => layout::place_of(&loaded.pages, cursor),
            _ => None,
        };
    }

    /// Move the highlight to the editor's newest cursor, or drop it
    /// when no editor is linked.
    fn follow_cursor(&mut self) {
        let offset = self.link.as_ref().and_then(Link::cursor);
        if !self.editor.is_linked() {
            if self.cursor.take().is_some() {
                self.highlight = None;
            }
        } else if let Some(offset) = offset {
            self.cursor = Some(offset);
            self.locate_cursor();
        }
    }

    /// Point the editor at the source of the click, or name its line when
    /// there is no editor.
    fn go_to(&mut self, offset: usize) {
        if self.editor.is_linked() {
            self.editor.send(&Outgoing::Goto { offset });
            self.cursor = Some(offset);
            self.locate_cursor();
        } else {
            let (line, _) = falx::lang::line_column(&self.source, offset);
            self.notice = Some(format!("drawn by line {line}"));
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

    /// Build one frame.
    pub fn frame(&mut self, ui: &mut Ui) {
        let start = Instant::now();
        let mut zoom = None;
        for (id, title, chord, step) in ZOOM_COMMANDS {
            if ui.command(id, title, Some(chord)) {
                zoom = Some(step);
            }
        }
        if ui.command("editor.open_neovim", "Edit in neovim", None) {
            self.edit_in_neovim();
        }
        if !self.editor.is_linked() && ui.command("file.open", "Open a document", None) {
            self.picking = true;
        }
        if ui.command("view.pages", "Show or hide the pages sidebar", None) {
            self.sidebar = !self.sidebar;
        }
        if ui.close_requested() {
            self.closing = true;
        }
        if self.link.as_ref().is_some_and(Link::ended) {
            ui.close();
        }
        self.follow_cursor();
        self.receive_loads();
        self.check_disk(ui);
        self.pages.receive(ui);
        let pages = self.loaded.as_ref().map_or(&[][..], |l| &l.pages[..]);
        if let Some(step) = zoom {
            self.pages.step_zoom(step, pages);
        }
        let title = format!("{} - falx", self.name());
        if title != self.title {
            ui.set_title(&title);
            self.title = title;
        }

        let fill = Spec {
            width: Length::Fill(1),
            height: Length::Fill(1),
            ..Spec::default()
        };
        let mut jump = None;
        let mut clicked = None;
        ui.group(fill, |ui| {
            self.bar(ui);
            ui.separator();
            let body = Spec {
                flow: Flow::Row,
                ..fill
            };
            ui.group(body, |ui| {
                if self.sidebar {
                    jump = self.sidebar(ui);
                    ui.separator();
                }
                clicked = self.pages.show(ui, self.loaded.as_ref(), self.highlight);
            });
            self.banner(ui);
        });
        if let Some(loaded) = &self.loaded {
            if let Some(k) = jump {
                self.pages.scroll_to_page(k, &loaded.pages);
            }
            if self.sidebar {
                self.pages.keep_thumbs(loaded, thumb_width(ui));
            }
        }
        if let Some(offset) = clicked {
            self.go_to(offset);
        }
        self.pick(ui);
        if self.closing {
            self.confirm_close(ui);
        }

        let took = start.elapsed();
        if timing::on() && took > SLOW_FRAME {
            eprintln!("frame: {:.1} ms", took.as_secs_f64() * 1e3);
        }
    }

    /// The last error, one line of the source's font to each line of it,
    /// on red, floating over the bottom of the window.
    fn banner(&self, ui: &mut Ui) {
        let Some(error) = &self.error else { return };
        let palette = ui.palette().clone();
        let style = Style::small(&palette);
        let pad = style.px(ui, style.padding);
        let spec = Spec {
            id: ui.id("error"),
            width: Length::Fill(1),
            pad: [pad; 4],
            look: Look {
                fill: Some(palette.red),
                ..Look::default()
            },
            click: true,
            ..Spec::default()
        };
        let over = Spec {
            width: Length::Fill(1),
            height: Length::Fill(1),
            float: Some(Point { x: 0, y: 0 }),
            ..Spec::default()
        };
        ui.group(over, |ui| {
            ui.space(Length::Fill(1));
            ui.group(spec, |ui| {
                for line in error.shown.lines() {
                    ui.leaf(Spec {
                        text: line,
                        width: Length::Text,
                        height: Length::Text,
                        face: Face::Chrome,
                        look: Look {
                            text: Some(palette.background),
                            ..Look::default()
                        },
                        ..Spec::default()
                    });
                }
            });
        });
    }

    fn bar(&mut self, ui: &mut Ui) {
        let style = Style::small(ui.palette());
        let pad = style.px(ui, style.padding);
        let spec = Spec {
            flow: Flow::Row,
            width: Length::Fill(1),
            pad: [pad; 4],
            ..Spec::default()
        };
        ui.group(spec, |ui| {
            let pages = ui.toggle("Pages", &mut self.sidebar);
            ui.tooltip(pages, "show or hide the pages sidebar");
            ui.space(Length::Cells(1));
            if !self.editor.is_linked() {
                if ui.button("Open…").clicked {
                    self.picking = true;
                }
                ui.space(Length::Cells(1));
            }
            ui.label(&self.name());
            ui.space(Length::Cells(2));
            ui.label(&self.pages.zoom_label());
            if self.loader.pending() || self.pages.drawing() {
                ui.space(Length::Cells(2));
                ui.spinner();
            }
            if let Some(notice) = &self.notice {
                ui.space(Length::Cells(2));
                ui.label(notice);
            }
            ui.space(Length::Fill(1));
            let close = ui.icon_button(ui.id("close"), CLOSE_ICON);
            ui.tooltip(close, "close falx-gui");
            if close.clicked {
                self.closing = true;
            }
        });
    }

    /// A thumbnail of each page with its number under it, the one that
    /// fills most of the view selected. The answer is the page clicked,
    /// if one was.
    fn sidebar(&mut self, ui: &mut Ui) -> Option<usize> {
        let pages = self.loaded.as_ref().map_or(&[][..], |l| &l.pages[..]);
        let current = self.pages.current(pages);
        let style = Style::small(ui.palette());
        let pad = style.px(ui, style.padding);
        let width = thumb_width(ui);
        let spec = Spec {
            id: ui.id("sidebar"),
            width: Length::Px(width + 4 * pad),
            height: Length::Fill(1),
            pad: [pad; 4],
            ..Spec::default()
        };
        let mut chosen = None;
        ui.scroll(spec, |ui| {
            for (k, page) in pages.iter().enumerate() {
                ui.keyed(k, |ui| {
                    let card = Spec {
                        id: ui.id("thumb"),
                        width: Length::Fill(1),
                        pad: [pad; 4],
                        radius: style.px(ui, style.row_radius),
                        look: if current == Some(k) {
                            style.selected
                        } else {
                            style.plain
                        },
                        click: true,
                        ..Spec::default()
                    };
                    let mut clicked = false;
                    let signal = ui.group(card, |ui| {
                        clicked = match self.pages.thumb(k) {
                            Some(image) => ui.image(image).clicked,
                            None => {
                                let (width, height) = thumb_size(width, page);
                                ui.leaf(Spec {
                                    width: Length::Px(width),
                                    height: Length::Px(height),
                                    look: Look {
                                        fill: Some(rgba(self.pages.paper())),
                                        ..Look::default()
                                    },
                                    ..Spec::default()
                                });
                                false
                            }
                        };
                        ui.leaf(Spec {
                            text: &(k + 1).to_string(),
                            width: Length::Fill(1),
                            height: Length::Text,
                            align: Align::Center,
                            face: style.face,
                            look: style.plain,
                            ..Spec::default()
                        });
                    });
                    if clicked || signal.clicked {
                        chosen = Some(k);
                    }
                });
            }
        });
        chosen
    }

    /// Open neovim on the file, linked to this viewer over the socket,
    /// or say in the bar why not.
    fn edit_in_neovim(&mut self) {
        let socket = self.link.as_ref().and_then(Link::socket);
        let why_not = match (&self.file, socket) {
            _ if self.stdio => Some("falx-gui runs with --stdio".to_string()),
            _ if self.editor.is_linked() => Some("an editor is linked already".to_string()),
            (None, _) => Some("no file to edit".to_string()),
            (_, None) => Some("falx-gui has no socket for neovim to link to".to_string()),
            (Some(file), Some(socket)) => neovim::open(file, socket).err(),
        };
        self.notice = why_not;
    }

    /// Ask whether to close the viewer, and close it on Close.
    fn confirm_close(&mut self, ui: &mut Ui) {
        let choices = [
            Choice {
                label: "Close",
                destructive: true,
            },
            Choice {
                label: "Keep open",
                destructive: false,
            },
        ];
        let id = ui.id("close dialog");
        if let Some(answer) = ui.dialog(id, "Close falx-gui?", "", &choices) {
            self.closing = false;
            if answer == Answer::Choice(0) {
                ui.close();
            }
        }
    }
}

/// The width of a thumbnail in pixels: `THUMB` scaled to the chrome
/// font's cell, which grows with the window's scale.
fn thumb_width(ui: &Ui) -> i32 {
    let style = Style::small(ui.palette());
    style.px(ui, THUMB)
}

fn rgba(colour: falx::colour::Colour) -> [f32; 4] {
    let channel = |c: u8| c as f32 / 255.0;
    [
        channel(colour.red),
        channel(colour.green),
        channel(colour.blue),
        1.0,
    ]
}

fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// Whether a file seen with modification time `seen` needs reading again
/// now that it has `now`. A file that appears or vanishes has changed.
fn changed(seen: Option<SystemTime>, now: Option<SystemTime>) -> bool {
    seen != now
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
