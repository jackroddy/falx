//! The window: a bar, a tab for each document, and a column of pages
//! that follows a file on disk or the source an editor sends.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::config::Settings;
use falx::layout;
use una::{
    Align, Answer, Choice, Face, Flow, Length, Look, PickFile, PickMode, Picked, Point, Spec,
    Style, Ui,
};

use crate::document::Document;
use crate::link::{Editor, Link, Outgoing};
use crate::load::Loaded;
use crate::loader::{Done, Loader};
use crate::neovim;
use crate::pages::{Pane, Zoom, thumb_size};
use crate::tabs;
use crate::timing;
use crate::wake::Wake;

/// How often the files are checked for a change, in milliseconds.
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
    /// The link an editor sends the source over: stdin with `--stdio`,
    /// else a socket, or nothing when the socket could not be made.
    link: Option<Link>,

    /// The editor linked now. While one is, no file is checked.
    editor: Editor,

    /// Whether falx-gui runs with `--stdio`, and so never follows a file.
    stdio: bool,

    /// The colours each document's pages are drawn in.
    settings: Settings,

    /// The documents open, one to a tab.
    docs: Vec<Document>,

    /// The index in `docs` of the document shown.
    active: usize,

    /// The editor's cursor, as a byte offset into the linked document's
    /// source.
    cursor: Option<usize>,

    /// The line a click on the render found when the editor does not
    /// show the document, or why "Edit in neovim" did not open neovim.
    notice: Option<String>,

    /// When the files are next checked, in the milliseconds of
    /// `Ui::now_ms`.
    next_check: u64,

    /// The thread that loads documents.
    loader: Loader,

    /// The raster threads and the surface, shared by every document.
    pane: Pane,

    title: String,

    /// What the open dialog asks to close.
    closing: Option<Closing>,

    /// Whether the sidebar of pages shows.
    sidebar: bool,

    /// Whether the file picker shows.
    picking: bool,
}

/// What the dialog that asks before closing is about.
#[derive(Clone, Copy)]
enum Closing {
    /// The viewer's window.
    Window,
    /// The tab at this index.
    Tab(usize),
}

impl App {
    /// The window's state, with pages drawn in `settings`. With `stdio`,
    /// the source comes from an editor on stdin, and `files` are ignored.
    /// Without it, each of `files` opens in a tab, the last one shown,
    /// and an editor can link over the socket at `socket`.
    pub fn new(
        wake: Wake,
        files: Vec<PathBuf>,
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
            link,
            editor,
            stdio,
            settings,
            docs: vec![Document::blank(settings)],
            active: 0,
            cursor: None,
            notice: None,
            next_check: 0,
            loader,
            pane: Pane::start(wake, settings),
            title: String::new(),
            closing: None,
            sidebar: false,
            picking: false,
        };
        if !stdio {
            for file in files {
                app.open(file);
            }
            app.picking = app.docs[app.active].blank;
        }
        app
    }

    /// The document shown.
    fn doc(&self) -> &Document {
        &self.docs[self.active]
    }

    /// Show the file picker while `picking`, and open the file it
    /// answers with.
    fn pick(&mut self, ui: &mut Ui) {
        if !self.picking {
            return;
        }
        let folder = (self.doc().file.as_deref().and_then(Path::parent))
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

    /// Show `file` in its tab, or in a new tab when none has it.
    fn open(&mut self, file: PathBuf) {
        // the editor names a file by its absolute path, so a file
        // named here relative to the working folder finds its tab
        // when the editor sends its text
        let file = std::path::absolute(&file).unwrap_or(file);
        let i = match tabs::find(&self.docs, Some(&file)) {
            Some(i) => i,
            None => {
                let mut doc = Document::new(Some(file), self.settings);
                doc.reload(&self.loader);
                tabs::add(&mut self.docs, doc)
            }
        };
        self.activate(i);
    }

    /// Show the document in tab `i`.
    fn activate(&mut self, i: usize) {
        if i != self.active {
            self.active = i;
            self.shown_changed();
        }
    }

    /// Clear the bar's notice and the pane for the document now shown,
    /// and with an editor linked, ask it to show the document's file
    /// when it shows another.
    fn shown_changed(&mut self) {
        self.notice = None;

        // the raster threads draw for the shown document alone
        self.pane.begin();
        let doc = &mut self.docs[self.active];
        doc.pages.forget_laid();
        if self.editor.is_linked()
            && !doc.linked
            && let Some(file) = &doc.file
        {
            self.editor.send(&Outgoing::Open {
                path: file.to_string_lossy().into_owned(),
            });
        }
    }

    /// Close tab `i`.
    fn close_tab(&mut self, i: usize) {
        let shown = i == self.active;
        let blank = Document::blank(self.settings);
        self.active = tabs::close(&mut self.docs, self.active, i, blank);
        if shown {
            self.shown_changed();
        }
    }

    /// Read each file again that changed since the last check, unless an
    /// editor is linked, and ask for a frame at the next check.
    fn check_disk(&mut self, ui: &mut Ui) {
        if self.editor.is_linked() || self.docs.iter().all(|d| d.file.is_none()) {
            return;
        }
        let now = ui.now_ms();
        if now >= self.next_check {
            self.next_check = now + DISK_CHECK;
            for doc in &mut self.docs {
                if doc.changed_on_disk() {
                    doc.reload(&self.loader);
                }
            }
        }
        ui.wake_at(self.next_check);
    }

    /// Show the loads that finished, oldest first, each in the tab of
    /// its file. A load of the editor's source links its tab, and opens
    /// one when none has its file. Any other load whose tab has closed
    /// is dropped.
    fn receive_loads(&mut self) {
        for done in self.loader.finished() {
            let file = done.file.as_deref();
            let i = if done.from_editor {
                self.link_to(file)
            } else {
                match tabs::find(&self.docs, file) {
                    Some(i) => i,
                    None => continue,
                }
            };
            self.apply(i, done);
        }
    }

    /// The tab of the editor's source of `file`. A file other than the
    /// linked one means the editor moved, and its tab is linked and
    /// shown, opened when no tab has it.
    fn link_to(&mut self, file: Option<&Path>) -> usize {
        let linked = self.docs.iter().position(|d| d.linked);
        if let Some(i) = linked
            && self.docs[i].file.as_deref() == file
        {
            return i;
        }
        if let Some(i) = linked {
            self.docs[i].linked = false;
            self.docs[i].highlight = None;
        }
        let i = tabs::find(&self.docs, file).unwrap_or_else(|| {
            let doc = Document::new(file.map(Path::to_path_buf), self.settings);
            tabs::add(&mut self.docs, doc)
        });
        self.docs[i].linked = true;
        self.activate(i);
        i
    }

    /// Show a loaded document in tab `i`, or keep its last pages and
    /// note the error.
    fn apply(&mut self, i: usize, done: Done) {
        let shown = i == self.active;
        let doc = &mut self.docs[i];
        match done.outcome {
            Ok(loaded) => {
                let new = Arc::new(loaded);
                let old = doc.loaded.replace(new.clone());
                let unchanged = |k| old.as_ref().is_some_and(|old| page_unchanged(old, &new, k));
                doc.pages.adopt(new.pages.len(), unchanged);
                if shown {
                    // the requests drawn so far are of the old load
                    self.pane.begin();
                    self.notice = None;
                }
                doc.error = None;
            }
            Err(failure) => doc.error = Some(failure),
        }
        doc.source = done.source;
        if doc.linked {
            doc.locate(self.cursor);
        }
    }

    /// Move the highlight of the linked document to the editor's newest
    /// cursor. Once the editor has gone, drop the highlight and the link,
    /// and read every file again at the next check.
    fn follow_cursor(&mut self) {
        let offset = self.link.as_ref().and_then(Link::cursor);
        if !self.editor.is_linked() {
            self.cursor = None;
            if self.docs.iter().any(|d| d.linked) {
                for doc in &mut self.docs {
                    doc.linked = false;
                    doc.highlight = None;

                    // the editor's text can differ from the file
                    doc.seen = None;
                }
            }
        } else if let Some(offset) = offset {
            self.cursor = Some(offset);
            if let Some(doc) = self.docs.iter_mut().find(|d| d.linked) {
                doc.locate(self.cursor);
            }
        }
    }

    /// Point the editor at the source of the click, or name its line when
    /// the editor does not show the document.
    fn go_to(&mut self, offset: usize) {
        let doc = &mut self.docs[self.active];
        if self.editor.is_linked() && doc.linked {
            self.editor.send(&Outgoing::Goto { offset });
            self.cursor = Some(offset);
            doc.locate(self.cursor);
        } else {
            let (line, _) = falx::lang::line_column(&doc.source, offset);
            self.notice = Some(format!("drawn by line {line}"));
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
            self.closing = Some(Closing::Window);
        }
        if self.link.as_ref().is_some_and(Link::ended) {
            ui.close();
        }

        // the loads first, so a load of the editor's that arrived
        // after the editor went is unlinked in this frame
        self.receive_loads();
        self.follow_cursor();
        self.check_disk(ui);
        let doc = &mut self.docs[self.active];
        doc.pages.receive(ui, &mut self.pane);
        let pages = doc.loaded.as_ref().map_or(&[][..], |l| &l.pages[..]);
        if let Some(step) = zoom {
            doc.pages.step_zoom(step, pages);
        }
        let title = format!("{} - falx", doc.name());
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
            self.tabs(ui);
            ui.separator();
            let body = Spec {
                flow: Flow::Row,
                ..fill
            };
            ui.group(body, |ui| {
                let doc = &mut self.docs[self.active];
                let (loaded, highlight) = (doc.loaded.as_ref(), doc.highlight);
                clicked = doc.pages.show(ui, &mut self.pane, loaded, highlight);
                if self.sidebar {
                    let over = Spec {
                        id: ui.id("sidebar-over"),
                        flow: Flow::Row,
                        height: Length::Fill(1),
                        float: Some(Point { x: 0, y: 0 }),
                        look: Look {
                            fill: Some(ui.palette().background),
                            ..Look::default()
                        },
                        click: true,
                        ..Spec::default()
                    };
                    ui.group(over, |ui| {
                        jump = self.sidebar(ui);
                        ui.separator();
                    });
                }
            });
            self.banner(ui);
        });
        let doc = &mut self.docs[self.active];
        if let Some(loaded) = &doc.loaded {
            if let Some(k) = jump {
                doc.pages.scroll_to_page(k, &loaded.pages);
            }
            if self.sidebar {
                doc.pages
                    .keep_thumbs(&mut self.pane, loaded, thumb_width(ui));
            }
        }
        if let Some(offset) = clicked {
            self.go_to(offset);
        }
        self.pick(ui);
        self.confirm_close(ui);

        let took = start.elapsed();
        if timing::on() && took > SLOW_FRAME {
            eprintln!("frame: {:.1} ms", took.as_secs_f64() * 1e3);
        }
    }

    /// The shown document's last error, one line of the source's font to
    /// each line of it, on red, floating over the bottom of the window.
    fn banner(&self, ui: &mut Ui) {
        let Some(error) = &self.doc().error else {
            return;
        };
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
            let doc = &self.docs[self.active];
            ui.label(&doc.name());
            ui.space(Length::Cells(2));
            ui.label(&doc.pages.zoom_label());
            if self.loader.pending() || self.pane.drawing() {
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
                self.closing = Some(Closing::Window);
            }
        });
    }

    /// One tab for each document open, by its file's name, with a close
    /// mark that asks to close it, and the file's path in a tooltip. A
    /// click on a tab shows its document. The blank document has no tab.
    fn tabs(&mut self, ui: &mut Ui) {
        let bar = Spec {
            flow: Flow::Row,
            width: Length::Fill(1),
            ..Spec::default()
        };
        ui.group(bar, |ui| {
            // a tab laid out in a clipped box of no width:
            // it draws nothing and takes no click, but holds the bar
            // at a tab's height with no tab open, so the pages stay
            // put when the first one opens
            let hidden = Spec {
                width: Length::Px(0),
                clip: true,
                ..Spec::default()
            };
            ui.group(hidden, |ui| {
                ui.tabs(ui.id("tab-height"), &[""], &mut 0, true);
            });
            self.tab_strip(ui);
        });
    }

    fn tab_strip(&mut self, ui: &mut Ui) {
        let open: Vec<usize> = (0..self.docs.len())
            .filter(|&i| !self.docs[i].blank)
            .collect();
        if open.is_empty() {
            return;
        }
        let names: Vec<String> = open.iter().map(|&i| self.docs[i].name()).collect();
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut shown = open.iter().position(|&i| i == self.active).unwrap_or(0);
        let signal = ui.tabs(ui.id("tabs"), &labels, &mut shown, true);
        if let Some((tab, pill)) = signal.hovered
            && let Some(file) = &self.docs[open[tab]].file
        {
            ui.tooltip(pill, &file.to_string_lossy());
        }
        if let Some(closed) = signal.closed {
            self.closing = Some(Closing::Tab(open[closed]));
        } else if open[shown] != self.active {
            self.activate(open[shown]);
        }
    }

    /// A thumbnail of each page with its number under it, the one that
    /// fills most of the view selected. The answer is the page clicked,
    /// if one was.
    fn sidebar(&self, ui: &mut Ui) -> Option<usize> {
        let doc = self.doc();
        let pages = doc.loaded.as_ref().map_or(&[][..], |l| &l.pages[..]);
        let current = doc.pages.current(pages);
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
                        clicked = match doc.pages.thumb(k) {
                            Some(image) => ui.image(image).clicked,
                            None => {
                                let (width, height) = thumb_size(width, page);
                                ui.leaf(Spec {
                                    width: Length::Px(width),
                                    height: Length::Px(height),
                                    look: Look {
                                        fill: Some(rgba(doc.pages.paper())),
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

    /// Open neovim on the shown document's file, linked to this viewer
    /// over the socket, or say in the bar why not.
    fn edit_in_neovim(&mut self) {
        let socket = self.link.as_ref().and_then(Link::socket);
        let why_not = match (&self.doc().file, socket) {
            _ if self.stdio => Some("falx-gui runs with --stdio".to_string()),
            _ if self.editor.is_linked() => Some("an editor is linked already".to_string()),
            (None, _) => Some("no file to edit".to_string()),
            (_, None) => Some("falx-gui has no socket for neovim to link to".to_string()),
            (Some(file), Some(socket)) => neovim::open(file, socket).err(),
        };
        self.notice = why_not;
    }

    /// Ask whether to close what `closing` names, and close it on Close.
    fn confirm_close(&mut self, ui: &mut Ui) {
        let Some(closing) = self.closing else { return };
        let question = match closing {
            Closing::Window => "Close falx-gui?".to_string(),
            Closing::Tab(i) => format!("Close {}?", self.docs[i].name()),
        };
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
        let Some(answer) = ui.dialog(id, &question, "", &choices) else {
            return;
        };
        self.closing = None;
        match closing {
            Closing::Window if answer == Answer::Choice(0) => ui.close(),
            Closing::Tab(i) if answer == Answer::Choice(0) => self.close_tab(i),
            _ => {}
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
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    use super::*;

    /// A source that loads, or with `bad`, one with a command falx does
    /// not know.
    fn source(bad: bool) -> &'static str {
        if bad {
            "\\documentclass{article}\n\\begin{document}\n\\nope\n\\end{document}\n"
        } else {
            "\\documentclass{article}\n\\begin{document}\nHi.\n\\end{document}\n"
        }
    }

    /// Send the text of `path` over `stream` and give the answer.
    fn send_text(
        stream: &UnixStream,
        answers: &mut impl BufRead,
        text: &str,
        path: &str,
    ) -> String {
        let message = serde_json::json!({"type": "text", "text": text, "path": path});
        writeln!(&*stream, "{message}").unwrap();
        let mut line = String::new();
        answers.read_line(&mut line).unwrap();
        line
    }

    /// Take loads until `done` holds of `app`.
    fn receive_until(app: &mut App, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(app) {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
            app.receive_loads();
        }
    }

    #[test]
    fn the_text_of_a_second_file_opens_and_links_a_second_tab() {
        let socket =
            std::env::temp_dir().join(format!("falx-gui-test-tabs-{}.sock", std::process::id()));
        let mut app = App::new(
            Arc::new(|| {}),
            Vec::new(),
            false,
            socket.clone(),
            Settings::default(),
        );
        assert!(app.doc().blank);

        let stream = UnixStream::connect(&socket).unwrap();
        let mut answers = BufReader::new(stream.try_clone().unwrap());
        let answer = send_text(&stream, &mut answers, source(true), "/a/one.falx");
        assert!(answer.contains("\"error\""), "{answer}");
        receive_until(&mut app, |app| !app.doc().blank);
        assert_eq!(app.docs.len(), 1);
        assert!(app.docs[0].linked);
        assert!(app.docs[0].error.is_some());

        let answer = send_text(&stream, &mut answers, source(false), "/a/two.falx");
        assert_eq!(answer, "{\"type\":\"ok\"}\n");
        receive_until(&mut app, |app| {
            app.docs.len() == 2 && app.docs[1].loaded.is_some()
        });
        assert_eq!(app.active, 1);
        assert_eq!(app.docs[1].file.as_deref(), Some(Path::new("/a/two.falx")));
        assert!(app.docs[1].linked && app.docs[1].error.is_none());
        let first = &app.docs[0];
        assert!(!first.linked);
        assert_eq!(first.file.as_deref(), Some(Path::new("/a/one.falx")));
        assert_eq!(first.source, source(true));
        assert!(first.error.is_some());

        // back to the first file, its tab is shown and linked again
        // and no third tab opens
        send_text(&stream, &mut answers, source(false), "/a/one.falx");
        receive_until(&mut app, |app| app.docs[0].error.is_none());
        assert_eq!((app.docs.len(), app.active), (2, 0));
        assert!(app.docs[0].linked && !app.docs[1].linked);

        drop(app);
        assert!(!socket.exists());
    }

    #[test]
    fn each_file_named_opens_in_one_tab_with_the_last_named_shown() {
        let socket =
            std::env::temp_dir().join(format!("falx-gui-test-files-{}.sock", std::process::id()));
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let [a, b] = ["figures.falx", "paper.falx"].map(|f| examples.join(f));
        let files = vec![a.clone(), b.clone(), a.clone()];
        let app = App::new(Arc::new(|| {}), files, false, socket, Settings::default());
        let open: Vec<_> = app.docs.iter().filter_map(|d| d.file.clone()).collect();
        assert_eq!(open, [a, b]);
        assert_eq!(app.active, 0);
        assert!(!app.picking);
    }
}
