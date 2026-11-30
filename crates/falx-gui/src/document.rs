//! One document open in the viewer: its file, its source, what loaded
//! from it, and how its pages are shown.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use falx::layout;

use crate::config::Settings;
use crate::load::{Failure, Loaded, read};
use crate::loader::Loader;
use crate::pages::Pages;

/// A document, from a file the viewer watches or from an editor over
/// the link.
pub struct Document {
    /// Whether this stands for no document: the viewer before the first
    /// opens, or with every tab closed.
    pub blank: bool,

    /// Whether this is the document the editor at the link shows.
    pub linked: bool,

    /// The file the source belongs to. Images are read from its folder.
    pub file: Option<PathBuf>,

    /// The text of the last load, good or not.
    pub source: String,

    /// The modification time of `file` when it was last read.
    pub seen: Option<SystemTime>,

    /// The last document that loaded.
    pub loaded: Option<Arc<Loaded>>,

    /// The last failed load, cleared by a good one.
    pub error: Option<Failure>,

    /// The page and the bounds of what the editor's cursor is in.
    pub highlight: Option<(usize, layout::Rect)>,

    pub pages: Pages,
}

impl Document {
    pub fn new(file: Option<PathBuf>, settings: Settings) -> Document {
        Document {
            blank: false,
            linked: false,
            file,
            source: String::new(),
            seen: None,
            loaded: None,
            error: None,
            highlight: None,
            pages: Pages::new(settings),
        }
    }

    pub fn blank(settings: Settings) -> Document {
        Document {
            blank: true,
            ..Document::new(None, settings)
        }
    }

    pub fn name(&self) -> String {
        match &self.file {
            Some(file) => file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            None if self.blank => "no file".into(),
            None => "untitled".into(),
        }
    }

    /// Read the file and send its text to `loader`, or note why it
    /// cannot be read.
    pub fn reload(&mut self, loader: &Loader) {
        let Some(file) = &self.file else { return };
        self.seen = modified(file);
        match read(file) {
            Ok(source) => {
                loader.submit(source, Some(file.clone()));
            }
            Err(failure) => self.error = Some(failure),
        }
    }

    /// Whether the file changed on disk since it was last read.
    pub fn changed_on_disk(&self) -> bool {
        self.file
            .as_deref()
            .is_some_and(|file| changed(self.seen, modified(file)))
    }

    /// Put the highlight over what `cursor` is in, or take it away.
    pub fn locate(&mut self, cursor: Option<usize>) {
        self.highlight = match (&self.loaded, cursor) {
            (Some(loaded), Some(cursor)) => layout::place_of(&loaded.pages, cursor),
            _ => None,
        };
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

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
