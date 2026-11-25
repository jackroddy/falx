//! Setting a run of inline content into lines.

use std::borrow::Cow;

use crate::colour::Colour;
use crate::doc::{Inline, Style, Width};
use crate::fonts::{Face, Fonts};
use crate::lang::Error;
use crate::lang::Span;
use crate::layout::lines::{self, FIL, FORBIDDEN, FORCED, Item};
use crate::layout::{Kind, Line, Mark};
use crate::math::{self, MathBox};
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Justify,
    /// Ragged right, with interword spaces at their natural width.
    Left,
    Center,
}

/// A box on a line before it is placed: marks relative to its start on
/// the baseline, and its extent above and below.
struct Piece {
    marks: Vec<Mark>,
    height: f32,
    depth: f32,
}

/// Set `inlines` at `size` in lines of `width`, the first moved right
/// by `indent`.
pub fn set(
    fonts: &Fonts,
    inlines: &[Inline],
    size: f32,
    width: f32,
    indent: f32,
    align: Align,
) -> Result<Vec<Line>, Error> {
    let rigid = align != Align::Justify;
    let inlines = &*words_of_citations(inlines);
    let mut items = Vec::new();
    let mut pieces: Vec<Option<Piece>> = Vec::new();
    let mut push = |item: Item, piece: Option<Piece>| {
        items.push(item);
        pieces.push(piece);
    };
    let glue = |width: f32, stretch: f32, shrink: f32| {
        if rigid {
            Item::Glue {
                width,
                stretch: 0.0,
                shrink: 0.0,
            }
        } else {
            Item::Glue {
                width,
                stretch,
                shrink,
            }
        }
    };
    let penalty = |cost: f32| Item::Penalty { width: 0.0, cost };
    let fil = Item::Glue {
        width: 0.0,
        stretch: FIL,
        shrink: 0.0,
    };

    if indent > 0.0 {
        push(Item::Box { width: indent }, None);
    }
    let mut last_text: Option<(&str, Style)> = None;
    for inline in inlines {
        match inline {
            Inline::Text(t, style, source) => {
                let (item, piece) = text_box(fonts, size, t, *style, source);
                push(item, Some(piece));
                last_text = Some((t, *style));
            }
            Inline::Ref(r) => {
                let number = if r.paren {
                    format!("({})", r.number)
                } else {
                    r.number.clone()
                };
                let (item, piece) = text_box(fonts, size, &number, r.style, &r.span);
                push(item, Some(piece));
                // a number does not end a sentence
                last_text = Some(("", r.style));
            }
            Inline::Cite(_) => unreachable!("`words_of_citations` replaced it"),
            Inline::Space | Inline::Tie => {
                if matches!(inline, Inline::Tie) {
                    push(penalty(FORBIDDEN), None);
                }
                let (w, y, z) = space(fonts, size, last_text);
                push(glue(w, y, z), None);
            }
            Inline::Kern(ems) => push(Item::Box { width: ems * size }, None),
            Inline::Skip(skip) => {
                let skip = match skip {
                    Width::Points(points) => *points,
                    Width::Line(fraction) => fraction * width,
                };
                push(Item::Box { width: skip }, None);
            }
            Inline::LineBreak => {
                push(penalty(FORBIDDEN), None);
                push(fil, None);
                push(penalty(FORCED), None);
            }
            Inline::Math(formula, colour) => {
                let set = math::layout(fonts, &formula.source, false, size).map_err(|e| {
                    Error::new(
                        e.message,
                        formula.start + e.span.start..formula.start + e.span.end,
                    )
                })?;
                let width = set.width;
                let (height, depth) = (set.height, set.depth);
                let piece = Piece {
                    marks: math_marks(set, formula.span(), *colour),
                    height,
                    depth,
                };
                push(Item::Box { width }, Some(piece));
                last_text = None;
            }
        }
    }
    push(penalty(FORBIDDEN), None);
    push(fil, None);
    push(penalty(FORCED), None);

    let breaks = lines::breaks(&items, width);
    let mut lines = Vec::with_capacity(breaks.len());
    let mut start = 0;
    for b in breaks {
        let ratio = if rigid { 0.0 } else { b.ratio };
        let mut line = Line {
            height: size * STRUT_HEIGHT,
            depth: size * STRUT_DEPTH,
            marks: Vec::new(),
        };
        let mut x = 0.0;
        // TeX drops glue and penalties at the start of a line
        let first = (start..b.at)
            .find(|&i| matches!(items[i], Item::Box { .. }))
            .unwrap_or(b.at);
        for i in first..b.at {
            match items[i] {
                Item::Box { width } => {
                    if let Some(piece) = pieces[i].take() {
                        line.height = line.height.max(piece.height);
                        line.depth = line.depth.max(piece.depth);
                        line.marks
                            .extend(piece.marks.into_iter().map(|m| m.shifted(x, 0.0)));
                    }
                    x += width;
                }
                Item::Glue {
                    width,
                    stretch,
                    shrink,
                } => {
                    // the fil glue ends a line, so nothing after it
                    // moves and centering measures without it
                    x += width;
                    if stretch < FIL {
                        x += if ratio >= 0.0 {
                            ratio * stretch
                        } else {
                            ratio * shrink
                        };
                    }
                }
                Item::Penalty { .. } => {}
            }
        }
        if align == Align::Center {
            let shift = ((width - x) / 2.0).max(0.0);
            line.marks = line
                .marks
                .into_iter()
                .map(|m| m.shifted(shift, 0.0))
                .collect();
        }
        lines.push(line);
        start = b.at + 1;
    }
    Ok(lines)
}

/// The inlines with each citation as the words of its text.
fn words_of_citations(inlines: &[Inline]) -> Cow<'_, [Inline]> {
    if !inlines.iter().any(|i| matches!(i, Inline::Cite(_))) {
        return Cow::Borrowed(inlines);
    }
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Cite(c) => out.extend(c.inlines()),
            other => out.push(other.clone()),
        }
    }
    Cow::Owned(out)
}

/// The marks of a formula, relative to its start on the baseline.
pub fn math_marks(set: MathBox, source: Span, colour: Colour) -> Vec<Mark> {
    let mut marks = Vec::with_capacity(1 + set.rules.len());
    marks.push(Mark {
        x: 0.0,
        y: 0.0,
        source: source.clone(),
        colour,
        kind: Kind::Glyphs {
            glyphs: set.glyphs,
            text: set.text,
        },
    });
    for rule in set.rules {
        marks.push(Mark {
            x: rule.x,
            y: rule.y,
            source: source.clone(),
            colour,
            kind: Kind::Rule {
                width: rule.width,
                height: rule.height,
            },
        });
    }
    marks
}

// the extent of plain TeX's \strut, which every line has at least
const STRUT_HEIGHT: f32 = 0.7;
const STRUT_DEPTH: f32 = 0.3;

pub fn face(style: Style) -> Face {
    match (style.mono, style.bold, style.italic) {
        (true, _, _) => Face::Mono,
        (false, true, true) => Face::BoldItalic,
        (false, true, false) => Face::Bold,
        (false, false, true) => Face::Italic,
        (false, false, false) => Face::Regular,
    }
}

// interword glue: the width of the face's space, stretching by a half
// and shrinking by a third of it, as in CM's fontdimens 2 to 4. after
// a sentence, TeX's space factor of 3000 adds CM's extra space
// (fontdimen 7, a ninth of an em) and triples the stretch
fn text_box(fonts: &Fonts, size: f32, text: &str, style: Style, source: &Span) -> (Item, Piece) {
    let shaped = text::shape(fonts, face(style), size, text);
    let piece = Piece {
        marks: vec![Mark {
            x: 0.0,
            y: 0.0,
            source: source.clone(),
            colour: style.colour,
            kind: Kind::Glyphs {
                glyphs: shaped.glyphs,
                text: shaped.text,
            },
        }],
        height: size * STRUT_HEIGHT,
        depth: size * STRUT_DEPTH,
    };
    (
        Item::Box {
            width: shaped.width,
        },
        piece,
    )
}

fn space(fonts: &Fonts, size: f32, before: Option<(&str, Style)>) -> (f32, f32, f32) {
    let style = before.map_or(Style::default(), |(_, s)| s);
    let width = text::shape(fonts, face(style), size, " ").width;
    let (stretch, shrink) = (width / 2.0, width / 3.0);
    let sentence = before.is_some_and(|(t, _)| {
        let t = t.trim_end_matches(['\u{201d}', '\u{2019}', ')']);
        let mut chars = t.chars().rev();
        matches!(chars.next(), Some('.' | '?' | '!' | ':'))
            && !chars.next().is_some_and(char::is_uppercase)
    });
    if sentence && !style.mono {
        (width + size / 9.0, stretch * 3.0, shrink / 3.0)
    } else {
        (width, stretch, shrink)
    }
}
