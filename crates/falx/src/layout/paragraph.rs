//! Setting a run of inline content into lines.

use std::borrow::Cow;

use crate::colour::Colour;
use crate::doc::{self, Constant, Inline, Style};
use crate::fonts::{Face, Fonts};
use crate::lang::Error;
use crate::lang::Span;
use crate::layout::lines::{self, FIL, FORBIDDEN, FORCED, Item};
use crate::layout::{Kind, Line, Mark, Widths};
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

/// What a line draws for an item.
enum Drawn<'a> {
    Piece(Piece),
    Part(Part<'a>),
    /// A hyphen point in the word whose first item is `word`.
    Hyphen {
        word: usize,
    },
}

/// The part of a hyphenated word from byte `from` to `to` of `text`.
struct Part<'a> {
    /// The index of the word's first item.
    word: usize,
    text: &'a str,
    style: Style,
    source: &'a Span,
    from: usize,
    to: usize,
}

/// The items of a paragraph and what each draws.
#[derive(Default)]
struct List<'a> {
    items: Vec<Item>,
    drawn: Vec<Option<Drawn<'a>>>,
}

impl<'a> List<'a> {
    fn push(&mut self, item: Item, piece: Option<Piece>) {
        self.items.push(item);
        self.drawn.push(piece.map(Drawn::Piece));
    }

    /// Push `text` as one box for each part between hyphen `points`,
    /// with a hyphen penalty at each point. A part's width is the
    /// width it adds to the shaped word, so the parts of a word set on
    /// one line sum to the word's width.
    fn push_word(
        &mut self,
        fonts: &Fonts,
        size: f32,
        text: &'a str,
        style: Style,
        source: &'a Span,
        points: &[usize],
    ) {
        let face = face(style);
        let hyphen = text::shape(fonts, face, size, "-").width;
        let word = self.items.len();
        let mut from = 0;
        let mut x = 0.0;
        for &to in points.iter().chain([&text.len()]) {
            if from > 0 {
                self.items.push(Item::Penalty {
                    width: hyphen,
                    cost: HYPHEN_PENALTY,
                });
                self.drawn.push(Some(Drawn::Hyphen { word }));
            }
            let end = text::shape(fonts, face, size, &text[..to]).width;
            self.items.push(Item::Box { width: end - x });
            self.drawn.push(Some(Drawn::Part(Part {
                word,
                text,
                style,
                source,
                from,
                to,
            })));
            from = to;
            x = end;
        }
    }
}

/// The penalty for a break at a hyphen point, TeX's `\hyphenpenalty`.
const HYPHEN_PENALTY: f32 = 50.0;

/// Set `inlines` at `size` in lines of `widths.line`, the first moved
/// right by `indent`.
pub fn set(
    fonts: &Fonts,
    constants: &[Constant],
    inlines: &[Inline],
    size: f32,
    widths: Widths,
    indent: f32,
    align: Align,
) -> Result<Vec<Line>, Error> {
    let width = widths.line;
    let rigid = align != Align::Justify;
    let inlines = &*flattened(inlines);
    let mut list = List::default();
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
        list.push(Item::Box { width: indent }, None);
    }
    let mut last_text: Option<(&str, Style)> = None;
    for inline in inlines {
        match inline {
            Inline::Text(t, style, source) => {
                let points = if rigid || style.mono {
                    Vec::new()
                } else {
                    hyphen_points(t)
                };
                if points.is_empty() {
                    let (item, piece) = text_box(fonts, size, t, *style, source);
                    list.push(item, Some(piece));
                } else {
                    list.push_word(fonts, size, t, *style, source, &points);
                }
                last_text = Some((t, *style));
            }
            Inline::Ref(r) => {
                let number = if r.paren {
                    format!("({})", r.number)
                } else {
                    r.number.clone()
                };
                let (item, piece) = text_box(fonts, size, &number, r.style, &r.span);
                list.push(item, Some(piece));
                // a number does not end a sentence
                last_text = Some(("", r.style));
            }
            Inline::Cite(_) | Inline::Constant { .. } => {
                unreachable!("`flattened` replaced it")
            }
            Inline::Space | Inline::Tie => {
                if matches!(inline, Inline::Tie) {
                    list.push(penalty(FORBIDDEN), None);
                }
                let (w, y, z) = space(fonts, size, last_text);
                list.push(glue(w, y, z), None);
            }
            Inline::Kern(ems) => list.push(Item::Box { width: ems * size }, None),
            Inline::Skip(skip) => {
                list.push(
                    Item::Box {
                        width: widths.resolve(*skip),
                    },
                    None,
                );
            }
            Inline::LineBreak => {
                list.push(penalty(FORBIDDEN), None);
                list.push(fil, None);
                list.push(penalty(FORCED), None);
            }
            Inline::Math(formula, colour) => {
                let set = math::layout(fonts, &formula.source, constants, false, size)
                    .map_err(|e| doc::formula_error(e, formula.start, constants))?;
                let width = set.width;
                let (height, depth) = (set.height, set.depth);
                let piece = Piece {
                    marks: math_marks(set, formula.span(), *colour),
                    height,
                    depth,
                };
                list.push(Item::Box { width }, Some(piece));
                last_text = None;
            }
        }
    }
    list.push(penalty(FORBIDDEN), None);
    list.push(fil, None);
    list.push(penalty(FORCED), None);

    let List {
        items,
        drawn: mut pieces,
    } = list;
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
        let mut drawn_word = None;
        // TeX drops glue and penalties at the start of a line
        let first = (start..b.at)
            .find(|&i| matches!(items[i], Item::Box { .. }))
            .unwrap_or(b.at);
        for i in first..b.at {
            match items[i] {
                Item::Box { width } => {
                    let piece = match pieces[i].take() {
                        Some(Drawn::Piece(piece)) => Some(piece),
                        Some(Drawn::Part(part)) if drawn_word != Some(part.word) => {
                            drawn_word = Some(part.word);
                            Some(word_on_line(fonts, size, &pieces, i, &part, b.at))
                        }
                        _ => None,
                    };
                    if let Some(piece) = piece {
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

/// The piece for the part of a hyphenated word that a line holds: from
/// `part`, item `at`, to the word's last part before the line's break
/// at `end`, with a hyphen if the line breaks in the word.
fn word_on_line(
    fonts: &Fonts,
    size: f32,
    pieces: &[Option<Drawn>],
    at: usize,
    part: &Part,
    end: usize,
) -> Piece {
    let mut to = part.to;
    for drawn in &pieces[at + 1..end] {
        match drawn {
            Some(Drawn::Part(next)) => to = next.to,
            Some(Drawn::Hyphen { .. }) => {}
            _ => break,
        }
    }
    let text = &part.text[part.from..to];
    let (style, source) = (part.style, part.source);
    if matches!(pieces[end], Some(Drawn::Hyphen { word }) if word == part.word) {
        text_box(fonts, size, &format!("{text}-"), style, source).1
    } else {
        text_box(fonts, size, text, style, source).1
    }
}

/// The byte offsets in `word` where it may break with a hyphen: the
/// English hyphen points of its letters, past any punctuation around
/// them.
fn hyphen_points(word: &str) -> Vec<usize> {
    let not_letter = |c: char| !c.is_alphabetic();
    let core = word.trim_matches(not_letter);
    if core.is_empty() || !core.chars().all(char::is_alphabetic) {
        return Vec::new();
    }
    let mut at = word.len() - word.trim_start_matches(not_letter).len();
    let mut points = Vec::new();
    for syllable in hypher::hyphenate(core, hypher::Lang::English) {
        at += syllable.len();
        points.push(at);
    }
    points.pop();
    points
}

/// The inlines with each citation as the words of its text and each use
/// of a constant as the inlines it sets.
pub(crate) fn flattened(inlines: &[Inline]) -> Cow<'_, [Inline]> {
    if !inlines
        .iter()
        .any(|i| matches!(i, Inline::Cite(_) | Inline::Constant { .. }))
    {
        return Cow::Borrowed(inlines);
    }
    let mut out = Vec::with_capacity(inlines.len());
    flatten(inlines, &mut out);
    Cow::Owned(out)
}

fn flatten(inlines: &[Inline], out: &mut Vec<Inline>) {
    for inline in inlines {
        match inline {
            Inline::Cite(c) => out.extend(c.inlines()),
            Inline::Constant { inlines, .. } => flatten(inlines, out),
            other => out.push(other.clone()),
        }
    }
}

/// The marks of a formula, relative to its start on the baseline.
pub fn math_marks(set: MathBox, source: Span, colour: Option<Colour>) -> Vec<Mark> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Inline> {
        let mut inlines = Vec::new();
        for (i, word) in text.split(' ').enumerate() {
            if i > 0 {
                inlines.push(Inline::Space);
            }
            inlines.push(Inline::Text(word.to_string(), Style::default(), 0..0));
        }
        inlines
    }

    fn line_texts(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                let mut words = Vec::new();
                for mark in &line.marks {
                    if let Kind::Glyphs { text, .. } = &mark.kind {
                        words.push(text.as_str());
                    }
                }
                words.join(" ")
            })
            .collect()
    }

    const NARROW: Widths = Widths {
        line: 120.0,
        column: 120.0,
        text: 120.0,
    };

    const LONG: &str = "Characteristically administrative correspondence \
        internationally standardised telecommunications documentation";

    #[test]
    fn hyphen_points_skip_punctuation() {
        let points = hyphen_points("(hyphenation),");
        assert!(!points.is_empty());
        for at in points {
            assert!((2..12).contains(&at), "{at}");
        }
        assert!(hyphen_points("x86").is_empty());
        assert!(hyphen_points("state-of-the-art").is_empty());
    }

    #[test]
    fn a_narrow_justified_paragraph_breaks_inside_words() {
        let fonts = Fonts::embedded();
        let lines = set(&fonts, &[], &words(LONG), 10.0, NARROW, 0.0, Align::Justify).unwrap();
        let texts = line_texts(&lines);
        assert!(texts.iter().any(|t| t.ends_with('-')), "{texts:?}");
        let joined = texts.join(" ").replace("- ", "");
        assert_eq!(joined, LONG);
    }

    #[test]
    fn ragged_and_mono_text_does_not_hyphenate() {
        let fonts = Fonts::embedded();
        let lines = set(&fonts, &[], &words(LONG), 10.0, NARROW, 0.0, Align::Left).unwrap();
        assert!(!line_texts(&lines).iter().any(|t| t.ends_with('-')));
        let mono = Style {
            mono: true,
            ..Style::default()
        };
        let inlines: Vec<_> = words(LONG)
            .into_iter()
            .map(|i| match i {
                Inline::Text(t, _, s) => Inline::Text(t, mono, s),
                other => other,
            })
            .collect();
        let lines = set(&fonts, &[], &inlines, 10.0, NARROW, 0.0, Align::Justify).unwrap();
        assert!(!line_texts(&lines).iter().any(|t| t.ends_with('-')));
    }
}
