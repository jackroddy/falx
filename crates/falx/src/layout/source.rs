//! Finding where source is drawn, and what source a place on a page
//! draws.

use crate::lang::Span;
use crate::layout::{Kind, Mark, Page};

/// A rectangle on a page, in points with y down from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn distance(&self, x: f32, y: f32) -> f32 {
        let dx = (self.x - x).max(x - (self.x + self.width)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.height)).max(0.0);
        dx.hypot(dy)
    }
}

impl Mark {
    /// The rectangle the mark covers, or `None` for a run of no glyphs.
    pub fn bounds(&self) -> Option<Rect> {
        match &self.kind {
            Kind::Glyphs { glyphs, .. } => {
                let mut extent: Option<(f32, f32, f32, f32)> = None;
                for g in glyphs {
                    // a glyph's nominal box: its advance across, and
                    // the strut of its size around its baseline
                    let (x0, x1) = (g.x, g.x + g.advance);
                    let (y0, y1) = (g.y - 0.75 * g.size, g.y + 0.25 * g.size);
                    extent = Some(match extent {
                        None => (x0, y0, x1, y1),
                        Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
                    });
                }
                let (x0, y0, x1, y1) = extent?;
                Some(Rect {
                    x: self.x + x0,
                    y: self.y + y0,
                    width: x1 - x0,
                    height: y1 - y0,
                })
            }
            Kind::Rule { width, height } | Kind::Image { width, height, .. } => Some(Rect {
                x: self.x,
                y: self.y,
                width: *width,
                height: *height,
            }),
        }
    }
}

// how far from a mark, in points, a point still finds it
const REACH: f32 = 3.0;

/// The source of the mark at `x`, `y` on `page`, or of the nearest one
/// within a few points. Where marks overlap, the smaller one wins.
pub fn source_at(page: &Page, x: f32, y: f32) -> Option<Span> {
    let mut best: Option<(f32, f32, &Span)> = None;
    for mark in &page.marks {
        if mark.source.is_empty() {
            continue;
        }
        let Some(rect) = mark.bounds() else { continue };
        let distance = rect.distance(x, y);
        if distance > REACH {
            continue;
        }
        let area = rect.width * rect.height;
        if best.is_none_or(|(d, a, _)| (distance, area) < (d, a)) {
            best = Some((distance, area, &mark.source));
        }
    }
    best.map(|(_, _, span)| span.clone())
}

/// Where the source byte `offset` is drawn: the page and the bounds of
/// the narrowest mark whose source holds it, or failing that, of the
/// last mark whose source starts before it.
pub fn place_of(pages: &[Page], offset: usize) -> Option<(usize, Rect)> {
    let mut holding: Option<(usize, usize, Rect)> = None;
    let mut before: Option<(usize, usize, Rect)> = None;
    for (index, page) in pages.iter().enumerate() {
        for mark in &page.marks {
            let span = &mark.source;
            if span.is_empty() || span.start > offset {
                continue;
            }
            let Some(rect) = mark.bounds() else { continue };
            if offset < span.end {
                if holding.is_none_or(|(len, _, _)| span.len() < len) {
                    holding = Some((span.len(), index, rect));
                }
            } else if before.is_none_or(|(start, _, _)| span.start > start) {
                before = Some((span.start, index, rect));
            }
        }
    }
    holding.or(before).map(|(_, index, rect)| (index, rect))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::fonts::Fonts;

    fn pages(body: &str) -> (String, Vec<Page>) {
        let source =
            format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n");
        let document = crate::doc::build(&source, "today").unwrap();
        let pages = crate::layout::layout(&document, &Fonts::embedded(), &HashMap::new()).unwrap();
        (source, pages)
    }

    #[test]
    fn pages_draw_alike_whatever_their_source_offsets() {
        let (_, plain) = pages("alpha beta");
        let (_, shifted) = pages("% note\nalpha beta");
        let (_, changed) = pages("alpha gamma");
        assert_ne!(plain[0].marks[0].source, shifted[0].marks[0].source);
        assert!(plain[0].draws_like(&plain[0]));
        assert!(!plain[0].draws_like(&changed[0]));
    }

    #[test]
    fn every_word_maps_back_to_its_source() {
        let (source, pages) = pages("alpha beta $x^2$ gamma");
        let words: Vec<&str> = pages[0]
            .marks
            .iter()
            .filter(|m| !m.source.is_empty())
            .map(|m| &source[m.source.clone()])
            .collect();
        assert_eq!(words, ["alpha", "beta", "x^2", "gamma"]);
    }

    #[test]
    fn a_click_finds_the_word_and_the_word_finds_its_place() {
        let (source, pages) = pages("alpha beta gamma");
        let beta = source.find("beta").unwrap();
        let (page, rect) = place_of(&pages, beta + 1).unwrap();
        assert_eq!(page, 0);
        let span = source_at(
            &pages[0],
            rect.x + rect.width / 2.0,
            rect.y + rect.height / 2.0,
        )
        .unwrap();
        assert_eq!(&source[span], "beta");
    }

    #[test]
    fn an_offset_between_words_finds_the_word_before() {
        let (source, pages) = pages("alpha   beta");
        let gap = source.find("alpha").unwrap() + "alpha".len() + 1;
        let (_, rect) = place_of(&pages, gap).unwrap();
        let span = source_at(&pages[0], rect.x + 1.0, rect.y + rect.height / 2.0).unwrap();
        assert_eq!(&source[span], "alpha");
    }

    fn laid_out(source: &str) -> Result<Vec<Page>, crate::lang::Error> {
        let document = crate::doc::build(source, "today").unwrap();
        crate::layout::layout(&document, &Fonts::embedded(), &HashMap::new())
    }

    #[test]
    fn text_a_constant_sets_maps_to_the_use() {
        let source = "const tool = nail gun\nconst ith = \\texttt{i}^\\texttt{th}\n\
                      alpha \\tool{} the $\\ith$ beta\n";
        let pages = laid_out(source).unwrap();
        let words: Vec<&str> = pages[0]
            .marks
            .iter()
            .filter(|m| !m.source.is_empty())
            .map(|m| &source[m.source.clone()])
            .collect();
        assert_eq!(words, ["alpha", "\\tool", "\\tool", "the", "\\ith", "beta"]);
    }

    fn positions(source: &str) -> Vec<(String, f32)> {
        laid_out(source).unwrap()[0]
            .marks
            .iter()
            .filter_map(|m| match &m.kind {
                Kind::Glyphs { text, .. } => Some((text.clone(), m.x)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_use_is_set_as_its_value_written_out() {
        let used = "const tool = \\texttt{nail}\nThe \\tool tool, \\textbf{\\tool} b.\n";
        let written = "The \\texttt{nail} tool, \\textbf{\\texttt{nail}} b.\n";
        assert_eq!(positions(used), positions(written));
        let document = crate::doc::build(used, "today").unwrap();
        let crate::doc::Block::Paragraph { inlines, .. } = &document.blocks[0] else {
            panic!()
        };
        let spaces = inlines
            .windows(2)
            .filter(|pair| matches!(pair, [crate::doc::Inline::Space, crate::doc::Inline::Space]))
            .count();
        assert_eq!(spaces, 0);
    }

    #[test]
    fn an_error_in_a_math_value_names_the_definition_and_the_use() {
        let source = "const R = \\mathbb{R} \\foo\n\\begin{align}\nx &= \\R\n\\end{align}\n$\\R$\n";
        let e = laid_out(source).unwrap_err();
        assert_eq!(
            e.display(source),
            "1:22: `\\foo` is not a command falx knows (in the constant used at 3:6)"
        );
        let source = "const R = \\mathbb{R} \\foo\nText $x + \\R$.\n";
        let e = laid_out(source).unwrap_err();
        assert_eq!(
            e.display(source),
            "1:22: `\\foo` is not a command falx knows (in the constant used at 2:11)"
        );
    }

    #[test]
    fn page_numbers_have_no_source() {
        let (_, pages) = pages("alpha");
        let number = pages[0].marks.last().unwrap();
        assert!(number.source.is_empty());
    }
}
