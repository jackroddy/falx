//! Typesetting a document onto pages: paragraphs into lines, blocks into
//! a vertical list, and the list onto pages. The dimensions are LaTeX's
//! `article` class and its `size10.clo` to `size12.clo`.

mod figure;
mod lines;
mod pages;
mod paragraph;
mod source;
mod table;

use std::collections::HashMap;

use crate::colour::Colour;
use crate::doc::{
    AlignKind, Bibitem, Block, Citation, Document, Inline, Item, Placement, Reference, Style,
    Table, Width,
};
use crate::fonts::{Face, Fonts};
use crate::image::Image;
use crate::lang::{Error, Span};
use crate::math::{self, baseline_skip};
use crate::text::{self, Glyph};
use paragraph::Align;
pub use source::{Rect, place_of, source_at};

/// One page of a typeset document, in points with y down from the top.
#[derive(Clone, Debug)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
}

impl Page {
    /// Whether the page draws the same as `other`: the same size, and the
    /// same marks in the same places. The source span of a mark is not
    /// compared, so an edit above the page that only shifts its spans
    /// leaves it equal.
    pub fn draws_like(&self, other: &Page) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.marks.len() == other.marks.len()
            && self
                .marks
                .iter()
                .zip(&other.marks)
                .all(|(a, b)| a.x == b.x && a.y == b.y && a.colour == b.colour && a.kind == b.kind)
    }
}

/// Something drawn on a page.
#[derive(Clone, Debug)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    /// The bytes of the source this mark sets. Marks that falx adds,
    /// such as page numbers, have an empty span.
    pub source: Span,
    /// The colour of the glyphs or the rule. An image ignores it.
    pub colour: Colour,
    pub kind: Kind,
}

/// What a mark draws.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Glyphs placed relative to the mark's `x` and its baseline `y`.
    /// Each glyph's `text` is a range into `text`.
    Glyphs { glyphs: Vec<Glyph>, text: String },
    /// A filled rectangle with its top-left corner at the mark's `x`, `y`.
    Rule { width: f32, height: f32 },
    /// An image from the document's images, with its top-left corner at
    /// the mark's `x`, `y`.
    Image {
        width: f32,
        height: f32,
        path: String,
    },
}

impl Mark {
    fn glyphs(x: f32, y: f32, glyphs: Vec<Glyph>, text: String, source: Span) -> Mark {
        Mark {
            x,
            y,
            source,
            colour: Colour::BLACK,
            kind: Kind::Glyphs { glyphs, text },
        }
    }

    pub fn shifted(mut self, dx: f32, dy: f32) -> Mark {
        self.x += dx;
        self.y += dy;
        self
    }
}

/// A line of text: marks relative to the left edge of the text and
/// the baseline, and its extent above and below the baseline.
#[derive(Clone, Debug)]
struct Line {
    height: f32,
    depth: f32,
    marks: Vec<Mark>,
}

/// An entry of the vertical list that pages are cut from.
#[derive(Clone, Debug)]
enum Entry {
    /// A line and the baseline-to-baseline distance it wants from the
    /// line before.
    Line(Line, f32),
    /// Space that vanishes at the top of a page.
    Skip(f32),
    /// No page break between the entries on either side.
    Keep,
    Float(Float, Option<Placement>),
    /// A float across both columns, which goes at the top of a page.
    Wide(Float),
    /// Ends the column.
    EndColumn,
    /// Ends the page.
    EndPage,
    /// Ends the page, and sets the pages after it in this many columns.
    Columns(u8),
    Multicols(Multicols),
}

/// The lines of a `multicols`, each with the space above it and the
/// baseline-to-baseline distance it wants, and the distance from the
/// left edge of one column to the next.
#[derive(Clone, Debug)]
struct Multicols {
    columns: u8,
    step: f32,
    lines: Vec<(f32, Line, f32)>,
}

/// A figure: marks relative to its top-left corner at the left edge of
/// the text.
#[derive(Clone, Debug)]
struct Float {
    height: f32,
    marks: Vec<Mark>,
}

/// The margin on each side of the text block in two columns, and the
/// gap between the columns.
const TWO_COLUMN_MARGIN: f32 = 72.0;
const COLUMN_GAP: f32 = 10.0;

// multicol's \multicolsep, without its stretch and shrink
const MULTICOL_SEP: f32 = 12.0;

/// The lengths that `\linewidth`, `\columnwidth` and `\textwidth`
/// stand for.
#[derive(Clone, Copy, Debug)]
struct Widths {
    line: f32,
    column: f32,
    text: f32,
}

impl Widths {
    /// The text block `text` wide, split into `columns` columns.
    fn split(text: f32, columns: u8) -> Widths {
        let n = f32::from(columns);
        let column = (text - (n - 1.0) * COLUMN_GAP) / n;
        Widths {
            line: column,
            column,
            text,
        }
    }

    fn at_line(self, line: f32) -> Widths {
        Widths { line, ..self }
    }

    fn resolve(self, width: Width) -> f32 {
        match width {
            Width::Points(points) => points,
            Width::Line(fraction) => fraction * self.line,
            Width::Column(fraction) => fraction * self.column,
            Width::Text(fraction) => fraction * self.text,
        }
    }
}

/// The dimensions of a document's text block and its type sizes.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    normal: f32,
    small: f32,
    large: f32,
    huge: f32,
    larger: f32,
    text_width: f32,
    text_height: f32,
    par_indent: f32,
}

impl Sizes {
    // size10.clo, size11.clo and size12.clo, letter paper
    fn new(normal: f32) -> Sizes {
        let (small, large, larger, huge, text_width, text_height, par_indent) = if normal >= 12.0 {
            (10.95, 14.4, 17.28, 20.74, 390.0, 563.0, 18.0)
        } else if normal >= 11.0 {
            (10.0, 12.0, 14.4, 17.28, 360.0, 568.0, 17.0)
        } else {
            (9.0, 12.0, 14.4, 17.28, 345.0, 550.0, 15.0)
        };
        Sizes {
            normal,
            small,
            large,
            larger,
            huge,
            text_width,
            text_height,
            par_indent,
        }
    }
}

/// A problem that does not stop typesetting, at a place in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub message: String,
    pub span: Span,
}

/// Typeset `document` onto pages. `images` holds each image a figure
/// names, by the path as written.
pub fn layout(
    document: &Document,
    fonts: &Fonts,
    images: &HashMap<String, Image>,
) -> Result<Vec<Page>, Error> {
    layout_with_warnings(document, fonts, images).map(|(pages, _)| pages)
}

/// Typeset `document` as [`layout`] does, and report what overflowed
/// the text block, such as a table wider than the text.
pub fn layout_with_warnings(
    document: &Document,
    fonts: &Fonts,
    images: &HashMap<String, Image>,
) -> Result<(Vec<Page>, Vec<Warning>), Error> {
    let sizes = Sizes::new(document.size);
    let (width, height) = document.paper.size();
    let text = if document.columns == 2 {
        width - 2.0 * TWO_COLUMN_MARGIN
    } else {
        sizes.text_width
    };
    let mut setter = Setter {
        fonts,
        images,
        sizes,
        widths: Widths::split(text, document.columns),
        two_columns: document.columns == 2,
        in_multicols: false,
        entries: Vec::new(),
        align: Align::Justify,
        lists: 0,
        warnings: Vec::new(),
    };
    for block in &document.blocks {
        // `\twocolumn` and `\onecolumn` change the column width for
        // the blocks after them
        setter.block(block, 0.0, setter.widths.column, sizes.normal)?;
    }
    let left = (width - text) / 2.0;
    let top = (height - sizes.text_height) / 2.0;
    let mut pages = pages::cut(
        setter.entries,
        pages::Frame {
            width,
            height,
            left,
            top,
            text_height: sizes.text_height,
            top_skip: sizes.normal,
            columns: document.columns,
            text_width: text,
        },
    );
    for (number, page) in pages.iter_mut().enumerate() {
        let shaped = text::shape(
            fonts,
            Face::Regular,
            sizes.normal,
            &(number + 1).to_string(),
        );
        page.marks.push(Mark::glyphs(
            (width - shaped.width) / 2.0,
            // LaTeX's footskip is 30pt below the text block
            top + sizes.text_height + 30.0,
            shaped.glyphs,
            shaped.text,
            0..0,
        ));
    }
    Ok((pages, setter.warnings))
}

struct Setter<'a> {
    fonts: &'a Fonts,
    images: &'a HashMap<String, Image>,
    sizes: Sizes,
    /// The current column and text widths. `line` is the column.
    widths: Widths,
    /// True while the blocks are set in two columns, where the title
    /// and spanning floats go across both.
    two_columns: bool,
    /// True while the blocks are set inside `multicols`, where a spanning
    /// float is as wide as the text block.
    in_multicols: bool,
    entries: Vec<Entry>,
    align: Align,
    /// How deep the lists being set are nested.
    lists: usize,
    warnings: Vec<Warning>,
}

impl Setter<'_> {
    fn blocks(&mut self, blocks: &[Block], left: f32, width: f32, size: f32) -> Result<(), Error> {
        for block in blocks {
            self.block(block, left, width, size)?;
        }
        Ok(())
    }

    fn block(&mut self, block: &Block, left: f32, width: f32, size: f32) -> Result<(), Error> {
        let em = size;
        match block {
            Block::Title {
                title,
                authors,
                date,
            } => {
                if self.two_columns {
                    let column = std::mem::take(&mut self.entries);
                    let text = self.widths.text;
                    self.title(title, authors, date, 0.0, text)?;
                    let (marks, height) =
                        figure::stack(std::mem::replace(&mut self.entries, column));
                    self.entries.push(Entry::Wide(Float { height, marks }));
                } else {
                    self.title(title, authors, date, left, width)?;
                }
            }
            Block::Abstract(blocks) => {
                let small = self.sizes.small;
                let bold = Style {
                    bold: true,
                    ..Style::default()
                };
                self.set(
                    &[Inline::Text("Abstract".into(), bold, 0..0)],
                    small,
                    left,
                    width,
                    0.0,
                    Align::Center,
                )?;
                self.entries.push(Entry::Skip(0.5 * small));
                let margin = 2.5 * em;
                self.blocks(blocks, left + margin, width - 2.0 * margin, small)?;
                self.entries.push(Entry::Skip(em));
            }
            Block::Heading {
                level,
                number,
                title,
                ..
            } => self.heading(*level, number.as_deref(), title, left, width)?,
            Block::Paragraph { indent, inlines } => {
                let indent = if *indent && self.align == Align::Justify {
                    self.sizes.par_indent.min(1.5 * em)
                } else {
                    0.0
                };
                self.set(inlines, size, left, width, indent, self.align)?;
            }
            Block::Equation {
                number, formula, ..
            } => {
                let set = math::layout(self.fonts, &formula.source, true, size).map_err(|e| {
                    Error::new(
                        e.message,
                        formula.start + e.span.start..formula.start + e.span.end,
                    )
                })?;
                let (height, depth) = (set.height, set.depth);
                let x = left + (width - set.width) / 2.0;
                let mut marks: Vec<Mark> =
                    paragraph::math_marks(set, formula.span(), Colour::BLACK)
                        .into_iter()
                        .map(|m| m.shifted(x, 0.0))
                        .collect();
                if let Some(number) = number {
                    marks.push(self.equation_number(number, left + width, 0.0, size));
                }
                self.display(height, depth, marks, size);
            }
            Block::Align { kind, rows } => {
                let sources: Vec<&str> = rows.iter().map(|r| r.formula.source.as_str()).collect();
                let gather = *kind == AlignKind::Gather;
                let set = math::layout_rows(self.fonts, &sources, gather, width, size).map_err(
                    |(i, e)| {
                        let start = rows[i].formula.start;
                        Error::new(e.message, start + e.span.start..start + e.span.end)
                    },
                )?;
                let (height, depth) = (set.math.height, set.math.depth);
                let source = rows[0].formula.start..rows[rows.len() - 1].formula.span().end;
                let mut marks: Vec<Mark> = paragraph::math_marks(set.math, source, Colour::BLACK)
                    .into_iter()
                    .map(|m| m.shifted(left, 0.0))
                    .collect();
                for (row, &y) in rows.iter().zip(&set.baselines) {
                    if let Some(number) = &row.number {
                        marks.push(self.equation_number(number, left + width, y, size));
                    }
                }
                self.display(height, depth, marks, size);
            }
            Block::Figure {
                number,
                spanning,
                placement,
                rows,
                caption,
                ..
            } => {
                let wide = *spanning && self.two_columns;
                let width = if *spanning && (wide || self.in_multicols) {
                    self.widths.text
                } else {
                    width
                };
                let float = self.figure(number, rows, caption.as_deref(), width, size)?;
                self.push_float(float, wide, *placement);
            }
            Block::Image(image) => {
                let centred = self.align == Align::Center;
                let line = self.image_line(image, width, centred)?;
                self.push_line(line, left, size);
            }
            Block::Table {
                number,
                spanning,
                placement,
                table,
                caption,
                caption_above,
                centered,
                ..
            } => {
                let wide = *spanning && self.two_columns;
                let width = if *spanning && (wide || self.in_multicols) {
                    self.widths.text
                } else {
                    width
                };
                let caption = match caption {
                    Some(text) => {
                        Some(self.caption(&format!("Table {number}:"), text, width, size)?)
                    }
                    None => None,
                };
                let float =
                    self.table_float(table, caption, *caption_above, *centered, width, size)?;
                self.push_float(float, wide, *placement);
            }
            Block::Tabular(table) => self.tabular(table, left, width, size)?,
            Block::Bibliography { items, .. } => self.bibliography(items, left, width, size)?,
            Block::List { ordered, items } => self.list(*ordered, items, left, width, size)?,
            Block::Quote(blocks) => {
                let margin = 2.5 * em;
                self.entries.push(Entry::Skip(0.8 * size));
                self.blocks(blocks, left + margin, width - 2.0 * margin, size)?;
                self.entries.push(Entry::Skip(0.8 * size));
            }
            Block::Center(blocks) => {
                let align = std::mem::replace(&mut self.align, Align::Center);
                self.entries.push(Entry::Skip(0.8 * size));
                self.blocks(blocks, left, width, size)?;
                self.entries.push(Entry::Skip(0.8 * size));
                self.align = align;
            }
            Block::NewPage => self.entries.push(Entry::EndColumn),
            Block::ClearPage => self.entries.push(Entry::EndPage),
            Block::SwitchColumns { columns, preface } => {
                self.entries.push(Entry::Columns(*columns));
                let text = self.widths.text;
                let column = std::mem::take(&mut self.entries);
                self.two_columns = false;
                self.widths = Widths::split(text, 1);
                self.blocks(preface, 0.0, text, size)?;
                let (marks, height) = figure::stack(std::mem::replace(&mut self.entries, column));
                if !marks.is_empty() {
                    self.entries.push(Entry::Wide(Float { height, marks }));
                }
                self.two_columns = *columns == 2;
                self.widths = Widths::split(text, *columns);
            }
            Block::Multicols {
                columns,
                preface,
                blocks,
            } => self.multicols(*columns, preface, blocks, left, width, size)?,
        }
        Ok(())
    }

    fn title(
        &mut self,
        title: &[Inline],
        authors: &[Vec<Inline>],
        date: &[Inline],
        left: f32,
        width: f32,
    ) -> Result<(), Error> {
        let s = self.sizes;
        let em = s.normal;
        self.entries.push(Entry::Skip(2.0 * em));
        self.set(title, s.huge, left, width, 0.0, Align::Center)?;
        self.entries.push(Entry::Skip(1.5 * em));
        let mut all = Vec::new();
        for (i, author) in authors.iter().enumerate() {
            if i > 0 {
                all.push(Inline::Kern(2.0));
            }
            all.extend(author.iter().cloned());
        }
        self.set(&all, s.large, left, width, 0.0, Align::Center)?;
        self.entries.push(Entry::Skip(em));
        self.set(date, s.large, left, width, 0.0, Align::Center)?;
        self.entries.push(Entry::Skip(1.5 * em));
        Ok(())
    }

    /// The `(number)` of an equation, its right end at `right` and its
    /// baseline `y` below the line's.
    fn equation_number(&self, number: &str, right: f32, y: f32, size: f32) -> Mark {
        let shaped = text::shape(self.fonts, Face::Regular, size, &format!("({number})"));
        Mark::glyphs(right - shaped.width, y, shaped.glyphs, shaped.text, 0..0)
    }

    /// A displayed formula's `marks` as a line of its own, with a skip
    /// above and below.
    fn display(&mut self, height: f32, depth: f32, marks: Vec<Mark>, size: f32) {
        // LaTeX's \predisplaypenalty forbids a page break just before a
        // display
        self.entries.push(Entry::Keep);
        self.entries.push(Entry::Skip(size));
        self.entries.push(Entry::Line(
            Line {
                height: height.max(0.7 * size),
                depth: depth.max(0.3 * size),
                marks,
            },
            baseline_skip(size),
        ));
        self.entries.push(Entry::Skip(size));
    }

    fn set(
        &mut self,
        inlines: &[Inline],
        size: f32,
        left: f32,
        width: f32,
        indent: f32,
        align: Align,
    ) -> Result<(), Error> {
        let lines = paragraph::set(
            self.fonts,
            inlines,
            size,
            self.widths.at_line(width),
            indent,
            align,
        )?;
        let count = lines.len();
        for (i, line) in lines.into_iter().enumerate() {
            // no page ends on a paragraph's first line or starts on
            // its last, so the cutter moves such a break up a line
            if i == 1 || (i > 0 && i == count - 1) {
                self.entries.push(Entry::Keep);
            }
            self.push_line(line, left, size);
        }
        Ok(())
    }

    fn multicols(
        &mut self,
        columns: u8,
        preface: &[Block],
        blocks: &[Block],
        left: f32,
        width: f32,
        size: f32,
    ) -> Result<(), Error> {
        self.entries.push(Entry::Skip(MULTICOL_SEP));
        self.blocks(preface, left, width, size)?;
        let n = f32::from(columns);
        let column = (width - (n - 1.0) * COLUMN_GAP) / n;
        let outer = std::mem::take(&mut self.entries);
        let widths = self.widths;
        self.widths = Widths {
            line: column,
            column,
            ..widths
        };
        self.in_multicols = true;
        let set = self.blocks(blocks, left, column, size);
        self.in_multicols = false;
        self.widths = widths;
        set?;
        let inner = std::mem::replace(&mut self.entries, outer);
        let mut lines = Vec::new();
        let mut floats = Vec::new();
        let mut skip = 0.0;
        for entry in inner {
            match entry {
                Entry::Skip(s) => skip += s,
                Entry::Line(line, baseline_skip) => {
                    lines.push((skip, line, baseline_skip));
                    skip = 0.0;
                }
                // the starred floats, which go on after the columns
                Entry::Float(..) | Entry::Wide(_) => floats.push(entry),
                // doc lets no page break, column switch or second
                // `multicols` in, and the columns break between any
                // two lines
                Entry::Keep
                | Entry::EndColumn
                | Entry::EndPage
                | Entry::Columns(_)
                | Entry::Multicols(_) => {}
            }
        }
        if !lines.is_empty() {
            self.entries.push(Entry::Multicols(Multicols {
                columns,
                step: column + COLUMN_GAP,
                lines,
            }));
        }
        self.entries.push(Entry::Skip(MULTICOL_SEP));
        self.entries.extend(floats);
        Ok(())
    }

    fn push_float(&mut self, float: Float, wide: bool, placement: Option<Placement>) {
        if wide {
            self.entries.push(Entry::Wide(float));
        } else {
            self.entries.push(Entry::Float(float, placement));
        }
    }

    fn push_line(&mut self, mut line: Line, left: f32, size: f32) {
        line.marks = line
            .marks
            .into_iter()
            .map(|m| m.shifted(left, 0.0))
            .collect();
        self.entries.push(Entry::Line(line, baseline_skip(size)));
    }

    // article's \section is \Large bold with 3.5ex above and 2.3ex below,
    // \subsection \large with 3.25ex and 1.5ex, and \subsubsection the
    // body size with the same spaces as \subsection
    fn heading(
        &mut self,
        level: u8,
        number: Option<&str>,
        title: &[Inline],
        left: f32,
        width: f32,
    ) -> Result<(), Error> {
        let s = self.sizes;
        let size = match level {
            1 => s.larger,
            2 => s.large,
            _ => s.normal,
        };
        let ex = 0.43 * s.normal;
        let (above, below) = if level == 1 {
            (3.5 * ex, 2.3 * ex)
        } else {
            (3.25 * ex, 1.5 * ex)
        };
        let title: Vec<Inline> = title
            .iter()
            .map(|i| match i {
                Inline::Text(t, style, source) => Inline::Text(
                    t.clone(),
                    Style {
                        bold: true,
                        ..*style
                    },
                    source.clone(),
                ),
                Inline::Ref(r) => Inline::Ref(Reference {
                    style: Style {
                        bold: true,
                        ..r.style
                    },
                    ..r.clone()
                }),
                Inline::Cite(c) => Inline::Cite(Citation {
                    style: Style {
                        bold: true,
                        ..c.style
                    },
                    ..c.clone()
                }),
                other => other.clone(),
            })
            .collect();
        let lead = number.map(|n| text::shape(self.fonts, Face::Bold, size, n));
        let indent = lead.as_ref().map_or(0.0, |n| n.width + size);
        self.entries.push(Entry::Skip(above));
        let mut lines = paragraph::set(
            self.fonts,
            &title,
            size,
            self.widths.at_line(width),
            indent,
            Align::Left,
        )?;
        if let (Some(lead), Some(first)) = (lead, lines.first_mut()) {
            first
                .marks
                .push(Mark::glyphs(0.0, 0.0, lead.glyphs, lead.text, 0..0));
        }
        for line in lines {
            self.push_line(line, left, size);
            self.entries.push(Entry::Keep);
        }
        self.entries.push(Entry::Skip(below));
        Ok(())
    }

    // LaTeX's list environment: \leftmargin 2.5em, labels set flush
    // right \labelsep (0.5em) short of the text, \topsep 8pt and
    // \itemsep 4pt at 10pt
    fn list(
        &mut self,
        ordered: bool,
        items: &[Item],
        left: f32,
        width: f32,
        size: f32,
    ) -> Result<(), Error> {
        self.list_with_margin(ordered, items, left, width, size, 2.5 * size)
    }

    // article's thebibliography: a starred \section "References" and a
    // list whose \leftmargin is the widest label, [99] for up to 99
    // entries, and a \labelsep
    fn bibliography(
        &mut self,
        items: &[Bibitem],
        left: f32,
        width: f32,
        size: f32,
    ) -> Result<(), Error> {
        if items.is_empty() {
            return Ok(());
        }
        let title = [Inline::Text("References".into(), Style::default(), 0..0)];
        self.heading(1, None, &title, left, width)?;
        let widest = format!("[{}]", "9".repeat(items.len().to_string().len()));
        let margin = text::shape(self.fonts, Face::Regular, size, &widest).width + 0.5 * size;
        let entries: Vec<Item> = items
            .iter()
            .map(|item| Item {
                label: Some(vec![Inline::Text(
                    format!("[{}]", item.number),
                    Style::default(),
                    0..0,
                )]),
                blocks: vec![Block::Paragraph {
                    indent: false,
                    inlines: item.inlines.clone(),
                }],
            })
            .collect();
        self.list_with_margin(false, &entries, left, width, size, margin)
    }

    fn list_with_margin(
        &mut self,
        ordered: bool,
        items: &[Item],
        left: f32,
        width: f32,
        size: f32,
        margin: f32,
    ) -> Result<(), Error> {
        let sep = 0.5 * size;
        let depth = self.lists;
        self.lists += 1;
        self.entries.push(Entry::Skip(0.8 * size));
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.entries.push(Entry::Skip(0.4 * size));
            }
            let first = self.entries.len();
            self.blocks(&item.blocks, left + margin, width - margin, size)?;
            let label = match &item.label {
                Some(label) => paragraph::set(
                    self.fonts,
                    label,
                    size,
                    self.widths.at_line(width),
                    0.0,
                    Align::Left,
                )?
                .into_iter()
                .next()
                .map(|l| {
                    let w = label_width(&l);
                    (l.marks, w)
                }),
                None => {
                    let text = if ordered {
                        enumeration(depth, i + 1)
                    } else {
                        bullet(depth).into()
                    };
                    let shaped = text::shape(self.fonts, Face::Regular, size, &text);
                    let w = shaped.width;
                    Some((
                        vec![Mark::glyphs(0.0, 0.0, shaped.glyphs, shaped.text, 0..0)],
                        w,
                    ))
                }
            };
            let Some((marks, label_width)) = label else {
                continue;
            };
            let x = left + margin - sep - label_width;
            let line = self.entries[first..].iter_mut().find_map(|e| match e {
                Entry::Line(line, _) => Some(line),
                _ => None,
            });
            match line {
                Some(line) => line
                    .marks
                    .extend(marks.into_iter().map(|m| m.shifted(x, 0.0))),
                None => self.push_line(
                    Line {
                        height: 0.7 * size,
                        depth: 0.3 * size,
                        marks: marks.into_iter().map(|m| m.shifted(x, 0.0)).collect(),
                    },
                    0.0,
                    size,
                ),
            }
        }
        self.entries.push(Entry::Skip(0.8 * size));
        self.lists -= 1;
        Ok(())
    }

    // the caption's marks from its top, and its height
    fn caption(
        &self,
        label: &str,
        caption: &[Inline],
        width: f32,
        size: f32,
    ) -> Result<(Vec<Mark>, f32), Error> {
        let mut marks = Vec::new();
        let mut y = 0.0;
        // \abovecaptionskip
        y += 10.0;
        let mut inlines = vec![
            Inline::Text(label.to_string(), Style::default(), 0..0),
            Inline::Space,
        ];
        inlines.extend(caption.iter().cloned());
        // \@makecaption centers a caption that fits on one line
        let mut lines = paragraph::set(
            self.fonts,
            &inlines,
            size,
            self.widths.at_line(width),
            0.0,
            Align::Justify,
        )?;
        if lines.len() == 1 {
            lines = paragraph::set(
                self.fonts,
                &inlines,
                size,
                self.widths.at_line(width),
                0.0,
                Align::Center,
            )?;
        }
        let skip = baseline_skip(size);
        for (i, line) in lines.into_iter().enumerate() {
            let baseline = y + if i == 0 { line.height } else { skip };
            marks.extend(line.marks.into_iter().map(|m| m.shifted(0.0, baseline)));
            y = baseline;
        }
        y += 0.3 * size;
        Ok((marks, y))
    }

    fn set_table(&mut self, table: &Table, width: f32, size: f32) -> Result<table::Set, Error> {
        let set = table::set(self.fonts, table, size, self.widths.at_line(width))?;
        if set.width > width + 0.5 {
            self.warnings.push(Warning {
                message: format!(
                    "this table is {:.1}pt wide and runs past the {width:.1}pt text",
                    set.width
                ),
                span: table.span.clone(),
            });
        }
        Ok(set)
    }

    // a table float, with the caption (its marks and height) where the
    // source puts it
    fn table_float(
        &mut self,
        table: &Table,
        mut caption: Option<(Vec<Mark>, f32)>,
        caption_above: bool,
        centered: bool,
        width: f32,
        size: f32,
    ) -> Result<Float, Error> {
        let set = self.set_table(table, width, size)?;
        let mut marks = Vec::new();
        let mut y = 0.0;
        let mut put_caption = |y: &mut f32, marks: &mut Vec<Mark>| {
            if let Some((caption, height)) = caption.take() {
                marks.extend(caption.into_iter().map(|m| m.shifted(0.0, *y)));
                *y += height;
            }
        };
        if caption_above {
            put_caption(&mut y, &mut marks);
        }
        let x = if centered {
            (width - set.width) / 2.0
        } else {
            0.0
        };
        for row in set.rows {
            y += row.above + row.height;
            marks.extend(row.marks.into_iter().map(|m| m.shifted(x, y)));
            y += row.depth;
        }
        y += set.below;
        put_caption(&mut y, &mut marks);
        Ok(Float { height: y, marks })
    }

    // a tabular in the text, one line to a row. LaTeX never breaks a
    // tabular, so the rows are kept together unless they fill a page
    fn tabular(&mut self, table: &Table, left: f32, width: f32, size: f32) -> Result<(), Error> {
        let set = self.set_table(table, width, size)?;
        let x = left
            + if self.align == Align::Center {
                (width - set.width) / 2.0
            } else {
                0.0
            };
        // the first row sits a line below the text before it, and each
        // later row exactly the gap above it and its own height below
        // the row before. The hair keeps rounding from taking a `lineskip`.
        let mut above = None;
        for row in set.rows {
            let skip = match above {
                None => baseline_skip(size),
                Some(depth) => {
                    self.entries.push(Entry::Keep);
                    depth + row.height + 0.001
                }
            };
            above = Some(row.depth);
            self.entries.push(Entry::Skip(row.above));
            let marks = row.marks.into_iter().map(|m| m.shifted(x, 0.0)).collect();
            let line = Line {
                height: row.height,
                depth: row.depth,
                marks,
            };
            self.entries.push(Entry::Line(line, skip));
        }
        self.entries.push(Entry::Skip(set.below));
        Ok(())
    }
}

fn label_width(line: &Line) -> f32 {
    extent(&line.marks)
}

/// The right edge of the marks, from the origin they are placed against.
fn extent(marks: &[Mark]) -> f32 {
    marks
        .iter()
        .map(|m| match m {
            Mark {
                x,
                kind: Kind::Glyphs { glyphs, .. },
                ..
            } => glyphs
                .iter()
                .map(|g| x + g.x + g.advance)
                .fold(0.0, f32::max),
            Mark {
                x,
                kind: Kind::Rule { width, .. } | Kind::Image { width, .. },
                ..
            } => x + width,
        })
        .fold(0.0, f32::max)
}

// itemize's labels by depth: \textbullet, \textendash, \textasteriskcentered, \textperiodcentered
fn bullet(depth: usize) -> &'static str {
    ["\u{2022}", "\u{2013}", "\u{2217}", "\u{00b7}"][depth.min(3)]
}

// enumerate's labels by depth: 1. (a) i. A.
fn enumeration(depth: usize, n: usize) -> String {
    match depth {
        0 => format!("{n}."),
        1 => format!("({})", (b'a' + ((n - 1) % 26) as u8) as char),
        2 => format!("{}.", roman(n)),
        _ => format!("{}.", (b'A' + ((n - 1) % 26) as u8) as char),
    }
}

fn roman(mut n: usize) -> String {
    let mut out = String::new();
    for (value, digits) in [(10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= value {
            out.push_str(digits);
            n -= value;
        }
    }
    out
}
