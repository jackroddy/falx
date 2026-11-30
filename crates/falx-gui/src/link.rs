//! The messages between falx-gui and an editor: one JSON object per
//! line. An editor that starts falx-gui with `--stdio` writes to its
//! stdin and reads its stdout. Without `--stdio`, falx-gui listens on a
//! Unix socket, and an editor that connects talks over the socket.
//!
//! ```text
//! in   {"type":"text","text":"\\documentclass{article} ...","path":"/a/b.falx"}
//! in   {"type":"cursor","offset":120}
//! out  {"type":"goto","offset":96}
//! out  {"type":"error","offset":40,"message":"unknown command `\\foo`"}
//! out  {"type":"ok"}
//! out  {"type":"open","path":"/a/c.falx"}
//! ```
//!
//! Offsets count bytes from the start of the text. falx-gui closes when
//! stdin closes. When a socket's editor goes, falx-gui follows its files
//! on disk again and waits for the next editor.
//!
//! falx-gui keeps each path the editor sends in a tab of its own. An
//! `open` asks the editor to show the file of the tab the person
//! switched to and send its text.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::loader::Queue;
use crate::wake::Wake;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Incoming {
    /// The whole source, and the file it belongs to if it has one.
    Text { text: String, path: Option<String> },
    /// Where the editor's cursor is.
    Cursor { offset: usize },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Outgoing {
    /// Put the editor's cursor here.
    Goto { offset: usize },
    /// The source has this error.
    Error { offset: usize, message: String },
    /// The source has no error.
    Ok,
    /// Show this file, and send its text in place of the text sent so
    /// far.
    Open { path: String },
}

/// The editor linked now, if one is, shared by the window and the
/// threads that answer it.
#[derive(Clone, Default)]
pub struct Editor(Arc<Mutex<Option<Out>>>);

/// The way to an editor's end of the link.
enum Out {
    Stdout,
    Socket(UnixStream),
}

impl Editor {
    /// Write `message` to the editor linked now, if one is.
    pub fn send(&self, message: &Outgoing) {
        let Ok(line) = serde_json::to_string(message) else {
            return;
        };
        let _ = match &*self.0.lock().unwrap() {
            Some(Out::Stdout) => write_line(&mut io::stdout().lock(), &line),
            Some(Out::Socket(stream)) => write_line(&mut &*stream, &line),
            None => Ok(()),
        };
    }

    pub fn is_linked(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    fn set(&self, out: Option<Out>) {
        *self.0.lock().unwrap() = out;
    }
}

fn write_line(out: &mut impl Write, line: &str) -> io::Result<()> {
    writeln!(out, "{line}")?;
    out.flush()
}

/// The link to an editor: over stdin and stdout, or over a socket that
/// takes one editor at a time.
pub struct Link {
    cursors: Receiver<usize>,

    /// Whether stdin has ended.
    ended: Arc<AtomicBool>,

    /// The socket's path, removed when the link is dropped.
    socket: Option<PathBuf>,
}

impl Link {
    /// Read stdin on a thread of its own, with `editor` linked to stdout.
    /// A text goes to `queue`, and the loader answers it. A cursor goes
    /// to the window, with a call to `wake`. At the end of stdin, `ended`
    /// turns true and `wake` is called.
    pub fn stdio(wake: Wake, queue: Queue, editor: Editor) -> Self {
        editor.set(Some(Out::Stdout));
        let (tx, cursors) = channel();
        let ended = Arc::new(AtomicBool::new(false));
        let ended_by_thread = ended.clone();
        thread::spawn(move || {
            read(io::stdin().lock(), &queue, &tx, &wake);
            ended_by_thread.store(true, Ordering::Release);
            wake();
        });
        Link {
            cursors,
            ended,
            socket: None,
        }
    }

    /// Listen on a socket at `path` on a thread of its own, taking one
    /// editor at a time and linking `editor` to it. Its messages go where
    /// those of stdin go in `stdio`. When it goes, `editor` is unlinked
    /// and `wake` called. A socket left at `path` is replaced.
    pub fn listen(wake: Wake, queue: Queue, editor: Editor, path: PathBuf) -> io::Result<Self> {
        if let Some(dir) = path.parent() {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let (tx, cursors) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let Ok(writer) = stream.try_clone() else {
                    continue;
                };
                editor.set(Some(Out::Socket(writer)));
                wake();
                let open = read(BufReader::new(stream), &queue, &tx, &wake);
                editor.set(None);
                wake();
                if !open {
                    return;
                }
            }
        });
        Ok(Link {
            cursors,
            ended: Arc::new(AtomicBool::new(false)),
            socket: Some(path),
        })
    }

    /// The newest cursor that arrived since the last call.
    pub fn cursor(&self) -> Option<usize> {
        self.cursors.try_iter().last()
    }

    /// Whether stdin has ended. Always false for a socket.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// The path of the socket an editor connects to.
    pub fn socket(&self) -> Option<&Path> {
        self.socket.as_deref()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(path) = &self.socket {
            let _ = fs::remove_file(path);
        }
    }
}

/// Pass on each message read from `lines` until it ends: a text to
/// `queue`, a cursor to `cursors`. A line that is not a message is
/// skipped. False once the window has gone.
fn read(lines: impl BufRead, queue: &Queue, cursors: &Sender<usize>, wake: &Wake) -> bool {
    for line in lines.lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Incoming>(&line) {
            Ok(Incoming::Text { text, path }) => {
                let file = path.filter(|p| !p.is_empty()).map(PathBuf::from);
                queue.submit(text, file);
            }
            Ok(Incoming::Cursor { offset }) => {
                if cursors.send(offset).is_err() {
                    return false;
                }
                wake();
            }
            Err(_) => {}
        }
    }
    true
}

/// The socket path for the falx-gui of process `pid`: in a `falx`
/// folder of `runtime`, `$XDG_RUNTIME_DIR`, or without one, in a folder
/// of the temporary folder named for `user`.
pub fn socket_path(runtime: Option<&OsStr>, user: Option<&OsStr>, pid: u32) -> PathBuf {
    let dir = match runtime.filter(|r| !r.is_empty()) {
        Some(runtime) => Path::new(runtime).join("falx"),
        None => {
            let user = user.map_or("user".into(), OsStr::to_string_lossy);
            std::env::temp_dir().join(format!("falx-{user}"))
        }
    };
    dir.join(format!("{pid}.sock"))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::loader::Loader;

    #[test]
    fn messages_read_and_write_as_tagged_json() {
        let text: Incoming =
            serde_json::from_str(r#"{"type":"text","text":"a\\b","path":null,"tick":3}"#).unwrap();
        assert_eq!(
            text,
            Incoming::Text {
                text: "a\\b".into(),
                path: None
            }
        );
        let named: Incoming =
            serde_json::from_str(r#"{"type":"text","text":"","path":"/a.falx"}"#).unwrap();
        assert_eq!(
            named,
            Incoming::Text {
                text: "".into(),
                path: Some("/a.falx".into())
            }
        );
        let cursor: Incoming = serde_json::from_str(r#"{"type":"cursor","offset":3}"#).unwrap();
        assert_eq!(cursor, Incoming::Cursor { offset: 3 });
        assert_eq!(
            serde_json::to_string(&Outgoing::Goto { offset: 9 }).unwrap(),
            r#"{"type":"goto","offset":9}"#
        );
        assert_eq!(
            serde_json::to_string(&Outgoing::Ok).unwrap(),
            r#"{"type":"ok"}"#
        );
        let error = Outgoing::Error {
            offset: 4,
            message: "no `\\foo`".into(),
        };
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"type":"error","offset":4,"message":"no `\\foo`"}"#
        );
        let open = Outgoing::Open {
            path: "/a/c.falx".into(),
        };
        assert_eq!(
            serde_json::to_string(&open).unwrap(),
            r#"{"type":"open","path":"/a/c.falx"}"#
        );
    }

    fn wait_until(done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn an_editor_on_the_socket_is_answered_without_a_frame_and_can_leave() {
        let path = std::env::temp_dir().join(format!("falx-gui-test-{}.sock", std::process::id()));
        let editor = Editor::default();
        let loader = Loader::start(Arc::new(|| {}), editor.clone());
        let link = Link::listen(
            Arc::new(|| {}),
            loader.queue(),
            editor.clone(),
            path.clone(),
        )
        .unwrap();
        assert!(!editor.is_linked());

        for _ in 0..2 {
            let stream = UnixStream::connect(&path).unwrap();
            let mut answers = BufReader::new(stream.try_clone().unwrap());
            let mut ask = |text: &str| {
                let message = serde_json::json!({"type": "text", "text": text, "path": ""});
                writeln!(&stream, "{message}").unwrap();
                let mut line = String::new();
                answers.read_line(&mut line).unwrap();
                line
            };
            let error: serde_json::Value = serde_json::from_str(&ask("\\nope\n")).unwrap();
            assert_eq!(error["type"], "error");
            assert!(editor.is_linked());
            let good = "\\documentclass{article}\n\\begin{document}\nHi.\n\\end{document}\n";
            assert_eq!(ask(good), "{\"type\":\"ok\"}\n");

            drop(answers);
            drop(stream);
            wait_until(|| !editor.is_linked());
        }

        drop(link);
        assert!(!path.exists(), "the socket goes with the link");
    }

    #[test]
    fn the_socket_lives_in_a_falx_folder_of_the_runtime_folder() {
        let path = socket_path(Some(OsStr::new("/run/user/1000")), None, 42);
        assert_eq!(path, Path::new("/run/user/1000/falx/42.sock"));
        let fallback = socket_path(Some(OsStr::new("")), Some(OsStr::new("ann")), 42);
        assert_eq!(fallback, std::env::temp_dir().join("falx-ann/42.sock"));
    }
}
