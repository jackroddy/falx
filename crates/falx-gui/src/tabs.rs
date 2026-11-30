//! The bookkeeping of the documents open in tabs: which tab holds a
//! file, where a new document goes, and which tab is shown after one
//! closes.

use std::path::Path;

use crate::document::Document;

/// The index of the document in `docs` whose file is `path`, or of an
/// untitled document when `path` is `None`.
pub fn find(docs: &[Document], path: Option<&Path>) -> Option<usize> {
    docs.iter()
        .position(|d| !d.blank && d.file.as_deref() == path)
}

/// Add `doc` to `docs` and give its index. It takes the place of a blank
/// document, and goes after the last tab otherwise.
pub fn add(docs: &mut Vec<Document>, doc: Document) -> usize {
    if let [only] = &mut docs[..]
        && only.blank
    {
        *only = doc;
        return 0;
    }
    docs.push(doc);
    docs.len() - 1
}

/// Close the tab at `closed`, and give the index of the tab shown after
/// it when the one at `active` was shown. Closing the shown tab shows
/// the tab that takes its place, or the last tab when it was the last.
/// Closing the only tab leaves `blank`.
pub fn close(docs: &mut Vec<Document>, active: usize, closed: usize, blank: Document) -> usize {
    docs.remove(closed);
    if docs.is_empty() {
        docs.push(blank);
        return 0;
    }
    if closed < active {
        active - 1
    } else {
        active.min(docs.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::config::Settings;

    fn at(path: &str) -> Document {
        Document::new(Some(PathBuf::from(path)), Settings::default())
    }

    fn untitled() -> Document {
        Document::new(None, Settings::default())
    }

    fn blank() -> Document {
        Document::blank(Settings::default())
    }

    fn paths(docs: &[Document]) -> Vec<Option<&str>> {
        docs.iter()
            .map(|d| d.file.as_deref().and_then(Path::to_str))
            .collect()
    }

    #[test]
    fn the_first_document_takes_the_blank_ones_place() {
        let mut docs = vec![blank()];
        assert_eq!(find(&docs, None), None);
        assert_eq!(add(&mut docs, at("/a.falx")), 0);
        assert_eq!(add(&mut docs, at("/b.falx")), 1);
        assert_eq!(paths(&docs), [Some("/a.falx"), Some("/b.falx")]);
    }

    #[test]
    fn a_document_is_found_by_its_file() {
        let mut docs = vec![at("/a.falx"), at("/b.falx")];
        assert_eq!(find(&docs, Some(Path::new("/b.falx"))), Some(1));
        assert_eq!(find(&docs, Some(Path::new("/c.falx"))), None);
        assert_eq!(find(&docs, None), None);
        add(&mut docs, untitled());
        assert_eq!(find(&docs, None), Some(2));
    }

    #[test]
    fn closing_a_tab_keeps_the_shown_document_shown() {
        let mut docs = vec![at("/a.falx"), at("/b.falx"), at("/c.falx")];
        assert_eq!(close(&mut docs, 2, 0, blank()), 1);
        assert_eq!(paths(&docs), [Some("/b.falx"), Some("/c.falx")]);
        let mut docs = vec![at("/a.falx"), at("/b.falx"), at("/c.falx")];
        assert_eq!(close(&mut docs, 0, 2, blank()), 0);
    }

    #[test]
    fn closing_the_shown_tab_shows_the_next_or_else_the_last() {
        let mut docs = vec![at("/a.falx"), at("/b.falx"), at("/c.falx")];
        assert_eq!(close(&mut docs, 1, 1, blank()), 1);
        assert_eq!(paths(&docs), [Some("/a.falx"), Some("/c.falx")]);
        assert_eq!(close(&mut docs, 1, 1, blank()), 0);
        assert_eq!(paths(&docs), [Some("/a.falx")]);
    }

    #[test]
    fn closing_the_last_tab_leaves_a_blank_document() {
        let mut docs = vec![at("/a.falx")];
        assert_eq!(close(&mut docs, 0, 0, blank()), 0);
        assert!(docs.len() == 1 && docs[0].blank);
        assert_eq!(add(&mut docs, at("/b.falx")), 0);
        assert_eq!(paths(&docs), [Some("/b.falx")]);
    }
}
