//! The messages between falx-gui and an editor that started it with
//! `--stdio`: one JSON object per line, on stdin into falx-gui and on
//! stdout out of it.
//!
//! ```text
//! in   {"type":"text","text":"\\documentclass{article} ...","path":"/a/b.falx"}
//! in   {"type":"cursor","offset":120}
//! out  {"type":"goto","offset":96}
//! out  {"type":"error","offset":40,"message":"unknown command `\\foo`"}
//! out  {"type":"ok"}
//! ```
//!
//! Offsets count bytes from the start of the text. falx-gui exits when
//! stdin closes.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::loader::{Job, Queue};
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
}

/// The editor's cursor, as it reaches the window.
pub struct Link {
    cursors: Receiver<usize>,
}

impl Link {
    /// Read stdin on a thread of its own. A text goes to `queue`, and the
    /// loader answers it. A cursor goes to the window, with a call to
    /// `wake`. A line that is not a message is skipped. The end of stdin
    /// ends the process with status 0.
    pub fn start(wake: Wake, queue: Queue) -> Self {
        let (tx, cursors) = channel();
        thread::spawn(move || {
            let mut id = 0;
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<Incoming>(&line) {
                    Ok(Incoming::Text { text, path }) => {
                        id += 1;
                        queue.submit(Job {
                            id,
                            source: text,
                            file: path.filter(|p| !p.is_empty()).map(PathBuf::from),
                        });
                    }
                    Ok(Incoming::Cursor { offset }) => {
                        let _ = tx.send(offset);
                        wake();
                    }
                    Err(_) => {}
                }
            }

            // una runs no frame while the compositor hides the
            // window (una-a928af), so the window cannot close itself.
            // _exit, as process::exit can tear down EGL under a frame
            // in progress, and the window's thread then panics
            //
            // SAFETY: _exit takes no pointers and does not return
            unsafe { libc::_exit(0) }
        });
        Link { cursors }
    }

    /// The newest cursor that arrived since the last call.
    pub fn cursor(&self) -> Option<usize> {
        self.cursors.try_iter().last()
    }
}

/// Write `message` to the editor.
pub fn send(message: &Outgoing) {
    let Ok(line) = serde_json::to_string(message) else {
        return;
    };
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
