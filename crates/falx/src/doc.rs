//! The document a source tree describes: blocks of styled text with
//! sections, equations and figures numbered and references resolved.

use std::collections::HashMap;
use std::ops::Range;

use crate::colour::Colour;
pub use crate::lang::Constant;
use crate::lang::{self, Arg, Body, Command, Environment, Error, Label, Math, Node, Span};
use crate::math;

/// A typeset-ready document.
#[derive(Clone, Debug)]
pub struct Document {
    pub paper: Paper,
    /// The body font size in points: 10, 11 or 12.
    pub size: f32,
    /// The number of text columns: 2 with the `twocolumn` class option,
    /// and 1 otherwise.
    pub columns: u8,
    /// The constants the preamble defines, in definition order.
    pub constants: Vec<Constant>,
    pub blocks: Vec<Block>,
}

impl Document {
    /// The images the figures embed, in document order.
    pub fn images(&self) -> Vec<&Image> {
        let mut found = Vec::new();
        collect_images(&self.blocks, &mut found);
        found
    }

    /// The `.bib` files `\bibliography` names, without the extension.
    pub fn bibliographies(&self) -> Vec<&BibFile> {
        self.blocks
            .iter()
            .filter_map(|block| match block {
                Block::Bibliography { files, .. } => Some(files),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// True when the two are the same document: equal once both are
    /// [`normalised`](Document::normalised).
    pub fn same_as(&self, other: &Document) -> bool {
        let Document {
            paper,
            size,
            columns,
            constants,
            blocks,
        } = self.normalised();
        let other = other.normalised();
        paper == other.paper
            && size == other.size
            && columns == other.columns
            && constants == other.constants
            && blocks == other.blocks
    }

    /// The document with every byte span empty and each formula's source
    /// trimmed, with its typed characters written as commands.
    pub fn normalised(&self) -> Document {
        let mut document = self.clone();
        document.constants.iter_mut().for_each(|c| c.start = 0);
        normalise_blocks(&mut document.blocks);
        document
    }
}

fn normalise_blocks(blocks: &mut [Block]) {
    for block in blocks {
        match block {
            Block::Title {
                title,
                authors,
                date,
            } => {
                normalise_inlines(title);
                authors.iter_mut().for_each(|a| normalise_inlines(a));
                normalise_inlines(date);
            }
            Block::Heading { title: inlines, .. } | Block::Paragraph { inlines, .. } => {
                normalise_inlines(inlines)
            }
            Block::Equation { formula, .. } => normalise_formula(formula),
            Block::Align { rows, .. } => {
                for row in rows {
                    normalise_formula(&mut row.formula);
                }
            }
            Block::Figure { rows, caption, .. } => {
                for panel in rows.iter_mut().flatten() {
                    normalise_blocks(&mut panel.content);
                    normalise_inlines(panel.caption.as_deref_mut().unwrap_or_default());
                }
                normalise_inlines(caption.as_deref_mut().unwrap_or_default());
            }
            Block::Image(image) => image.span = 0..0,
            Block::Table { table, caption, .. } => {
                normalise_table(table);
                normalise_inlines(caption.as_deref_mut().unwrap_or_default());
            }
            Block::Tabular(table) => normalise_table(table),
            Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
                normalise_blocks(inner)
            }
            Block::List { items, .. } => {
                for item in items {
                    normalise_inlines(item.label.as_deref_mut().unwrap_or_default());
                    normalise_blocks(&mut item.blocks);
                }
            }
            Block::Bibliography { files, items, .. } => {
                files.iter_mut().for_each(|file| file.span = 0..0);
                items
                    .iter_mut()
                    .for_each(|item| normalise_inlines(&mut item.inlines));
            }
            Block::SwitchColumns { preface, .. } => normalise_blocks(preface),
            Block::Multicols {
                preface, blocks, ..
            } => {
                normalise_blocks(preface);
                normalise_blocks(blocks);
            }
            Block::NewPage | Block::ClearPage => {}
        }
    }
}

fn normalise_table(table: &mut Table) {
    table.span = 0..0;
    for row in &mut table.rows {
        match row {
            Row::Cells(cells) => {
                for cell in cells {
                    cell.span = 0..0;
                    normalise_inlines(&mut cell.inlines);
                }
            }
            Row::Rule(_, span) => *span = 0..0,
        }
    }
}

fn normalise_inlines(inlines: &mut [Inline]) {
    for inline in inlines {
        match inline {
            Inline::Text(_, _, span) => *span = 0..0,
            Inline::Math(formula, _) => normalise_formula(formula),
            Inline::Ref(r) => r.span = 0..0,
            Inline::Cite(c) => c.span = 0..0,
            Inline::Constant { inlines, span, .. } => {
                *span = 0..0;
                normalise_inlines(inlines);
            }
            Inline::Space | Inline::Tie | Inline::LineBreak => {}
            Inline::Kern(_) | Inline::Skip(_) => {}
        }
    }
}

fn normalise_formula(formula: &mut Formula) {
    formula.start = 0;
    formula.source = math::typed_as_commands(formula.source.trim()).into_owned();
}

/// Call `f` on each citation in `blocks`, in document order.
pub(crate) fn for_each_cite(blocks: &mut [Block], f: &mut dyn FnMut(&mut Citation)) {
    for block in blocks {
        match block {
            Block::Title {
                title,
                authors,
                date,
            } => {
                cites(title, f);
                for author in authors {
                    cites(author, f);
                }
                cites(date, f);
            }
            Block::Heading { title: text, .. } | Block::Paragraph { inlines: text, .. } => {
                cites(text, f)
            }
            Block::Figure { rows, caption, .. } => {
                for panel in rows.iter_mut().flatten() {
                    for_each_cite(&mut panel.content, f);
                    cites(panel.caption.as_deref_mut().unwrap_or_default(), f);
                }
                cites(caption.as_deref_mut().unwrap_or_default(), f);
            }
            Block::Table { table, caption, .. } => {
                cites(caption.as_deref_mut().unwrap_or_default(), f);
                table_cites(table, f);
            }
            Block::Tabular(table) => table_cites(table, f),
            Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
                for_each_cite(inner, f)
            }
            Block::List { items, .. } => {
                for item in items {
                    cites(item.label.as_deref_mut().unwrap_or_default(), f);
                    for_each_cite(&mut item.blocks, f);
                }
            }
            Block::Equation { .. }
            | Block::Image(_)
            | Block::Align { .. }
            | Block::Bibliography { .. }
            | Block::NewPage
            | Block::ClearPage => {}
            Block::SwitchColumns { preface, .. } => for_each_cite(preface, f),
            Block::Multicols {
                preface, blocks, ..
            } => {
                for_each_cite(preface, f);
                for_each_cite(blocks, f);
            }
        }
    }
}

fn cites(inlines: &mut [Inline], f: &mut dyn FnMut(&mut Citation)) {
    for inline in inlines {
        match inline {
            Inline::Cite(c) => f(c),
            Inline::Constant { inlines, .. } => cites(inlines, f),
            _ => {}
        }
    }
}

fn table_cites(table: &mut Table, f: &mut dyn FnMut(&mut Citation)) {
    for row in &mut table.rows {
        if let Row::Cells(cells) = row {
            for cell in cells {
                cites(&mut cell.inlines, f);
            }
        }
    }
}

fn collect_images<'d>(blocks: &'d [Block], found: &mut Vec<&'d Image>) {
    for block in blocks {
        match block {
            Block::Figure { rows, .. } => {
                for panel in rows.iter().flatten() {
                    collect_images(&panel.content, found);
                }
            }
            Block::Image(image) => found.push(image),
            Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
                collect_images(inner, found)
            }
            Block::List { items, .. } => {
                for item in items {
                    collect_images(&item.blocks, found);
                }
            }
            Block::Title { .. }
            | Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::Equation { .. }
            | Block::Align { .. }
            | Block::Tabular(_)
            | Block::Table { .. }
            | Block::Bibliography { .. }
            | Block::NewPage
            | Block::ClearPage => {}
            Block::SwitchColumns { preface, .. } => collect_images(preface, found),
            Block::Multicols {
                preface, blocks, ..
            } => {
                collect_images(preface, found);
                collect_images(blocks, found);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    Letter,
    A4,
}

impl Paper {
    /// The width and height in points.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::Letter => (612.0, 792.0),
            Paper::A4 => (595.276, 841.89),
        }
    }
}

/// The letters of a float's placement argument. The order they are
/// written in does not matter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// `h`, here.
    pub here: bool,
    /// `t`, the top of a page.
    pub top: bool,
    /// `b`, the bottom of a page.
    pub bottom: bool,
    /// `p`, a page of floats.
    pub page: bool,
    /// `!`.
    pub force: bool,
}

impl Placement {
    /// Read the placement argument of a `figure` or `table`.
    fn read(arg: &Option<Arg<'_>>) -> Result<Option<Placement>, Error> {
        let Some(arg) = arg else {
            return Ok(None);
        };
        let mut placement = Placement::default();
        for c in arg.raw().chars() {
            match c {
                'h' => placement.here = true,
                't' => placement.top = true,
                'b' => placement.bottom = true,
                'p' => placement.page = true,
                '!' => placement.force = true,
                ' ' => {}
                _ => {
                    return Err(Error::new(
                        "a placement takes the letters `h`, `t`, `b`, `p` and `!`",
                        arg.span(),
                    ));
                }
            }
        }
        if placement == Placement::default() {
            return Err(Error::new(
                "a placement needs at least one of `h`, `t`, `b`, `p` and `!`",
                arg.span(),
            ));
        }
        Ok(Some(placement))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Title {
        title: Vec<Inline>,
        authors: Vec<Vec<Inline>>,
        date: Vec<Inline>,
    },
    Abstract(Vec<Block>),
    Heading {
        /// 1 for a section, 2 for a subsection, 3 for a subsubsection.
        level: u8,
        number: Option<String>,
        title: Vec<Inline>,
        /// The `\label` keys that name this section, in source order.
        labels: Vec<String>,
    },
    Paragraph {
        indent: bool,
        inlines: Vec<Inline>,
    },
    Equation {
        number: Option<String>,
        formula: Formula,
        /// The `\label` keys that name this equation, in source order.
        labels: Vec<String>,
    },
    /// An `align` or `gather` display: one row to a line, and a number and
    /// labels to a row. The rows set as one block that does not break
    /// across pages.
    Align {
        kind: AlignKind,
        rows: Vec<AlignRow>,
    },
    /// A `figure` float: rows of panels, then the caption.
    Figure {
        number: String,
        /// True for `figure*`, which spans both columns.
        spanning: bool,
        /// The placement argument, such as `[ht]`, or `None` without one.
        placement: Option<Placement>,
        /// The panels in source order. A blank line or `\\` starts a
        /// new row, and a row too wide for the line wraps.
        rows: Vec<Vec<Panel>>,
        caption: Option<Vec<Inline>>,
        /// The `\label` keys that name this figure, in source order.
        labels: Vec<String>,
    },
    /// A `table` float: a `tabular` with a caption above or below it.
    Table {
        number: String,
        /// True for `table*`, which spans both columns.
        spanning: bool,
        /// The placement argument, such as `[ht]`, or `None` without one.
        placement: Option<Placement>,
        /// The keys of the `\label`s in the table.
        labels: Vec<String>,
        table: Table,
        caption: Option<Vec<Inline>>,
        /// True when the source writes `\caption` before the `tabular`.
        caption_above: bool,
        /// True when the source has `\centering`.
        centered: bool,
    },
    /// A `tabular` that is not in a float.
    Tabular(Table),
    /// An `\includegraphics` in a figure or a panel.
    Image(Image),
    /// `\bibliography`. `items` is empty until [`cite::resolve`] runs.
    ///
    /// [`cite::resolve`]: crate::cite::resolve
    Bibliography {
        style: BibStyle,
        files: Vec<BibFile>,
        items: Vec<Bibitem>,
    },
    List {
        ordered: bool,
        items: Vec<Item>,
    },
    Quote(Vec<Block>),
    Center(Vec<Block>),
    /// `\newpage`: ends the column, or the page in one column.
    NewPage,
    /// `\clearpage`: ends the page.
    ClearPage,
    /// `\twocolumn` or `\onecolumn`: a new page in `columns` columns,
    /// with `preface` across the top of it.
    SwitchColumns {
        columns: u8,
        preface: Vec<Block>,
    },
    /// `multicols`: `blocks` set in `columns` balanced columns, below
    /// `preface` across them.
    Multicols {
        columns: u8,
        preface: Vec<Block>,
        blocks: Vec<Block>,
    },
}

/// A box in a figure: a loose image or `tabular`, a `minipage`, or a
/// `subfigure`.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub kind: PanelKind,
    /// The space before the panel in its row. The first panel of a row
    /// has no space before it unless this is a `Fill` or a length.
    pub gap: Spacing,
    /// The width the environment names. A loose image or `tabular` has
    /// none and is as wide as its content.
    pub width: Option<Width>,
    pub align: VAlign,
    /// True when the source has `\centering` in the panel.
    pub centered: bool,
    pub content: Vec<Block>,
    /// The subcaption of a `subfigure`.
    pub caption: Option<Vec<Inline>>,
    /// The keys of the `\label`s in the panel.
    pub labels: Vec<String>,
}

impl Panel {
    /// An image put straight into the figure.
    pub fn image(image: Image) -> Panel {
        Panel {
            content: vec![Block::Image(image)],
            ..Panel::loose()
        }
    }

    /// A panel with no content, set straight in the figure.
    fn loose() -> Panel {
        Panel {
            kind: PanelKind::Loose,
            gap: Spacing::Space,
            width: None,
            align: VAlign::Bottom,
            centered: false,
            content: Vec::new(),
            caption: None,
            labels: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    /// An `\includegraphics` or a `tabular` straight in the figure.
    Loose,
    Minipage,
    /// A `subfigure`, with the letter its subcaption and `\ref` take.
    Subfigure(char),
}

/// Where a panel sits against the others in its row, from the
/// `[b]`, `[t]` or `[c]` of its environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

/// The space between two panels in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spacing {
    /// An interword space, from a space or a newline.
    Space,
    /// `\hfill`: the room the row has left.
    Fill,
    /// `\quad` and `\hspace{1em}`.
    Em(f32),
    /// `\hspace{3mm}` and `\hspace{0.1\linewidth}`.
    Width(Width),
}

/// A `tabular`.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub spec: Spec,
    /// The cell rows and the horizontal rules between them, top to
    /// bottom. A row of cells covers at most as many columns as the
    /// spec has.
    pub rows: Vec<Row>,
    /// The source range of the whole environment.
    pub span: Span,
}

/// A column specification such as `@{}l|cp{3cm}@{}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub columns: Vec<Column>,
    /// What lies before the first column, between each two columns and
    /// after the last: `columns.len() + 1` gaps.
    pub gaps: Vec<Gap>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    pub align: CellAlign,
    /// The width of a `p{...}` column, whose cells are justified
    /// paragraphs; `None` for `l`, `c` and `r`.
    pub width: Option<Width>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellAlign {
    Left,
    Center,
    Right,
}

/// The space between two columns, or at an edge of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// How many `|` the gap holds.
    pub rules: u8,
    /// False when the gap has `@{}`, which drops the `\tabcolsep` on
    /// each side of it; true otherwise.
    pub padded: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Cells(Vec<Cell>),
    /// A rule and the source range of its command.
    Rule(Rule, Span),
}

/// A horizontal rule between rows.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Hline,
    /// booktabs `\toprule`.
    Top,
    /// booktabs `\midrule`.
    Mid,
    /// booktabs `\bottomrule`.
    Bottom,
    /// booktabs `\cmidrule`.
    Cmid {
        /// The columns it runs under, counted from 0: `2-3` is `1..3`.
        columns: Range<usize>,
        trim: Trim,
    },
}

/// The ends of a `\cmidrule` that its `(l)`, `(r)` or `(lr)` option
/// shortens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trim {
    pub left: bool,
    pub right: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub inlines: Vec<Inline>,
    /// The number of columns the cell covers: 1, or `n` from
    /// `\multicolumn{n}{...}{...}`.
    pub columns: usize,
    /// The one-column spec a `\multicolumn` gives the cell in place of
    /// the columns it covers.
    pub spec: Option<Spec>,
    /// The source range of the cell's text, or of the whole
    /// `\multicolumn`.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The label from `\item[...]`, in place of the bullet or number.
    pub label: Option<Vec<Inline>>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// The path as written in `\includegraphics`.
    pub path: String,
    pub width: Option<Width>,
    pub span: Span,
}

/// An image width from `\includegraphics[width=...]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Points(f32),
    /// A fraction of the line width, from `0.5\linewidth`.
    Line(f32),
    /// A fraction of the column width, from `0.5\columnwidth`.
    Column(f32),
    /// A fraction of the width of the whole text block, from
    /// `0.5\textwidth`.
    Text(f32),
}

/// Whether the cells of an [`Block::Align`] line up in columns, as in
/// `align`, or each row is centered, as in `gather`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignKind {
    Align,
    Gather,
}

/// A row of an [`Block::Align`]. The formula keeps its `&` between cells.
#[derive(Clone, Debug, PartialEq)]
pub struct AlignRow {
    pub formula: Formula,
    /// `None` for a row that `\nonumber` or `\notag` turns off, and for
    /// every row of `align*`.
    pub number: Option<String>,
    /// The `\label` keys that name this row, in source order.
    pub labels: Vec<String>,
}

/// A formula and where it starts in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    pub source: String,
    pub start: usize,
}

impl Formula {
    /// The bytes of the source the formula spans.
    pub fn span(&self) -> Span {
        self.start..self.start + self.source.len()
    }
}

/// A bibliography style from `\bibliographystyle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BibStyle {
    Plain,
    Unsrt,
    PlainNat,
    UnsrtNat,
}

impl BibStyle {
    pub fn name(self) -> &'static str {
        match self {
            BibStyle::Plain => "plain",
            BibStyle::Unsrt => "unsrt",
            BibStyle::PlainNat => "plainnat",
            BibStyle::UnsrtNat => "unsrtnat",
        }
    }

    /// Whether the entries are sorted, rather than kept in the order of
    /// first citation.
    pub fn sorted(self) -> bool {
        matches!(self, BibStyle::Plain | BibStyle::PlainNat)
    }
}

/// A `.bib` file that `\bibliography` names.
#[derive(Clone, Debug, PartialEq)]
pub struct BibFile {
    /// The name as written, without `.bib`.
    pub name: String,
    /// The source range of the `\bibliography` command.
    pub span: Span,
}

/// A cited entry in the bibliography, with the number citations give it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bibitem {
    pub key: String,
    pub number: usize,
    pub inlines: Vec<Inline>,
    /// The Greek letters typed in the fields a style can print, sorted,
    /// which the LaTeX writer declares.
    pub greek: Vec<char>,
    /// Whether the entry has a `url` or a `doi`, which a style can
    /// print with `\url` or `\doi`.
    pub url: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiteKind {
    /// `\cite` or natbib's `\citep`, which set the same text.
    Paren,
    /// natbib's `\citet`.
    Text,
}

/// A `\cite`, `\citep` or `\citet`.
#[derive(Clone, Debug, PartialEq)]
pub struct Citation {
    pub keys: Vec<String>,
    pub kind: CiteKind,
    /// The note before the numbers, from `\citep[see][]{k}`.
    pub before: Option<String>,
    /// The note after the numbers, from `\citep[p.~3]{k}`.
    pub after: Option<String>,
    /// The style of the text around it, which the citation takes.
    pub style: Style,
    pub span: Span,
    /// The text it sets, such as `[1, 3]`. Empty until resolved.
    pub text: String,
    /// For `\citet`, who wrote each key, such as `Smith et al.`.
    pub authors: Vec<String>,
}

impl Citation {
    /// The text as words and spaces in the citation's style, for layout.
    pub fn inlines(&self) -> Vec<Inline> {
        let mut out = Vec::new();
        for (i, word) in self.text.split(' ').enumerate() {
            if i > 0 {
                out.push(Inline::Space);
            }
            out.push(Inline::Text(
                word.to_string(),
                self.style,
                self.span.clone(),
            ));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    /// Text, its style, and the source it came from. Text that falx
    /// adds, such as a figure's "Figure 1:", has an empty span.
    Text(String, Style, Span),
    Space,
    /// A space that does not break.
    Tie,
    LineBreak,
    /// Fixed space that does not break, in ems.
    Kern(f32),
    /// Fixed space that does not break, from `\hspace` with a length
    /// that is not in ems.
    Skip(Width),
    /// A formula in the colour of the text around it.
    Math(Formula, Option<Colour>),
    /// A `\ref` or `\eqref`.
    Ref(Reference),
    /// A `\cite`, `\citep` or `\citet`.
    Cite(Citation),
    /// A use of a constant in text: the text its value sets in the style
    /// around the use, every span in which is the use's.
    Constant {
        name: String,
        style: Style,
        inlines: Vec<Inline>,
        span: Span,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub key: String,
    /// True for `\eqref`, which puts the number in parentheses.
    pub paren: bool,
    /// The style of the text around it, which the number takes.
    pub style: Style,
    pub span: Span,
    /// The number the key names, such as `2.1`, without parentheses.
    pub number: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// The colour the source sets, or `None` for the ink.
    pub colour: Option<Colour>,
}

/// The packages falx implements, each with the options it accepts. A
/// document may load only these.
//
// an option is listed only when falx already sets the page as the
// option asks, so an option for a feature falx lacks is an error
const PACKAGES: &[(&str, &[&str])] = &[
    ("amsmath", &["reqno"]),
    ("amssymb", &[]),
    ("graphicx", &[]),
    ("url", &[]),
    (
        "hyperref",
        &["hidelinks", "pdfusetitle", "unicode", "breaklinks"],
    ),
    ("booktabs", &[]),
    ("natbib", &["numbers", "square"]),
    ("xcolor", &["rgb"]),
    ("upgreek", &[]),
    ("subcaption", &[]),
    ("multicol", &[]),
];

/// Build the document from its source. `today` is the text `\today`
/// and a missing `\date` print. The source may leave out
/// `\documentclass` and `\begin{document}`.
pub fn build(source: &str, today: &str) -> Result<Document, Error> {
    let tree = lang::parse(source)?;
    let nodes = tree.nodes;
    let mut builder = Builder {
        today: today.to_string(),
        constants: tree.constants,
        ..Builder::default()
    };
    let mut document = Document {
        paper: Paper::Letter,
        size: 10.0,
        columns: 1,
        constants: Vec::new(),
        blocks: Vec::new(),
    };
    let mut body: Option<&[Node<'_>]> = None;
    let mut preamble = false;
    for (n, node) in nodes.iter().enumerate() {
        match node {
            Node::Space(_) | Node::Par(_) => continue,
            Node::Command(c) if lang::PREAMBLE.contains(&c.name) => match c.name {
                "documentclass" if preamble => {
                    return Err(Error::new("`\\documentclass` must come first", node.span()));
                }
                "documentclass" => builder.class(c, &mut document)?,
                "usepackage" => builder.packages(c)?,
                "bibliographystyle" => builder.bib_style(c)?,
                "definecolor" => builder.define_colour(c)?,
                "DeclareUnicodeCharacter" => declared_character(c)?,
                _ => builder.meta(c)?,
            },
            Node::Environment(e) if e.name == "document" => {
                let Body::Nodes(inner) = &e.body else {
                    unreachable!("document is a text environment")
                };
                if let Some(node) = nodes[n + 1..]
                    .iter()
                    .find(|node| !matches!(node, Node::Space(_) | Node::Par(_)))
                {
                    return Err(Error::new(
                        "nothing may come after `\\end{document}`",
                        node.span(),
                    ));
                }
                body = Some(inner);
                break;
            }
            // a source without `\begin{document}` starts its body
            // at the first node the preamble does not take
            _ => {
                body = Some(&nodes[n..]);
                break;
            }
        }
        preamble = true;
    }
    let nodes = body.unwrap_or_default();
    document.blocks = builder.blocks(nodes, Style::default())?;
    builder.resolve(&mut document.blocks)?;
    document.constants = builder.constants;
    Ok(document)
}

/// The error in a formula that starts at byte `start` and may use
/// `constants`, at its place in the source.
pub(crate) fn formula_error(e: math::Error, start: usize, constants: &[Constant]) -> Error {
    let shift = |at: usize, span: Span| at + span.start..at + span.end;
    match e.constant {
        None => Error::new(e.message, shift(start, e.span)),
        Some((i, used)) => Error {
            message: e.message,
            span: shift(constants[i].start, e.span),
            used: Some(shift(start, used)),
        },
    }
}

#[derive(Default)]
struct Builder {
    today: String,
    constants: Vec<Constant>,
    /// The colours `\definecolor` has defined, by name.
    colours: HashMap<String, Colour>,
    title: Option<Vec<Inline>>,
    authors: Vec<Vec<Inline>>,
    date: Option<Vec<Inline>>,
    sections: [u32; 3],
    equations: u32,
    figures: u32,
    tables: u32,
    /// The style `\bibliographystyle` names.
    bib_style: Option<BibStyle>,
    /// Whether a `\bibliography` has been read.
    bibliography: bool,
    /// How deep the blocks being built are nested.
    depth: u32,
    /// What the blocks being built sit in.
    within: Within,
    /// The number a `\label` takes: the section, equation or figure
    /// last numbered.
    current: String,
    /// The kind of block `current` numbers, or `None` before the first.
    current_kind: Option<Kind>,
    /// The number each `\label` key names.
    numbers: HashMap<String, String>,
    /// The keys that name each numbered block, in source order.
    keys: HashMap<(Kind, String), Vec<String>>,
}

/// The kind of block a `\label` names. Each kind numbers its own
/// sequence, so a kind and a number name one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Section,
    Equation,
    Figure,
    Table,
}

/// What the blocks being built sit in, which limits the floats and page
/// breaks they may hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Within {
    #[default]
    Body,
    /// The optional argument of the command or environment named.
    Preface(&'static str),
    Multicols,
}

/// The paragraph being gathered while blocks are built.
struct Open {
    indent: bool,
    inlines: Vec<Inline>,
}

impl Builder {
    fn class(&mut self, c: &Command<'_>, document: &mut Document) -> Result<(), Error> {
        let name = required(c, 1);
        if name.raw().trim() != "article" {
            return Err(Error::new(
                "falx sets only the `article` class",
                name.span(),
            ));
        }
        if let Some(options) = &c.args[0] {
            for option in options.raw().split(',').map(str::trim) {
                match option {
                    "10pt" => document.size = 10.0,
                    "11pt" => document.size = 11.0,
                    "12pt" => document.size = 12.0,
                    "letterpaper" => document.paper = Paper::Letter,
                    "a4paper" => document.paper = Paper::A4,
                    "onecolumn" => document.columns = 1,
                    "twocolumn" => document.columns = 2,
                    "" => {}
                    _ => {
                        return Err(Error::new(
                            format!("falx does not know the class option `{option}`"),
                            options.span(),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn packages(&self, c: &Command<'_>) -> Result<(), Error> {
        let names = required(c, 1);
        for name in names
            .raw()
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            let Some((_, accepted)) = PACKAGES.iter().find(|(known, _)| *known == name) else {
                return Err(Error::new(
                    format!("falx does not implement the package `{name}`"),
                    names.span(),
                ));
            };
            let Some(options) = &c.args[0] else {
                continue;
            };
            // LaTeX passes each option to every package the
            // command names
            for option in options
                .raw()
                .split(',')
                .map(str::trim)
                .filter(|o| !o.is_empty())
            {
                if !accepted.contains(&option) {
                    return Err(Error::new(
                        format!(
                            "falx does not take the option `{option}` for the package `{name}`"
                        ),
                        options.span(),
                    ));
                }
            }
        }
        Ok(())
    }

    fn define_colour(&mut self, c: &Command<'_>) -> Result<(), Error> {
        let (name, model, spec) = (required(c, 0), required(c, 1), required(c, 2));
        let colour = Colour::define(model.raw().trim(), spec.raw().trim())
            .map_err(|message| Error::new(message, spec.span()))?;
        self.colours.insert(name.raw().trim().to_string(), colour);
        Ok(())
    }

    /// The colour `\textcolor` or `\color` names, from its optional model
    /// and its required colour.
    fn colour(&self, model: Option<&Arg<'_>>, spec: &Arg<'_>) -> Result<Colour, Error> {
        let spec_text = spec.raw().trim();
        match model {
            Some(model) => Colour::define(model.raw().trim(), spec_text),
            None => Colour::parse(spec_text, &self.colours),
        }
        .map_err(|message| Error::new(message, spec.span()))
    }

    fn meta(&mut self, c: &Command<'_>) -> Result<(), Error> {
        let Some(Arg::Nodes(nodes, _)) = &c.args[0] else {
            unreachable!("title, author and date take text")
        };
        match c.name {
            "title" => self.title = Some(self.inlines(nodes, Style::default())?),
            "date" => self.date = Some(self.inlines(nodes, Style::default())?),
            _ => {
                let mut author = Vec::new();
                for node in nodes {
                    match node {
                        Node::Command(c) if c.name == "and" => {
                            self.authors.push(trim(std::mem::take(&mut author)));
                        }
                        node => self.inline(node, Style::default(), &mut author)?,
                    }
                }
                self.authors.push(trim(author));
            }
        }
        Ok(())
    }

    fn add_label(&mut self, key: &str) {
        self.numbers.insert(key.to_string(), self.current.clone());
        if let Some(kind) = self.current_kind {
            self.keys
                .entry((kind, self.current.clone()))
                .or_default()
                .push(key.to_string());
        }
    }

    fn blocks(&mut self, nodes: &[Node<'_>], style: Style) -> Result<Vec<Block>, Error> {
        self.depth += 1;
        let mut blocks = Vec::new();
        let mut open = Open {
            indent: true,
            inlines: Vec::new(),
        };
        for node in nodes {
            match node {
                Node::Par(_) => par(&mut open, &mut blocks),
                Node::Command(c) if c.name == "par" => par(&mut open, &mut blocks),
                Node::Command(c) if c.name == "noindent" => open.indent = false,
                Node::Command(c) if c.name == "bibliographystyle" => self.bib_style(c)?,
                Node::Command(c) => match self.block_command(c)? {
                    Some(block) => {
                        close(&mut open, &mut blocks);
                        let heading = matches!(block, Block::Heading { .. } | Block::Title { .. });
                        blocks.push(block);
                        // LaTeX does not indent the first paragraph
                        // after a heading
                        open.indent = !heading;
                    }
                    None => self.inline(node, style, &mut open.inlines)?,
                },
                Node::Math(m) if m.display => {
                    close(&mut open, &mut blocks);
                    blocks.push(self.equation(m, false)?);
                    open.indent = false;
                }
                Node::Environment(e) => {
                    close(&mut open, &mut blocks);
                    blocks.push(self.environment(e, style)?);
                    open.indent = e.name == "abstract";
                }
                node => self.inline(node, style, &mut open.inlines)?,
            }
        }
        close(&mut open, &mut blocks);
        self.depth -= 1;
        Ok(blocks)
    }

    fn bib_style(&mut self, c: &Command<'_>) -> Result<(), Error> {
        let name = required(c, 0);
        let style = match name.raw().trim() {
            "plain" => BibStyle::Plain,
            "unsrt" => BibStyle::Unsrt,
            "plainnat" => BibStyle::PlainNat,
            "unsrtnat" => BibStyle::UnsrtNat,
            other => {
                return Err(Error::new(
                    format!(
                        "falx knows the bibliography styles `plain`, `unsrt`, `plainnat` \
                         and `unsrtnat`, not `{other}`"
                    ),
                    name.span(),
                ));
            }
        };
        self.bib_style = Some(style);
        Ok(())
    }

    fn bibliography(&mut self, c: &Command<'_>) -> Result<Block, Error> {
        if self.depth > 1 {
            return Err(Error::new(
                "`\\bibliography` goes at the top level of the document",
                c.span.clone(),
            ));
        }
        if self.bibliography {
            return Err(Error::new(
                "a document has one `\\bibliography`",
                c.span.clone(),
            ));
        }
        self.bibliography = true;
        let files = required(c, 0)
            .raw()
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| BibFile {
                name: name.to_string(),
                span: c.span.clone(),
            })
            .collect();
        Ok(Block::Bibliography {
            style: BibStyle::Plain,
            files,
            items: Vec::new(),
        })
    }

    fn block_command(&mut self, c: &Command<'_>) -> Result<Option<Block>, Error> {
        let level = match c.name {
            "section" => 1,
            "subsection" => 2,
            "subsubsection" => 3,
            "maketitle" => {
                let Some(title) = self.title.clone() else {
                    return Err(Error::new(
                        "`\\maketitle` needs a `\\title` first",
                        c.span.clone(),
                    ));
                };
                let date = match &self.date {
                    Some(date) => date.clone(),
                    None => {
                        let mut date = Vec::new();
                        push_words(&mut date, &self.today, Style::default(), &c.span);
                        date
                    }
                };
                return Ok(Some(Block::Title {
                    title,
                    authors: self.authors.clone(),
                    date,
                }));
            }
            "newpage" | "clearpage" if self.within == Within::Multicols => {
                return Err(Error::new(
                    format!("`\\{}` cannot go in `multicols`", c.name),
                    c.span.clone(),
                ));
            }
            "newpage" => return Ok(Some(Block::NewPage)),
            "clearpage" => return Ok(Some(Block::ClearPage)),
            "onecolumn" | "twocolumn" => return self.switch_columns(c).map(Some),
            "bibliography" => return self.bibliography(c).map(Some),
            "documentclass"
            | "usepackage"
            | "DeclareUnicodeCharacter"
            | "title"
            | "author"
            | "date" => {
                return Err(Error::new(
                    format!("`\\{}` belongs before the document's text", c.name),
                    c.span.clone(),
                ));
            }
            _ => return Ok(None),
        };
        let Some(Arg::Nodes(title, _)) = &c.args[1] else {
            unreachable!("headings take text")
        };
        let title = self.inlines(title, Style::default())?;
        let number = if c.star {
            None
        } else {
            let depth = level as usize - 1;
            self.sections[depth] += 1;
            for deeper in &mut self.sections[depth + 1..] {
                *deeper = 0;
            }
            let parts: Vec<String> = self.sections[..=depth].iter().map(u32::to_string).collect();
            let number = parts.join(".");
            self.current = number.clone();
            self.current_kind = Some(Kind::Section);
            Some(number)
        };
        Ok(Some(Block::Heading {
            level,
            number,
            title,
            labels: Vec::new(),
        }))
    }

    fn switch_columns(&mut self, c: &Command<'_>) -> Result<Block, Error> {
        if self.depth > 1 {
            return Err(Error::new(
                format!("`\\{}` goes at the top level of the document", c.name),
                c.span.clone(),
            ));
        }
        let preface = match c.args.first() {
            Some(Some(Arg::Nodes(nodes, _))) => self.preface(nodes, "`\\twocolumn`")?,
            _ => Vec::new(),
        };
        Ok(Block::SwitchColumns {
            columns: if c.name == "twocolumn" { 2 } else { 1 },
            preface,
        })
    }

    fn preface(&mut self, nodes: &[Node<'_>], owner: &'static str) -> Result<Vec<Block>, Error> {
        let within = std::mem::replace(&mut self.within, Within::Preface(owner));
        let preface = self.blocks(nodes, Style::default());
        self.within = within;
        preface
    }

    fn multicols(
        &mut self,
        e: &Environment<'_>,
        nodes: &[Node<'_>],
        style: Style,
    ) -> Result<Block, Error> {
        if self.depth > 1 {
            return Err(Error::new(
                "`multicols` goes at the top level of the document",
                e.span.clone(),
            ));
        }
        let count = e.args[0]
            .as_ref()
            .expect("the parser reads every required argument");
        let columns = count.raw().trim().parse::<u8>().ok();
        let Some(columns) = columns.filter(|n| (2..=10).contains(n)) else {
            return Err(Error::new(
                "`multicols` takes a number of columns from 2 to 10",
                count.span(),
            ));
        };
        let preface = match &e.args[1] {
            Some(Arg::Nodes(nodes, _)) => self.preface(nodes, "`multicols`")?,
            _ => Vec::new(),
        };
        let within = std::mem::replace(&mut self.within, Within::Multicols);
        let blocks = self.blocks(nodes, style);
        self.within = within;
        Ok(Block::Multicols {
            columns,
            preface,
            blocks: blocks?,
        })
    }

    fn equation(&mut self, m: &Math<'_>, numbered: bool) -> Result<Block, Error> {
        let formula = Formula {
            source: m.formula.clone(),
            start: m.formula_start,
        };
        let number = numbered.then(|| {
            self.equations += 1;
            self.current = self.equations.to_string();
            self.current_kind = Some(Kind::Equation);
            self.current.clone()
        });
        for label in &m.labels {
            self.add_label(label.name);
        }
        Ok(Block::Equation {
            number,
            formula,
            labels: Vec::new(),
        })
    }

    /// The rows of an `align` or `gather`, numbered unless the environment
    /// is starred or the row says `\nonumber` or `\notag`.
    fn align(&mut self, m: &Math<'_>, name: &str) -> Result<Block, Error> {
        let starred = name.ends_with('*');
        let ranges = math::split_rows(&m.formula).map_err(|e| {
            Error::new(
                e.message,
                m.formula_start + e.span.start..m.formula_start + e.span.end,
            )
        })?;
        let mut rows = Vec::with_capacity(ranges.len());
        for range in ranges {
            let mut source = m.formula[range.clone()].to_string();
            let start = m.formula_start + range.start;
            let off = blank_commands(&mut source, &["\\nonumber", "\\notag"]);
            let formula = Formula { source, start };
            let labels: Vec<&Label<'_>> = m
                .labels
                .iter()
                .filter(|l| formula.span().contains(&l.span.start))
                .collect();
            if let Some(label) = labels.first()
                && (starred || off)
            {
                return Err(Error::new(
                    "a `\\label` needs a numbered row",
                    label.span.clone(),
                ));
            }
            let number = (!starred && !off).then(|| {
                self.equations += 1;
                self.current = self.equations.to_string();
                self.current_kind = Some(Kind::Equation);
                self.current.clone()
            });
            for label in labels {
                self.add_label(label.name);
            }
            rows.push(AlignRow {
                formula,
                number,
                labels: Vec::new(),
            });
        }
        let kind = if name.starts_with("gather") {
            AlignKind::Gather
        } else {
            AlignKind::Align
        };
        Ok(Block::Align { kind, rows })
    }

    fn environment(&mut self, e: &Environment<'_>, style: Style) -> Result<Block, Error> {
        let nodes = match &e.body {
            Body::Math(m) if matches!(e.name, "align" | "align*" | "gather" | "gather*") => {
                return self.align(m, e.name);
            }
            Body::Math(m) => {
                let numbered = e.name == "equation";
                if !numbered && let Some(label) = m.labels.first() {
                    return Err(Error::new(
                        "a `\\label` needs a numbered equation",
                        label.span.clone(),
                    ));
                }
                return self.equation(m, numbered);
            }
            Body::Nodes(nodes) => nodes,
        };
        match (self.within, e.name) {
            (Within::Preface(owner), "figure" | "figure*" | "table" | "table*") => {
                return Err(Error::new(
                    format!("a `{}` cannot go in the preface of {owner}", e.name),
                    e.span.clone(),
                ));
            }
            (Within::Multicols, "figure" | "table") => {
                return Err(Error::new(
                    format!("a `{0}` cannot go in `multicols`, and a `{0}*` can", e.name),
                    e.span.clone(),
                ));
            }
            _ => {}
        }
        match e.name {
            "abstract" => Ok(Block::Abstract(self.blocks(nodes, style)?)),
            "center" => Ok(Block::Center(self.blocks(nodes, style)?)),
            "quote" => Ok(Block::Quote(self.blocks(nodes, style)?)),
            "itemize" | "enumerate" => self.list(e, nodes, style),
            "multicols" => self.multicols(e, nodes, style),
            "figure" | "figure*" => {
                let mut figure = self.figure(nodes, Placement::read(&e.args[0])?)?;
                if let Block::Figure { spanning, .. } = &mut figure {
                    *spanning = e.name == "figure*";
                }
                Ok(figure)
            }
            "minipage" | "subfigure" => Err(Error::new(
                format!("a `{}` goes inside a `figure`", e.name),
                e.span.clone(),
            )),
            "table" | "table*" => {
                let mut table = self.table(nodes, Placement::read(&e.args[0])?)?;
                if let Block::Table { spanning, .. } = &mut table {
                    *spanning = e.name == "table*";
                }
                Ok(table)
            }
            "tabular" => Ok(Block::Tabular(self.tabular(e)?)),
            name => Err(Error::new(
                format!("`\\begin{{{name}}}` belongs only at the top of the file"),
                e.span.clone(),
            )),
        }
    }

    fn list(
        &mut self,
        e: &Environment<'_>,
        nodes: &[Node<'_>],
        style: Style,
    ) -> Result<Block, Error> {
        let mut items = Vec::new();
        let mut start = None;
        for (i, node) in nodes.iter().enumerate() {
            match node {
                Node::Command(c) if c.name == "item" => {
                    if let Some((label, from)) = start.take() {
                        items.push(self.item(label, &nodes[from..i], style)?);
                    }
                    let label = match &c.args[0] {
                        Some(Arg::Nodes(label, _)) => Some(self.inlines(label, style)?),
                        _ => None,
                    };
                    start = Some((label, i + 1));
                }
                Node::Space(_) | Node::Par(_) if start.is_none() => {}
                node if start.is_none() => {
                    return Err(Error::new("a list holds only `\\item`s", node.span()));
                }
                _ => {}
            }
        }
        if let Some((label, from)) = start {
            items.push(self.item(label, &nodes[from..], style)?);
        }
        if items.is_empty() {
            return Err(Error::new("this list has no `\\item`", e.span.clone()));
        }
        Ok(Block::List {
            ordered: e.name == "enumerate",
            items,
        })
    }

    fn item(
        &mut self,
        label: Option<Vec<Inline>>,
        nodes: &[Node<'_>],
        style: Style,
    ) -> Result<Item, Error> {
        let mut blocks = self.blocks(nodes, style)?;
        if let Some(Block::Paragraph { indent, .. }) = blocks.first_mut() {
            *indent = false;
        }
        Ok(Item { label, blocks })
    }

    fn figure(&mut self, nodes: &[Node<'_>], placement: Option<Placement>) -> Result<Block, Error> {
        self.figures += 1;
        let number = self.figures.to_string();
        self.current = number.clone();
        self.current_kind = Some(Kind::Figure);
        let mut rows: Vec<Vec<Panel>> = Vec::new();
        let mut caption = None;
        // the space read since the last panel, and whether the next
        // panel starts a row
        let mut gap = Spacing::Space;
        let mut new_row = true;
        let mut subfigures = 0u8;
        for node in nodes {
            let panel = match node {
                Node::Space(_) => continue,
                Node::Par(_) => {
                    new_row = true;
                    gap = Spacing::Space;
                    continue;
                }
                Node::Command(c) if c.name == "\\" => {
                    if let Some(skip) = &c.args[0] {
                        return Err(Error::new(
                            "falx does not read an extra row space after `\\\\`",
                            skip.span(),
                        ));
                    }
                    new_row = true;
                    gap = Spacing::Space;
                    continue;
                }
                Node::Command(c) if c.name == "centering" => continue,
                Node::Command(c) if let Some(between) = space_between(c)? => {
                    if gap != Spacing::Space {
                        return Err(Error::new(
                            "falx reads one space command between panels",
                            c.span.clone(),
                        ));
                    }
                    gap = between;
                    continue;
                }
                Node::Command(c) if c.name == "includegraphics" => Panel::image(image(c)?),
                Node::Environment(e) if e.name == "tabular" => Panel {
                    content: vec![Block::Tabular(self.tabular(e)?)],
                    ..Panel::loose()
                },
                Node::Environment(e) if e.name == "minipage" || e.name == "subfigure" => {
                    let letter = char::from(b'a' + subfigures % 26);
                    if e.name == "subfigure" {
                        subfigures += 1;
                    }
                    let panel = self.panel(e, letter, &number)?;
                    self.current = number.clone();
                    panel
                }
                Node::Command(c) if c.name == "caption" => {
                    let Some(Arg::Nodes(text, _)) = &c.args[1] else {
                        unreachable!("caption takes text")
                    };
                    caption = Some(self.inlines(text, Style::default())?);
                    continue;
                }
                Node::Command(c) if c.name == "label" => {
                    self.add_label(required(c, 0).raw());
                    continue;
                }
                node => {
                    return Err(Error::new(
                        "a figure holds `\\centering`, `\\includegraphics`, a `tabular`, \
                         `minipage`s, `subfigure`s, `\\caption` and `\\label`",
                        node.span(),
                    ));
                }
            };
            if new_row {
                rows.push(Vec::new());
                new_row = false;
            }
            let panel = Panel {
                gap: std::mem::replace(&mut gap, Spacing::Space),
                ..panel
            };
            rows.last_mut().expect("a row was just started").push(panel);
        }
        Ok(Block::Figure {
            number,
            spanning: false,
            placement,
            rows,
            caption,
            labels: Vec::new(),
        })
    }

    /// Read a `minipage` or a `subfigure`, whose subcaption takes `letter`.
    fn panel(&mut self, e: &Environment<'_>, letter: char, figure: &str) -> Result<Panel, Error> {
        let Body::Nodes(nodes) = &e.body else {
            unreachable!("minipage and subfigure are text environments")
        };
        let subfigure = e.name == "subfigure";
        let align = match e.args[0].as_ref().map(|a| a.raw().trim()) {
            None | Some("c") => VAlign::Center,
            Some("b") => VAlign::Bottom,
            Some("t") => VAlign::Top,
            Some(other) => {
                return Err(Error::new(
                    format!("falx reads the position `b`, `t` or `c`, not `{other}`"),
                    e.args[0].as_ref().map_or(e.span.clone(), Arg::span),
                ));
            }
        };
        let width_arg = e.args[1]
            .as_ref()
            .expect("the parser reads every required argument");
        let width = parse_width(width_arg.raw().trim()).ok_or_else(|| {
            Error::new(
                format!("falx cannot read the width `{}`", width_arg.raw()),
                width_arg.span(),
            )
        })?;
        if subfigure {
            self.current = format!("{figure}{letter}");
        }
        let mut panel = Panel {
            kind: if subfigure {
                PanelKind::Subfigure(letter)
            } else {
                PanelKind::Minipage
            },
            width: Some(width),
            align,
            ..Panel::loose()
        };
        // `\includegraphics`, `\centering`, `\caption` and `\label` end
        // the run of text before them
        let mut from = 0;
        for (i, node) in nodes.iter().enumerate() {
            let Node::Command(c) = node else { continue };
            if !matches!(
                c.name,
                "centering" | "includegraphics" | "caption" | "label"
            ) {
                continue;
            }
            panel
                .content
                .extend(self.blocks(&nodes[from..i], Style::default())?);
            from = i + 1;
            match c.name {
                "centering" => panel.centered = true,
                "includegraphics" => {
                    panel.content.push(Block::Image(image(c)?));
                }
                "caption" if subfigure => {
                    let Some(Arg::Nodes(text, _)) = &c.args[1] else {
                        unreachable!("caption takes text")
                    };
                    panel.caption = Some(self.inlines(text, Style::default())?);
                }
                "caption" => {
                    return Err(Error::new(
                        "a `minipage` has no `\\caption`; use a `subfigure`",
                        c.span.clone(),
                    ));
                }
                _ => self.add_label(required(c, 0).raw()),
            }
        }
        panel
            .content
            .extend(self.blocks(&nodes[from..], Style::default())?);
        Ok(panel)
    }

    fn table(&mut self, nodes: &[Node<'_>], placement: Option<Placement>) -> Result<Block, Error> {
        self.tables += 1;
        let number = self.tables.to_string();
        self.current = number.clone();
        self.current_kind = Some(Kind::Table);
        let mut table = None;
        let mut caption = None;
        let mut caption_above = false;
        let mut centered = false;
        for node in nodes {
            match node {
                Node::Space(_) | Node::Par(_) => {}
                Node::Command(c) if c.name == "centering" => centered = true,
                Node::Environment(e) if e.name == "tabular" && table.is_none() => {
                    table = Some(self.tabular(e)?);
                }
                Node::Command(c) if c.name == "caption" => {
                    let Some(Arg::Nodes(text, _)) = &c.args[1] else {
                        unreachable!("caption takes text")
                    };
                    caption_above = table.is_none();
                    caption = Some(self.inlines(text, Style::default())?);
                }
                Node::Command(c) if c.name == "label" => {
                    self.add_label(required(c, 0).raw());
                }
                node => {
                    return Err(Error::new(
                        "a table holds `\\centering`, one `tabular`, `\\caption` and `\\label`",
                        node.span(),
                    ));
                }
            }
        }
        let Some(table) = table else {
            return Err(Error::new(
                "a table needs a `tabular`",
                nodes.first().map_or(0..0, Node::span),
            ));
        };
        Ok(Block::Table {
            number,
            spanning: false,
            placement,
            labels: Vec::new(),
            table,
            caption,
            caption_above,
            centered,
        })
    }

    fn tabular(&mut self, e: &Environment<'_>) -> Result<Table, Error> {
        let Body::Nodes(nodes) = &e.body else {
            unreachable!("tabular is a text environment")
        };
        if let Some(position) = &e.args[0] {
            return Err(Error::new(
                "falx sets a `tabular` on its centre line; leave out `[...]`",
                position.span(),
            ));
        }
        let spec_arg = e.args[1]
            .as_ref()
            .expect("the parser reads every required argument");
        let spec = spec(spec_arg.raw(), &spec_arg.span())?;
        let mut rows = Vec::new();
        let mut cells: Vec<Cell> = Vec::new();
        // the nodes of the cell being read start at `from`; `multi` is
        // a `\multicolumn` that fills the cell
        let mut from = 0;
        let mut multi: Option<&Command<'_>> = None;
        let mut separator = e.span.start;
        for (i, node) in nodes.iter().enumerate() {
            let in_cell = multi.is_some() || !blank(&nodes[from..i]);
            match node {
                Node::Amp(span) => {
                    let cell = self.cell(&nodes[from..i], separator, multi.take())?;
                    cells.push(cell);
                    from = i + 1;
                    separator = span.end;
                }
                Node::Command(c) if c.name == "\\" => {
                    if let Some(skip) = &c.args[0] {
                        return Err(Error::new(
                            "falx does not read an extra row space after `\\\\`",
                            skip.span(),
                        ));
                    }
                    let cell = self.cell(&nodes[from..i], separator, multi.take())?;
                    cells.push(cell);
                    from = i + 1;
                    separator = c.span.end;
                    let row = std::mem::take(&mut cells);
                    check_row(&row, spec.columns.len())?;
                    rows.push(Row::Cells(row));
                }
                Node::Command(c) if c.name == "multicolumn" => {
                    if in_cell {
                        return Err(Error::new(
                            "a `\\multicolumn` fills a whole cell",
                            c.span.clone(),
                        ));
                    }
                    multi = Some(c);
                }
                Node::Command(c) if is_rule(c.name) => {
                    if in_cell || !cells.is_empty() {
                        return Err(Error::new(
                            format!("`\\{}` goes at the start of a row", c.name),
                            c.span.clone(),
                        ));
                    }
                    rows.push(Row::Rule(rule(c, spec.columns.len())?, c.span.clone()));
                    from = i + 1;
                }
                _ if multi.is_some() && !matches!(node, Node::Space(_) | Node::Par(_)) => {
                    return Err(Error::new(
                        "a `\\multicolumn` fills a whole cell",
                        node.span(),
                    ));
                }
                _ => {}
            }
        }
        if !cells.is_empty() || multi.is_some() || !blank(&nodes[from..]) {
            let cell = self.cell(&nodes[from..], separator, multi.take())?;
            cells.push(cell);
            check_row(&cells, spec.columns.len())?;
            rows.push(Row::Cells(cells));
        }
        if !rows.iter().any(|r| matches!(r, Row::Cells(_))) {
            return Err(Error::new("this table has no rows", e.span.clone()));
        }
        Ok(Table {
            spec,
            rows,
            span: e.span.clone(),
        })
    }

    // the cell made of `nodes`, or of the `\multicolumn` in their place;
    // `at` is where an empty cell sits in the source
    fn cell(
        &mut self,
        nodes: &[Node<'_>],
        at: usize,
        multi: Option<&Command<'_>>,
    ) -> Result<Cell, Error> {
        let Some(c) = multi else {
            let span = match (nodes.first(), nodes.last()) {
                (Some(first), Some(last)) => first.span().start..last.span().end,
                _ => at..at,
            };
            return Ok(Cell {
                inlines: self.inlines(nodes, Style::default())?,
                columns: 1,
                spec: None,
                span,
            });
        };
        let count = required(c, 0);
        let columns = count.raw().trim().parse::<usize>().ok().filter(|&n| n > 0);
        let Some(columns) = columns else {
            return Err(Error::new(
                "`\\multicolumn` takes the number of columns first",
                count.span(),
            ));
        };
        let spec_arg = required(c, 1);
        let spec = spec(spec_arg.raw(), &spec_arg.span())?;
        if spec.columns.len() != 1 {
            return Err(Error::new(
                "a `\\multicolumn` takes a spec of one column",
                spec_arg.span(),
            ));
        }
        let Some(Arg::Nodes(content, _)) = &c.args[2] else {
            unreachable!("multicolumn takes text")
        };
        Ok(Cell {
            inlines: self.inlines(content, Style::default())?,
            columns,
            spec: Some(spec),
            span: c.span.clone(),
        })
    }

    fn inlines(&mut self, nodes: &[Node<'_>], style: Style) -> Result<Vec<Inline>, Error> {
        let mut inlines = Vec::new();
        self.run(nodes, style, &mut inlines)?;
        Ok(trim(inlines))
    }

    /// Read `nodes` as inlines. A `\color` among them sets the colour of
    /// the nodes after it, as it does to the rest of its group in LaTeX.
    fn run(
        &mut self,
        nodes: &[Node<'_>],
        mut style: Style,
        out: &mut Vec<Inline>,
    ) -> Result<(), Error> {
        for node in nodes {
            match node {
                Node::Command(c) if c.name == "color" => {
                    style.colour = Some(self.colour(c.args[0].as_ref(), required(c, 1))?);
                }
                node => self.inline(node, style, out)?,
            }
        }
        Ok(())
    }

    fn inline(
        &mut self,
        node: &Node<'_>,
        style: Style,
        out: &mut Vec<Inline>,
    ) -> Result<(), Error> {
        match node {
            Node::Text(text, span) => push_text(out, &typography(text), style, span),
            Node::Space(_) => {
                if !matches!(
                    out.last(),
                    None | Some(Inline::Space | Inline::Tie | Inline::LineBreak)
                ) {
                    out.push(Inline::Space);
                }
            }
            Node::Tie(_) => {
                if matches!(out.last(), Some(Inline::Space)) {
                    out.pop();
                }
                out.push(Inline::Tie);
            }
            Node::Group(nodes, _) => self.run(nodes, style, out)?,
            Node::Math(m) if !m.display => {
                let formula = Formula {
                    source: m.formula.clone(),
                    start: m.formula_start,
                };
                out.push(Inline::Math(formula, style.colour));
            }
            Node::Command(c) => self.inline_command(c, style, out)?,
            Node::Constant(name, span) => out.push(self.constant(name, span, style)?),
            node => {
                return Err(Error::new(
                    "this does not belong inside a line of text",
                    node.span(),
                ));
            }
        }
        Ok(())
    }

    fn inline_command(
        &mut self,
        c: &Command<'_>,
        style: Style,
        out: &mut Vec<Inline>,
    ) -> Result<(), Error> {
        let styled = match c.name {
            "emph" => Some(Style {
                italic: !style.italic,
                ..style
            }),
            "textit" => Some(Style {
                italic: true,
                ..style
            }),
            "textbf" => Some(Style {
                bold: true,
                ..style
            }),
            "texttt" => Some(Style {
                mono: true,
                ..style
            }),
            "textrm" => Some(Style {
                mono: false,
                ..style
            }),
            _ => None,
        };
        if let Some(styled) = styled {
            let Some(Arg::Nodes(nodes, _)) = &c.args[0] else {
                unreachable!("style commands take text")
            };
            return self.run(nodes, styled, out);
        }
        let text = match c.name {
            "textcolor" => {
                let colour = Some(self.colour(c.args[0].as_ref(), required(c, 1))?);
                let Some(Arg::Nodes(nodes, _)) = &c.args[2] else {
                    unreachable!("textcolor takes text")
                };
                return self.run(nodes, Style { colour, ..style }, out);
            }
            "color" => {
                return Err(Error::new(
                    "falx reads `\\color` only inside a group, as in `{\\color{red} text}`",
                    c.span.clone(),
                ));
            }
            "definecolor" => {
                self.define_colour(c)?;
                return Ok(());
            }
            "%" | "&" | "#" | "_" | "$" | "{" | "}" => c.name,
            "ldots" | "dots" => "…",
            "textbackslash" => "\\",
            "textasciitilde" => "~",
            "textasciicircum" => "^",
            "textless" => "<",
            "textgreater" => ">",
            "textbar" => "|",
            "LaTeX" => "LaTeX",
            "TeX" => "TeX",
            "today" => {
                push_words(out, &self.today, style, &c.span);
                return Ok(());
            }
            "url" => {
                push_text(
                    out,
                    required(c, 0).raw(),
                    Style {
                        mono: true,
                        ..style
                    },
                    &c.span,
                );
                return Ok(());
            }
            " " => {
                out.push(Inline::Space);
                return Ok(());
            }
            "," | "quad" | "qquad" => {
                let ems = match c.name {
                    // \thinspace is a sixth of an em
                    "," => 1.0 / 6.0,
                    "quad" => 1.0,
                    _ => 2.0,
                };
                out.push(Inline::Kern(ems));
                return Ok(());
            }
            "hspace" => {
                out.push(match space_between(c)? {
                    Some(Spacing::Em(ems)) => Inline::Kern(ems),
                    Some(Spacing::Width(width)) => Inline::Skip(width),
                    _ => unreachable!("hspace is a length"),
                });
                return Ok(());
            }
            "\\" => {
                out.push(Inline::LineBreak);
                return Ok(());
            }
            "label" => {
                self.add_label(required(c, 0).raw());
                return Ok(());
            }
            "cite" | "citep" | "citet" => {
                out.push(Inline::Cite(self.citation(c, style)?));
                return Ok(());
            }
            "ensuremath" => {
                let arg = required(c, 0);
                let formula = Formula {
                    source: arg.raw().to_string(),
                    start: arg.span().start + 1,
                };
                out.push(Inline::Math(formula, style.colour));
                return Ok(());
            }
            "ref" | "eqref" => {
                out.push(Inline::Ref(Reference {
                    key: required(c, 0).raw().to_string(),
                    paren: c.name == "eqref",
                    style,
                    span: c.span.clone(),
                    number: String::new(),
                }));
                return Ok(());
            }
            name => {
                return Err(Error::new(
                    format!("`\\{name}` does not belong inside a line of text"),
                    c.span.clone(),
                ));
            }
        };
        push_text(out, text, style, &c.span);
        Ok(())
    }

    /// The use of the constant `name` at `span`, its value read as text
    /// in `style`.
    fn constant(&mut self, name: &str, span: &Span, style: Style) -> Result<Inline, Error> {
        let i = self
            .constants
            .iter()
            .position(|c| c.name == name)
            .expect("the parser reads a use only of a constant it has read");
        let Constant { value, start, .. } = self.constants[i].clone();
        let mut inlines = Vec::new();
        let read = lang::parse_value(&value, &self.constants[..i])
            .and_then(|nodes| self.run(&nodes, style, &mut inlines))
            .and_then(|()| self.check_formulas(&inlines, &self.constants[..i]));
        read.map_err(|e| e.in_value(start, span))?;
        let mut inlines = trim(inlines);
        at_use(&mut inlines, span);
        Ok(Inline::Constant {
            name: name.to_string(),
            style,
            inlines,
            span: span.clone(),
        })
    }

    /// Check the formulas a constant's value sets in text, which layout
    /// would find only at the use.
    fn check_formulas(&self, inlines: &[Inline], constants: &[Constant]) -> Result<(), Error> {
        for inline in inlines {
            if let Inline::Math(formula, _) = inline {
                math::check(&formula.source, constants)
                    .map_err(|e| formula_error(e, formula.start, constants))?;
            }
        }
        Ok(())
    }

    fn citation(&self, c: &Command<'_>, style: Style) -> Result<Citation, Error> {
        let kind = match c.name {
            "cite" | "citep" => CiteKind::Paren,
            _ => CiteKind::Text,
        };
        let keys: Vec<String> = required(c, 2)
            .raw()
            .split(',')
            .map(|key| key.trim().to_string())
            .collect();
        if keys.iter().any(String::is_empty) {
            return Err(Error::new(
                "a citation names a key between commas",
                c.span.clone(),
            ));
        }
        // one note goes after the numbers, two go before and after
        let (before, after) = match (&c.args[0], &c.args[1]) {
            (Some(note), None) => (None, Some(note)),
            (before, after) => (before.as_ref(), after.as_ref()),
        };
        let note = |arg: Option<&Arg<'_>>| -> Result<Option<String>, Error> {
            let Some(arg) = arg else { return Ok(None) };
            let text = arg.raw();
            if text.contains(['\\', '{', '}', '$', '&', '#', '^', '_', '%']) {
                return Err(Error::new("a citation note is plain text", arg.span()));
            }
            if let Some((i, c)) = text.char_indices().find(|&(_, c)| !lang::sets_in_text(c)) {
                return Err(lang::untypeable(c, arg.span().start + 1 + i));
            }
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_string()))
        };
        let (before, after) = (note(before)?, note(after)?);
        Ok(Citation {
            keys,
            kind,
            before,
            after,
            style,
            span: c.span.clone(),
            text: String::new(),
            authors: Vec::new(),
        })
    }

    /// Give each numbered block the keys that name it and each
    /// reference its number.
    fn resolve(&mut self, blocks: &mut [Block]) -> Result<(), Error> {
        for block in blocks {
            match block {
                Block::Title {
                    title,
                    authors,
                    date,
                } => {
                    self.resolve_inlines(title)?;
                    for author in authors {
                        self.resolve_inlines(author)?;
                    }
                    self.resolve_inlines(date)?;
                }
                Block::Heading {
                    number,
                    title,
                    labels,
                    ..
                } => {
                    self.take_keys(Kind::Section, number.as_deref(), labels);
                    self.resolve_inlines(title)?;
                }
                Block::Paragraph { inlines, .. } => self.resolve_inlines(inlines)?,
                Block::Equation { number, labels, .. } => {
                    self.take_keys(Kind::Equation, number.as_deref(), labels);
                }
                Block::Align { rows, .. } => {
                    for row in rows {
                        self.take_keys(Kind::Equation, row.number.as_deref(), &mut row.labels);
                    }
                }
                Block::Figure {
                    number,
                    rows,
                    caption,
                    labels,
                    ..
                } => {
                    self.take_keys(Kind::Figure, Some(number), labels);
                    for panel in rows.iter_mut().flatten() {
                        if let PanelKind::Subfigure(letter) = panel.kind {
                            let own = format!("{number}{letter}");
                            self.take_keys(Kind::Figure, Some(&own), &mut panel.labels);
                        }
                        self.resolve(&mut panel.content)?;
                        if let Some(caption) = &mut panel.caption {
                            self.resolve_inlines(caption)?;
                        }
                    }
                    if let Some(caption) = caption {
                        self.resolve_inlines(caption)?;
                    }
                }
                Block::Table {
                    number,
                    table,
                    caption,
                    labels,
                    ..
                } => {
                    self.take_keys(Kind::Table, Some(number), labels);
                    if let Some(caption) = caption {
                        self.resolve_inlines(caption)?;
                    }
                    self.resolve_table(table)?;
                }
                Block::Tabular(table) => self.resolve_table(table)?,
                Block::Image(_) => {}
                Block::Bibliography { style, .. } => {
                    if let Some(named) = self.bib_style {
                        *style = named;
                    }
                }
                Block::Abstract(blocks) | Block::Quote(blocks) | Block::Center(blocks) => {
                    self.resolve(blocks)?;
                }
                Block::List { items, .. } => {
                    for item in items {
                        if let Some(label) = &mut item.label {
                            self.resolve_inlines(label)?;
                        }
                        self.resolve(&mut item.blocks)?;
                    }
                }
                Block::SwitchColumns { preface, .. } => self.resolve(preface)?,
                Block::Multicols {
                    preface, blocks, ..
                } => {
                    self.resolve(preface)?;
                    self.resolve(blocks)?;
                }
                Block::NewPage | Block::ClearPage => {}
            }
        }
        Ok(())
    }

    fn take_keys(&mut self, kind: Kind, number: Option<&str>, labels: &mut Vec<String>) {
        if let Some(number) = number
            && let Some(keys) = self.keys.remove(&(kind, number.to_string()))
        {
            *labels = keys;
        }
    }

    fn resolve_table(&self, table: &mut Table) -> Result<(), Error> {
        for row in &mut table.rows {
            if let Row::Cells(cells) = row {
                for cell in cells {
                    self.resolve_inlines(&mut cell.inlines)?;
                }
            }
        }
        Ok(())
    }

    fn resolve_inlines(&self, inlines: &mut [Inline]) -> Result<(), Error> {
        for inline in inlines {
            if let Inline::Constant { inlines, .. } = inline {
                self.resolve_inlines(inlines)?;
                continue;
            }
            let Inline::Ref(r) = inline else {
                continue;
            };
            let Some(number) = self.numbers.get(&r.key) else {
                return Err(Error::new(
                    format!("no `\\label{{{}}}` matches this", r.key),
                    r.span.clone(),
                ));
            };
            r.number = number.clone();
        }
        Ok(())
    }
}

/// Check a `\DeclareUnicodeCharacter`, which falx reads only in the
/// form the LaTeX writer writes for a Greek letter.
fn declared_character(c: &Command<'_>) -> Result<(), Error> {
    let (code, meaning) = (required(c, 0), required(c, 1));
    let hex = code.raw();
    let upper_hex = hex.len() == 4 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'));
    let letter = u32::from_str_radix(hex, 16)
        .ok()
        .and_then(char::from_u32)
        .filter(|_| upper_hex);
    let (Some(letter), Some(command)) = (letter, letter.and_then(math::upgreek)) else {
        return Err(Error::new(
            "falx reads `\\DeclareUnicodeCharacter` only for a Greek letter, \
             as in `\\DeclareUnicodeCharacter{03B1}{\\ensuremath{\\upalpha}}`",
            code.span(),
        ));
    };
    if meaning.raw() != format!("\\ensuremath{{\\{command}}}") {
        return Err(Error::new(
            format!("falx declares `{letter}` only as `\\ensuremath{{\\{command}}}`"),
            meaning.span(),
        ));
    }
    Ok(())
}

fn required<'n, 'a>(c: &'n Command<'a>, index: usize) -> &'n Arg<'a> {
    c.args[index]
        .as_ref()
        .expect("the parser reads every required argument")
}

fn blank(nodes: &[Node<'_>]) -> bool {
    nodes
        .iter()
        .all(|n| matches!(n, Node::Space(_) | Node::Par(_)))
}

fn is_rule(name: &str) -> bool {
    matches!(
        name,
        "hline" | "toprule" | "midrule" | "bottomrule" | "cmidrule"
    )
}

fn check_row(cells: &[Cell], columns: usize) -> Result<(), Error> {
    let mut used = 0;
    for cell in cells {
        used += cell.columns;
        if used > columns {
            return Err(Error::new(
                format!("this row has more cells than the table's {columns} columns"),
                cell.span.clone(),
            ));
        }
    }
    Ok(())
}

fn rule(c: &Command<'_>, columns: usize) -> Result<Rule, Error> {
    Ok(match c.name {
        "hline" => Rule::Hline,
        "toprule" => Rule::Top,
        "midrule" => Rule::Mid,
        "bottomrule" => Rule::Bottom,
        _ => {
            let range = required(c, 1);
            let bad = || {
                Error::new(
                    "`\\cmidrule` takes a column range such as `{2-3}`",
                    range.span(),
                )
            };
            let (first, last) = range.raw().split_once('-').ok_or_else(bad)?;
            let first: usize = first.trim().parse().map_err(|_| bad())?;
            let last: usize = last.trim().parse().map_err(|_| bad())?;
            if first == 0 || last < first || last > columns {
                return Err(bad());
            }
            let trim = match &c.args[0] {
                None => Trim::default(),
                Some(option) => match option.raw().trim() {
                    "l" => Trim {
                        left: true,
                        right: false,
                    },
                    "r" => Trim {
                        left: false,
                        right: true,
                    },
                    "lr" | "rl" => Trim {
                        left: true,
                        right: true,
                    },
                    _ => {
                        return Err(Error::new(
                            "falx reads `(l)`, `(r)` and `(lr)` as a `\\cmidrule` trim",
                            option.span(),
                        ));
                    }
                },
            };
            Rule::Cmid {
                columns: first - 1..last,
                trim,
            }
        }
    })
}

/// Read a column specification: `l`, `c`, `r`, `p{width}`, `|` and `@{}`.
fn spec(raw: &str, span: &Span) -> Result<Spec, Error> {
    let fail = |message: String| Err(Error::new(message, span.clone()));
    let open = Gap {
        rules: 0,
        padded: true,
    };
    let mut columns = Vec::new();
    let mut gaps = Vec::new();
    let mut gap = open;
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let column = match c {
            c if c.is_whitespace() => continue,
            '|' => {
                gap.rules += 1;
                continue;
            }
            '@' => {
                let Some(after) = rest.strip_prefix("{}") else {
                    return fail("falx reads only `@{}` here, with nothing in the braces".into());
                };
                rest = after;
                gap.padded = false;
                continue;
            }
            'l' | 'c' | 'r' => Column {
                align: match c {
                    'l' => CellAlign::Left,
                    'c' => CellAlign::Center,
                    _ => CellAlign::Right,
                },
                width: None,
            },
            'p' => {
                let Some(body) = rest.strip_prefix('{') else {
                    return fail("`p` takes a width in `{...}`".into());
                };
                let Some(end) = body.find('}') else {
                    return fail("this `p{` is never closed".into());
                };
                let Some(width) = parse_width(body[..end].trim()) else {
                    return fail(format!("falx cannot read the width `{}`", &body[..end]));
                };
                rest = &body[end + 1..];
                Column {
                    align: CellAlign::Left,
                    width: Some(width),
                }
            }
            other => {
                return fail(format!(
                    "falx reads the column types `l`, `c`, `r`, `p{{...}}`, `|` and `@{{}}`, not `{other}`"
                ));
            }
        };
        columns.push(column);
        gaps.push(std::mem::replace(&mut gap, open));
    }
    gaps.push(gap);
    if columns.is_empty() {
        return fail("a table needs at least one column".into());
    }
    Ok(Spec { columns, gaps })
}

fn image(c: &Command<'_>) -> Result<Image, Error> {
    let mut width = None;
    if let Some(options) = &c.args[0] {
        for option in options
            .raw()
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
        {
            let Some(value) = option.strip_prefix("width=") else {
                return Err(Error::new(
                    format!("falx reads only `width=` here, not `{option}`"),
                    options.span(),
                ));
            };
            width = Some(parse_width(value.trim()).ok_or_else(|| {
                Error::new(
                    format!("falx cannot read the width `{value}`"),
                    options.span(),
                )
            })?);
        }
    }
    Ok(Image {
        path: required(c, 1).raw().trim().to_string(),
        width,
        span: c.span.clone(),
    })
}

/// The space a `\hfill`, `\hspace` or `\quad` leaves.
fn space_between(c: &Command<'_>) -> Result<Option<Spacing>, Error> {
    let gap = match c.name {
        "hfill" => Spacing::Fill,
        "quad" => Spacing::Em(1.0),
        "qquad" => Spacing::Em(2.0),
        "hspace" => {
            let length = required(c, 0);
            let value = length.raw().trim();
            let unreadable = || {
                Error::new(
                    format!("falx cannot read the length `{value}`"),
                    length.span(),
                )
            };
            match value.strip_suffix("em") {
                Some(ems) => Spacing::Em(ems.trim().parse().map_err(|_| unreadable())?),
                None => Spacing::Width(parse_width(value).ok_or_else(unreadable)?),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(gap))
}

fn parse_width(value: &str) -> Option<Width> {
    let factor = |factor: &str| {
        let factor = factor.trim();
        if factor.is_empty() {
            Some(1.0)
        } else {
            factor.parse().ok()
        }
    };
    if let Some(f) = value.strip_suffix("\\linewidth") {
        return Some(Width::Line(factor(f)?));
    }
    if let Some(f) = value.strip_suffix("\\columnwidth") {
        return Some(Width::Column(factor(f)?));
    }
    if let Some(f) = value.strip_suffix("\\textwidth") {
        return Some(Width::Text(factor(f)?));
    }
    // the PDF points in each unit: a TeX point is 1/72.27
    // inch and a PDF point, `bp`, is 1/72, so a width the
    // writer writes in `bp` reads back unchanged
    let units = [
        ("pt", 72.0 / 72.27),
        ("in", 72.0),
        ("cm", 72.0 / 2.54),
        ("mm", 72.0 / 25.4),
        ("bp", 1.0),
    ];
    for (unit, points) in units {
        if let Some(number) = value.strip_suffix(unit) {
            let number: f32 = number.trim().parse().ok()?;
            return Some(Width::Points(number * points));
        }
    }
    None
}

// a paragraph break; LaTeX keeps the first paragraph after a heading
// unindented however many blank lines come between them
fn par(open: &mut Open, blocks: &mut Vec<Block>) {
    close(open, blocks);
    if !matches!(
        blocks.last(),
        Some(Block::Heading { .. } | Block::Title { .. })
    ) {
        open.indent = true;
    }
}

fn close(open: &mut Open, blocks: &mut Vec<Block>) {
    let inlines = trim(std::mem::take(&mut open.inlines));
    if !inlines.is_empty() {
        blocks.push(Block::Paragraph {
            indent: open.indent,
            inlines,
        });
    }
}

/// Replace each of `commands` in `source` with spaces, so that every other
/// byte stays where it was. A command that a letter follows is another
/// command. Returns whether any was found.
fn blank_commands(source: &mut String, commands: &[&str]) -> bool {
    let mut found = false;
    for command in commands {
        let mut from = 0;
        while let Some(i) = source[from..].find(command) {
            let at = from + i;
            let end = at + command.len();
            from = end;
            if source[end..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            source.replace_range(at..end, &" ".repeat(command.len()));
            found = true;
        }
    }
    found
}

/// Give every span in `inlines` the span of the use that set them.
fn at_use(inlines: &mut [Inline], used: &Span) {
    for inline in inlines {
        match inline {
            Inline::Text(_, _, span) | Inline::Constant { span, .. } => *span = used.clone(),
            Inline::Math(formula, _) => formula.start = used.start,
            Inline::Ref(r) => r.span = used.clone(),
            Inline::Cite(c) => c.span = used.clone(),
            Inline::Space | Inline::Tie | Inline::LineBreak => {}
            Inline::Kern(_) | Inline::Skip(_) => {}
        }
    }
}

fn trim(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while matches!(inlines.last(), Some(Inline::Space)) {
        inlines.pop();
    }
    let lead = inlines
        .iter()
        .take_while(|i| matches!(i, Inline::Space))
        .count();
    inlines.drain(..lead);
    inlines
}

// text joins the text before it when the styles match, and the span
// grows to cover both
fn push_text(out: &mut Vec<Inline>, text: &str, style: Style, span: &Span) {
    if let Some(Inline::Text(last, last_style, last_span)) = out.last_mut()
        && *last_style == style
    {
        last.push_str(text);
        last_span.end = span.end;
        return;
    }
    out.push(Inline::Text(text.to_string(), style, span.clone()));
}

/// Push `text` as its words with a space between each, as the reader
/// builds typed text.
fn push_words(out: &mut Vec<Inline>, text: &str, style: Style, span: &Span) {
    for (i, word) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        push_text(out, word, style, span);
    }
}

// the TeX ligatures the fonts leave to the input: dashes and quotes.
// a typed `"` stays straight
fn typography(text: &str) -> String {
    text.replace("---", "\u{2014}")
        .replace("--", "\u{2013}")
        .replace("``", "\u{201c}")
        .replace("''", "\u{201d}")
        .replace('`', "\u{2018}")
        .replace('\'', "\u{2019}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> Document {
        let source = format!(
            "\\documentclass{{article}}\n\\usepackage{{amsmath,graphicx}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
        );
        build(&source, "1 January 2026").unwrap_or_else(|e| panic!("{}", e.display(&source)))
    }

    fn error(source: &str) -> String {
        build(source, "today")
            .expect_err("an error")
            .display(source)
    }

    fn text(inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|i| match i {
                Inline::Text(t, ..) => t.clone(),
                Inline::Space => " ".into(),
                Inline::Tie => "~".into(),
                Inline::LineBreak => "\n".into(),
                Inline::Kern(_) | Inline::Skip(_) => "_".into(),
                Inline::Ref(r) if r.paren => format!("({})", r.number),
                Inline::Ref(r) => r.number.clone(),
                Inline::Cite(c) => format!("<{}>", c.keys.join(",")),
                Inline::Math(f, _) => format!("${}$", f.source),
                Inline::Constant { inlines, .. } => format!("[{}]", text(inlines)),
            })
            .collect()
    }

    #[test]
    fn a_typed_character_in_math_is_the_same_as_its_command() {
        assert!(doc("$α + β$").same_as(&doc("$\\alpha + \\beta$")));
        assert!(doc("$\\text{α} α$").same_as(&doc("$\\text{α} \\alpha$")));
    }

    #[test]
    fn a_typed_character_in_math_text_is_not_its_command() {
        assert!(!doc("$\\text{α}$").same_as(&doc("$\\alpha$")));
    }

    #[test]
    fn spaces_around_a_formula_are_the_same_document() {
        assert!(doc("$x$").same_as(&doc("$ x $")));
    }

    #[test]
    fn a_paragraph_at_another_offset_is_the_same_document() {
        let here = doc("A $x$ and a \\ref{x}.\n\n\\section{S}\\label{x}");
        let later = doc("\n\n\n\nA $x$ and a \\ref{x}.\n\n\\section{S}\\label{x}");
        assert!(here.same_as(&later));
    }

    #[test]
    fn different_text_or_math_is_another_document() {
        assert!(!doc("A $x$.").same_as(&doc("B $x$.")));
        assert!(!doc("A $x$.").same_as(&doc("A $y$.")));
    }

    #[test]
    fn paragraphs_and_indent() {
        let d = doc("\\section{Intro}\nFirst para.\n\nSecond  para.\n\n\\noindent Third.");
        let paragraphs: Vec<_> = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph { indent, inlines } => Some((*indent, text(inlines))),
                _ => None,
            })
            .collect();
        assert_eq!(
            paragraphs,
            [
                (false, "First para.".to_string()),
                (true, "Second para.".to_string()),
                (false, "Third.".to_string())
            ]
        );
    }

    #[test]
    fn a_blank_line_after_a_heading_keeps_the_paragraph_unindented() {
        let d = doc("\\section{A}\n\nFirst.\n\nSecond.");
        let indents: Vec<bool> = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph { indent, .. } => Some(*indent),
                _ => None,
            })
            .collect();
        assert_eq!(indents, [false, true]);
    }

    #[test]
    fn section_numbers() {
        let d = doc(
            "\\section{A}\\subsection{B}\\subsection{C}\\section*{D}\\section{E}\\subsection{F}",
        );
        let numbers: Vec<_> = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading { number, .. } => Some(number.clone().unwrap_or_default()),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, ["1", "1.1", "1.2", "", "2", "2.1"]);
    }

    #[test]
    fn references_resolve_forward_and_back() {
        let d = doc(
            "See \\ref{sec:b} and \\eqref{eq:e}.\n\\section{A}\\section{B}\\label{sec:b}\n\\begin{equation}x=1\\label{eq:e}\\end{equation}",
        );
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(text(inlines), "See 2 and (1).");
    }

    #[test]
    fn a_typed_double_quote_stays_straight() {
        let d = doc("\"a\" b\"'' \\texttt{\"d\"}");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(text(inlines), "\"a\" b\"\u{201d} \"d\"");
    }

    #[test]
    fn styles_and_typography() {
        let d = doc("``A'' --- \\emph{b \\emph{c}} \\textbf{d}~e");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(text(inlines), "\u{201c}A\u{201d} \u{2014} b c d~e");
        let styled: Vec<_> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Text(t, s, _) => Some((t.as_str(), *s)),
                _ => None,
            })
            .collect();
        assert!(styled.contains(&("c", Style::default())));
        assert!(styled.contains(&(
            "d",
            Style {
                bold: true,
                ..Style::default()
            }
        )));
    }

    #[test]
    fn figures_and_lists() {
        let d = doc(
            "\\begin{figure}[t]\\centering\\includegraphics[width=0.5\\linewidth]{a.png}\\caption{A plot.}\\label{fig:a}\\end{figure}\n\\begin{itemize}\\item one\\item[x] two\\end{itemize}Figure~\\ref{fig:a}.",
        );
        let Block::Figure {
            number,
            placement,
            rows,
            caption,
            labels,
            ..
        } = &d.blocks[0]
        else {
            panic!()
        };
        assert_eq!(number, "1");
        let top = Placement {
            top: true,
            ..Placement::default()
        };
        assert_eq!(*placement, Some(top));
        assert_eq!(*labels, ["fig:a"]);
        let [Block::Image(image)] = &rows[0][0].content[..] else {
            panic!()
        };
        assert_eq!(image.path, "a.png");
        assert_eq!(image.width, Some(Width::Line(0.5)));
        assert_eq!(text(caption.as_ref().unwrap()), "A plot.");
        let Block::List { ordered, items } = &d.blocks[1] else {
            panic!()
        };
        assert!(!ordered);
        assert_eq!(items.len(), 2);
        assert!(items[1].label.is_some());
        let Block::Paragraph { inlines, .. } = &d.blocks[2] else {
            panic!()
        };
        assert_eq!(text(inlines), "Figure~1.");
    }

    fn with_subcaption(body: &str) -> Result<Document, Error> {
        let source = format!(
            "\\documentclass{{article}}\n\\usepackage{{graphicx,subcaption}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
        );
        build(&source, "1 January 2026")
    }

    #[test]
    fn subfigures_sit_in_rows_and_are_labelled_a_b() {
        let d = with_subcaption(
            "\\begin{figure}\\begin{subfigure}[t]{0.4\\linewidth}\\includegraphics[width=\\linewidth]{a.png}\\caption{A.}\\label{s:a}\\end{subfigure}\n\
             \\hfill\\begin{subfigure}{3cm}\\centering\\includegraphics{b.png}\\caption{B.}\\label{s:b}\\end{subfigure}\n\n\
             \\begin{minipage}[b]{5cm}Some \\emph{text}.\\end{minipage}\\quad\\includegraphics{c.png}\n\
             \\caption{Both.}\\label{f:all}\\end{figure}\n\
             \\ref{s:a} \\ref{s:b} \\ref{f:all}",
        )
        .unwrap();
        let Block::Figure { rows, labels, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(*labels, ["f:all"]);
        assert_eq!(rows.len(), 2);
        let [a, b] = &rows[0][..] else { panic!() };
        assert_eq!(a.kind, PanelKind::Subfigure('a'));
        assert_eq!(a.align, VAlign::Top);
        assert_eq!(a.width, Some(Width::Line(0.4)));
        assert_eq!(a.labels, ["s:a"]);
        assert_eq!(a.gap, Spacing::Space);
        assert_eq!(b.kind, PanelKind::Subfigure('b'));
        assert_eq!(b.gap, Spacing::Fill);
        assert!(b.centered);
        assert_eq!(b.align, VAlign::Center);
        assert_eq!(b.labels, ["s:b"]);
        let [m, i] = &rows[1][..] else { panic!() };
        assert_eq!(m.kind, PanelKind::Minipage);
        assert_eq!(m.align, VAlign::Bottom);
        assert_eq!(i.kind, PanelKind::Loose);
        assert_eq!(i.gap, Spacing::Em(1.0));
        let Block::Paragraph { inlines, .. } = &d.blocks[1] else {
            panic!()
        };
        assert_eq!(text(inlines), "1a 1b 1");
    }

    #[test]
    fn a_new_figure_restarts_the_subfigure_letters() {
        let d = with_subcaption(
            "\\begin{figure}\\begin{subfigure}{1cm}\\label{x}\\end{subfigure}\\end{figure}\n\
             \\begin{figure}\\begin{subfigure}{1cm}\\label{y}\\end{subfigure}\\end{figure}\n\\ref{x} \\ref{y}",
        )
        .unwrap();
        let Block::Paragraph { inlines, .. } = &d.blocks[2] else {
            panic!()
        };
        assert_eq!(text(inlines), "1a 2a");
    }

    #[test]
    fn panel_environments_are_checked() {
        let error = |body: &str| with_subcaption(body).expect_err("an error").message;
        assert!(error("\\begin{minipage}{1cm}x\\end{minipage}").contains("inside a `figure`"));
        assert!(
            error("\\begin{figure}\\begin{minipage}{1cm}\\caption{c}\\end{minipage}\\end{figure}")
                .contains("subfigure")
        );
        assert!(
            error("\\begin{figure}\\begin{minipage}[x]{1cm}a\\end{minipage}\\end{figure}")
                .contains("`b`, `t` or `c`")
        );
        assert!(
            error("\\begin{figure}\\hfill\\hfill\\includegraphics{a.png}\\end{figure}")
                .contains("one space command")
        );
    }

    #[test]
    fn a_command_falx_knows_needs_no_usepackage() {
        let source = "\\documentclass{article}\n\\definecolor{c}{HTML}{000000}\n\\begin{document}\n\
                      \\begin{align}a\\label{e}\\end{align}\n\\eqref{e} \\citep{a} \\cite[see][p]{a}\n\
                      \\textcolor{red}{a} $\\upalpha \\mathbb{R} \\text{b}$ \\url{https://example.org}\n\
                      \\[\\begin{cases}a\\end{cases}\\]\n\
                      \\begin{tabular}{l}\\toprule a\\end{tabular}\n\
                      \\begin{figure}\\begin{subfigure}{1cm}\\includegraphics{a.png}\\end{subfigure}\\end{figure}\n\
                      \\bibliographystyle{plainnat}\n\\end{document}";
        build(source, "today").unwrap_or_else(|e| panic!("{}", e.display(source)));
    }

    #[test]
    fn hspace_in_text_is_a_kern_or_a_skip() {
        let d = doc("a\\hspace{2em}b\\hspace{3mm}c\\hspace{0.5\\linewidth}d");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let skips: Vec<&Inline> = inlines
            .iter()
            .filter(|i| matches!(i, Inline::Kern(_) | Inline::Skip(_)))
            .collect();
        assert!(matches!(skips[0], Inline::Kern(e) if *e == 2.0));
        assert!(matches!(skips[1], Inline::Skip(Width::Points(p)) if (*p - 8.51).abs() < 0.01));
        assert!(matches!(skips[2], Inline::Skip(Width::Line(f)) if *f == 0.5));
    }

    #[test]
    fn thin_space_and_quad_are_kerns() {
        let d = doc("5\\,km\\quad x");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let kerns: Vec<f32> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Kern(ems) => Some(*ems),
                _ => None,
            })
            .collect();
        assert_eq!(kerns, [1.0 / 6.0, 1.0]);
    }

    #[test]
    fn labels_belong_to_the_block_they_name() {
        let d = doc(
            "\\section{A}\\label{s}\\label{t}\n\\begin{equation}x\\label{e}\\end{equation}\n\\ref{s} \\eqref{e}",
        );
        let Block::Heading { labels, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(*labels, ["s", "t"]);
        let Block::Equation { labels, .. } = &d.blocks[1] else {
            panic!()
        };
        assert_eq!(*labels, ["e"]);
        let Some(Block::Paragraph { inlines, .. }) = d.blocks.last() else {
            panic!("a paragraph ends the document")
        };
        let refs: Vec<_> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Ref(r) => Some((&*r.key, r.paren, &*r.number)),
                _ => None,
            })
            .collect();
        assert_eq!(refs, [("s", false, "1"), ("e", true, "1")]);
    }

    fn align_rows(d: &Document, at: usize) -> Vec<(String, Option<String>, Vec<String>)> {
        let Block::Align { rows, .. } = &d.blocks[at] else {
            panic!("expected an align, got {:?}", d.blocks[at]);
        };
        rows.iter()
            .map(|r| {
                (
                    r.formula.source.trim().to_string(),
                    r.number.clone(),
                    r.labels.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn each_row_of_an_align_is_numbered_unless_it_says_not() {
        let d = doc("\\begin{equation}a\\end{equation}\n\
             \\begin{align}\n  x &= 1 \\label{one} \\\\\n  y &= 2 \\nonumber \\\\\n  z &= 3 \\notag \\\\\n  w &= 4 \\label{four} \\label{also}\n\\end{align}\n\
             \\begin{equation}b\\end{equation}See \\eqref{four} and \\eqref{one}.");
        let some = |n: &str| Some(n.to_string());
        assert_eq!(
            align_rows(&d, 1),
            [
                ("x &= 1".into(), some("2"), vec!["one".into()]),
                ("y &= 2".into(), None, vec![]),
                ("z &= 3".into(), None, vec![]),
                (
                    "w &= 4".into(),
                    some("3"),
                    vec!["four".into(), "also".into()]
                ),
            ]
        );
        let Block::Equation { number, .. } = &d.blocks[2] else {
            panic!()
        };
        assert_eq!(number.as_deref(), Some("4"));
        let Block::Paragraph { inlines, .. } = &d.blocks[2 + 1] else {
            panic!("{:?}", d.blocks)
        };
        let numbers: Vec<_> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Ref(r) => Some(&*r.number),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, ["3", "2"]);
    }

    #[test]
    fn a_starred_align_and_gather_are_unnumbered_and_a_gather_row_may_be_numbered() {
        let d = doc(
            "\\begin{align*}a &= b \\\\ c &= d \\\\\\end{align*}\\begin{gather}e \\\\ f \\nonumber\\end{gather}",
        );
        assert_eq!(
            align_rows(&d, 0),
            [
                ("a &= b".into(), None, vec![]),
                ("c &= d".into(), None, vec![])
            ]
        );
        let Block::Align { kind, .. } = &d.blocks[1] else {
            panic!()
        };
        assert_eq!(*kind, AlignKind::Gather);
        let rows = align_rows(&d, 1);
        assert_eq!(rows[0].1.as_deref(), Some("1"));
        assert_eq!(rows[1].1, None);
    }

    #[test]
    fn a_row_starts_where_its_source_does() {
        let source = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\\begin{align}a \\\\ b\\end{align}\\end{document}\n";
        let d = build(source, "today").unwrap();
        let Block::Align { rows, .. } = &d.blocks[0] else {
            panic!()
        };
        let starts: Vec<&str> = rows.iter().map(|r| &source[r.formula.span()]).collect();
        assert_eq!(starts, ["a ", " b"]);
    }

    #[test]
    fn labels_of_alignments_are_checked() {
        let body = |env: &str, row: &str| {
            format!(
                "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\begin{{document}}\n\\begin{{{env}}}{row}\\end{{{env}}}\\end{{document}}"
            )
        };
        assert!(
            error(&body("align*", "a \\label{x}")).contains("a `\\label` needs a numbered row")
        );
        assert!(error(&body("align", "a \\nonumber \\label{x}")).contains("needs a numbered row"));
    }

    #[test]
    fn ensuremath_is_math_in_a_line_of_text() {
        let d = doc("a \\ensuremath{x^2} b");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let Some(Inline::Math(f, _)) = inlines.iter().find(|i| matches!(i, Inline::Math(..)))
        else {
            panic!("{inlines:?}")
        };
        assert_eq!(f.source, "x^2");
    }

    #[test]
    fn a_reference_takes_the_style_around_it() {
        let d = doc("\\textbf{see \\ref{s}}\\section{S}\\label{s}");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        assert!(
            matches!(inlines.last(), Some(Inline::Ref(r)) if r.number == "1" && r.style == bold)
        );
    }

    #[test]
    fn citations_keep_their_keys_notes_and_style() {
        let source = "\\documentclass{article}\n\\usepackage{natbib}\n\\bibliographystyle{plainnat}\n\
            \\begin{document}\n\\textbf{\\citep[see][p.~3]{a, b}} \\cite{c} \\citet[x]{d}\n\\end{document}\n";
        let d = build(source, "today").unwrap();
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let cites: Vec<&Citation> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Cite(c) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(cites[0].keys, ["a", "b"]);
        assert_eq!(cites[0].kind, CiteKind::Paren);
        assert_eq!(cites[0].before.as_deref(), Some("see"));
        assert_eq!(cites[0].after.as_deref(), Some("p.~3"));
        assert!(cites[0].style.bold);
        assert_eq!(&source[cites[0].span.clone()], "\\citep[see][p.~3]{a, b}");
        assert_eq!(cites[1].kind, CiteKind::Paren);
        assert_eq!(cites[2].kind, CiteKind::Text);
        assert_eq!(
            (cites[2].before.as_deref(), cites[2].after.as_deref()),
            (None, Some("x"))
        );
    }

    #[test]
    fn bibliography_commands() {
        let d = build(
            "\\documentclass{article}\n\\usepackage{natbib}\\bibliographystyle{unsrtnat}\n\\begin{document}\\bibliography{a, b/c}\\end{document}",
            "today",
        )
        .unwrap();
        let names: Vec<_> = d.bibliographies().iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "b/c"]);
        let Block::Bibliography { style, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(*style, BibStyle::UnsrtNat);
        let plain = build(
            "\\documentclass{article}\\begin{document}\\bibliography{a}\\end{document}",
            "today",
        )
        .unwrap();
        let Block::Bibliography { style, .. } = &plain.blocks[0] else {
            panic!()
        };
        assert_eq!(*style, BibStyle::Plain);
    }

    #[test]
    fn typed_greek_is_text_in_every_place_that_takes_text() {
        let d = doc(
            "\u{3b1}-helix \\cite[\u{3b2}]{a} $\\text{\u{3b3}} \u{3b4}$\n\n\
                     \\begin{figure}\\includegraphics{a.png}\\caption{\u{3a9}}\\end{figure}",
        );
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        assert!(text(inlines).starts_with("\u{3b1}-helix"));
        assert!(
            inlines
                .iter()
                .any(|i| matches!(i, Inline::Cite(c) if c.after.as_deref() == Some("\u{3b2}")))
        );
        assert!(
            inlines
                .iter()
                .any(|i| matches!(i, Inline::Math(f, _) if f.source == "\\text{\u{3b3}} \u{3b4}"))
        );
        let Block::Figure {
            caption: Some(caption),
            ..
        } = &d.blocks[1]
        else {
            panic!()
        };
        assert_eq!(text(caption), "\u{3a9}");
    }

    #[test]
    fn a_greek_letter_is_declared_in_the_one_form_the_writer_writes() {
        let source = "\\documentclass{article}\n\\usepackage{upgreek}\n\
                      \\DeclareUnicodeCharacter{03B1}{\\ensuremath{\\upalpha}}\n\
                      \\DeclareUnicodeCharacter{03A9}{\\ensuremath{\\Upomega}}\n\
                      \\begin{document}\n\u{3b1}\u{3a9}\n\\end{document}\n";
        build(source, "today").unwrap_or_else(|e| panic!("{}", e.display(source)));
        let declared = |line: &str| {
            error(&format!(
                "\\documentclass{{article}}\n{line}\n\\begin{{document}}\\end{{document}}"
            ))
        };
        let not_greek = "falx reads `\\DeclareUnicodeCharacter` only for a Greek letter, \
                         as in `\\DeclareUnicodeCharacter{03B1}{\\ensuremath{\\upalpha}}`";
        for code in ["03b1", "3B1", "003B1", "00E9", "0391", "x"] {
            assert_eq!(
                declared(&format!(
                    "\\DeclareUnicodeCharacter{{{code}}}{{\\ensuremath{{\\upalpha}}}}"
                )),
                format!("2:25: {not_greek}")
            );
        }
        for meaning in [
            "\\ensuremath{\\alpha}",
            "$\\upalpha$",
            "\\ensuremath{\\upalpha} ",
            "\\upalpha",
        ] {
            assert_eq!(
                declared(&format!("\\DeclareUnicodeCharacter{{03B1}}{{{meaning}}}")),
                "2:31: falx declares `\u{3b1}` only as `\\ensuremath{\\upalpha}`"
            );
        }
        assert_eq!(
            error(
                "\\documentclass{article}\\begin{document}\n\
                 \\DeclareUnicodeCharacter{03B1}{\\ensuremath{\\upalpha}}\\end{document}"
            ),
            "2:1: `\\DeclareUnicodeCharacter` belongs before the document's text"
        );
    }

    #[test]
    fn placement_errors() {
        let body = |body: &str| {
            format!("\\documentclass{{article}}\\begin{{document}}{body}\\end{{document}}")
        };
        assert!(error(&body("\\begin{figure}[H]\\end{figure}")).contains("the letters `h`"));
        assert!(error(&body("\\begin{table}[]\\end{table}")).contains("at least one"));
    }

    #[test]
    fn citation_errors() {
        let body = |body: &str| {
            format!("\\documentclass{{article}}\\begin{{document}}{body}\\end{{document}}")
        };
        assert_eq!(
            error(&body("\\citep[\u{2264}]{a}")),
            "1:47: falx does not accept a typed `\u{2264}` in text; write `$\\le$`"
        );
        assert_eq!(
            error(&body("\\citep[50%]{a}")),
            "1:46: a citation note is plain text"
        );
        assert_eq!(
            error(&body("\\cite{a,,b}")),
            "1:40: a citation names a key between commas"
        );
        assert_eq!(
            error(&body("\\bibliography{a}\\bibliography{b}")),
            "1:56: a document has one `\\bibliography`"
        );
        assert_eq!(
            error(&body("\\begin{center}\\bibliography{a}\\end{center}")),
            "1:54: `\\bibliography` goes at the top level of the document"
        );
        assert_eq!(
            error(&body("\\bibliographystyle{ieee}")),
            "1:58: falx knows the bibliography styles `plain`, `unsrt`, `plainnat` and `unsrtnat`, not `ieee`"
        );
    }

    #[test]
    fn twocolumn_and_onecolumn_switch_the_column_count() {
        let d = doc("\\twocolumn[\\section{A}\nIn the preface.]\nB\n\\onecolumn\nC");
        let Block::SwitchColumns { columns, preface } = &d.blocks[0] else {
            panic!("{:?}", d.blocks[0]);
        };
        assert_eq!(*columns, 2);
        assert!(matches!(preface[0], Block::Heading { .. }));
        assert!(matches!(preface[1], Block::Paragraph { .. }));
        assert!(matches!(d.blocks[1], Block::Paragraph { indent: true, .. }));
        let Block::SwitchColumns { columns, preface } = &d.blocks[2] else {
            panic!("{:?}", d.blocks[2]);
        };
        assert_eq!((*columns, preface.len()), (1, 0));
    }

    #[test]
    fn a_column_switch_holds_no_float_and_sits_at_the_top_level() {
        let source = |body: &str| {
            format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n")
        };
        assert_eq!(
            error(&source("\\twocolumn[\\begin{figure}\\end{figure}]")),
            "3:12: a `figure` cannot go in the preface of `\\twocolumn`"
        );
        assert_eq!(
            error(&source("\\begin{quote}\\onecolumn\\end{quote}")),
            "3:14: `\\onecolumn` goes at the top level of the document"
        );
    }

    #[test]
    fn multicols_holds_its_count_preface_and_blocks() {
        let d = doc("\\begin{multicols}{3}[\\section{A}]\nText.\\end{multicols}");
        let Block::Multicols {
            columns,
            preface,
            blocks,
        } = &d.blocks[0]
        else {
            panic!("{:?}", d.blocks[0]);
        };
        assert_eq!(*columns, 3);
        assert!(matches!(preface[..], [Block::Heading { .. }]));
        assert!(matches!(blocks[..], [Block::Paragraph { .. }]));
    }

    #[test]
    fn multicols_refuses_plain_floats_and_page_breaks() {
        let source = |body: &str| {
            format!(
                "\\documentclass{{article}}\n\\usepackage{{multicol}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
            )
        };
        let inside = |body: &str| {
            source(&format!(
                "\\begin{{multicols}}{{2}}{body}\\end{{multicols}}"
            ))
        };
        assert_eq!(
            error(&inside("\\begin{figure}\\end{figure}")),
            "4:21: a `figure` cannot go in `multicols`, and a `figure*` can"
        );
        assert_eq!(
            error(&inside(
                "\\begin{quote}\\begin{table}\\end{table}\\end{quote}"
            )),
            "4:34: a `table` cannot go in `multicols`, and a `table*` can"
        );
        assert_eq!(
            error(&inside("\\newpage")),
            "4:21: `\\newpage` cannot go in `multicols`"
        );
        assert_eq!(
            error(&source("\\begin{multicols}{1}x\\end{multicols}")),
            "4:18: `multicols` takes a number of columns from 2 to 10"
        );
        assert_eq!(
            error(&source(
                "\\begin{quote}\\begin{multicols}{2}x\\end{multicols}\\end{quote}"
            )),
            "4:14: `multicols` goes at the top level of the document"
        );
        assert!(build(&inside("\\begin{figure*}\\end{figure*}"), "today").is_ok());
    }

    #[test]
    fn title_block() {
        let source = "\\documentclass[11pt,a4paper]{article}\n\\title{T}\\author{A \\and B}\n\\begin{document}\\maketitle\\end{document}";
        let d = build(source, "today").unwrap();
        assert_eq!(d.size, 11.0);
        assert_eq!(d.paper, Paper::A4);
        let Block::Title { authors, date, .. } = &d.blocks[0] else {
            panic!()
        };
        assert_eq!(authors.len(), 2);
        assert_eq!(text(date), "today");
    }

    fn table_doc(body: &str) -> Document {
        let source = format!(
            "\\documentclass{{article}}\\usepackage{{booktabs}}\n\\begin{{document}}{body}\\end{{document}}"
        );
        build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)))
    }

    fn table_error(body: &str) -> String {
        let source = format!(
            "\\documentclass{{article}}\\usepackage{{booktabs}}\n\\begin{{document}}{body}\\end{{document}}"
        );
        error(&source)
    }

    fn cell_text(row: &Row) -> Vec<String> {
        let Row::Cells(cells) = row else { panic!() };
        cells.iter().map(|c| text(&c.inlines)).collect()
    }

    #[test]
    fn a_tabular_reads_columns_rows_and_rules() {
        let d = table_doc(
            "\\begin{tabular}{@{}l|cp{3cm}r@{}}\\toprule a & $x$ & \\textbf{b} & c \\\\ \\midrule d & e \\\\ \\bottomrule\\end{tabular}",
        );
        let Block::Tabular(table) = &d.blocks[0] else {
            panic!()
        };
        let aligns: Vec<_> = table.spec.columns.iter().map(|c| c.align).collect();
        assert_eq!(
            aligns,
            [
                CellAlign::Left,
                CellAlign::Center,
                CellAlign::Left,
                CellAlign::Right
            ]
        );
        assert!(table.spec.columns[2].width.is_some());
        let gaps: Vec<_> = table
            .spec
            .gaps
            .iter()
            .map(|g| (g.rules, g.padded))
            .collect();
        assert_eq!(
            gaps,
            [(0, false), (1, true), (0, true), (0, true), (0, false)]
        );
        assert_eq!(table.rows.len(), 5);
        assert!(matches!(table.rows[0], Row::Rule(Rule::Top, _)));
        assert_eq!(cell_text(&table.rows[1]), ["a", "$x$", "b", "c"]);
        assert!(matches!(table.rows[2], Row::Rule(Rule::Mid, _)));
        assert_eq!(cell_text(&table.rows[3]), ["d", "e"]);
        assert!(matches!(table.rows[4], Row::Rule(Rule::Bottom, _)));
    }

    #[test]
    fn cells_keep_their_source_spans() {
        let body = "\\begin{tabular}{ll}alpha & \\textbf{beta} \\\\ & x\\end{tabular}";
        let source =
            format!("\\documentclass{{article}}\\begin{{document}}{body}\\end{{document}}");
        let d = build(&source, "today").unwrap();
        let Block::Tabular(table) = &d.blocks[0] else {
            panic!()
        };
        let Row::Cells(first) = &table.rows[0] else {
            panic!()
        };
        assert_eq!(&source[first[0].span.clone()], "alpha ");
        assert_eq!(&source[first[1].span.clone()], " \\textbf{beta} ");
        let Row::Cells(second) = &table.rows[1] else {
            panic!()
        };
        assert!(second[0].inlines.is_empty());
        assert!(source[table.span.clone()].starts_with("\\begin{tabular}"));
    }

    #[test]
    fn multicolumn_and_cmidrule() {
        let d = table_doc(
            "\\begin{tabular}{lccc}& \\multicolumn{2}{|c|}{Group} & x \\\\ \\cmidrule(lr){2-3}\\cmidrule{4-4} a & b & c & d\\end{tabular}",
        );
        let Block::Tabular(table) = &d.blocks[0] else {
            panic!()
        };
        let Row::Cells(cells) = &table.rows[0] else {
            panic!()
        };
        assert_eq!(cells[1].columns, 2);
        assert_eq!(text(&cells[1].inlines), "Group");
        let own = cells[1].spec.as_ref().unwrap();
        assert_eq!(own.columns[0].align, CellAlign::Center);
        assert_eq!((own.gaps[0].rules, own.gaps[1].rules), (1, 1));
        let Row::Rule(first, span) = &table.rows[1] else {
            panic!()
        };
        let both = Trim {
            left: true,
            right: true,
        };
        assert_eq!(
            *first,
            Rule::Cmid {
                columns: 1..3,
                trim: both
            }
        );
        assert!(!span.is_empty());
        let Row::Rule(second, _) = &table.rows[2] else {
            panic!()
        };
        assert_eq!(
            *second,
            Rule::Cmid {
                columns: 3..4,
                trim: Trim::default()
            }
        );
    }

    #[test]
    fn tables_number_apart_from_figures_and_remember_the_caption_side() {
        let d = table_doc(
            "\\begin{figure}\\caption{F}\\end{figure}\n\\begin{table}[t]\\centering\\caption{First.}\\label{t:a}\\begin{tabular}{l}a\\end{tabular}\\end{table}\n\\begin{table}\\begin{tabular}{l}b\\end{tabular}\\caption{Second.}\\end{table}\nTable~\\ref{t:a}.",
        );
        let Block::Table {
            number,
            caption,
            caption_above,
            centered,
            ..
        } = &d.blocks[1]
        else {
            panic!()
        };
        assert_eq!(number, "1");
        assert_eq!(text(caption.as_ref().unwrap()), "First.");
        assert!(*caption_above && *centered);
        let Block::Table {
            number,
            caption_above,
            centered,
            ..
        } = &d.blocks[2]
        else {
            panic!()
        };
        assert_eq!(number, "2");
        assert!(!*caption_above && !*centered);
        let Block::Paragraph { inlines, .. } = &d.blocks[3] else {
            panic!()
        };
        assert_eq!(text(inlines), "Table~1.");
    }

    #[test]
    fn table_errors() {
        assert_eq!(
            table_error("\\begin{tabular}{ll}a & b & c\\end{tabular}"),
            "2:43: this row has more cells than the table's 2 columns"
        );
        assert_eq!(
            table_error("a & b"),
            "2:19: `&` is only for tables and alignments; write `\\&` for an ampersand"
        );
        assert_eq!(
            table_error("\\begin{tabular}{l}a \\hline\\end{tabular}"),
            "2:37: `\\hline` goes at the start of a row"
        );
        assert_eq!(
            table_error("\\begin{tabular}{l}a & b \\\\ \\hline\\end{tabular}"),
            "2:38: this row has more cells than the table's 1 columns"
        );
        assert_eq!(
            table_error("\\begin{tabular}{lx}a\\end{tabular}"),
            "2:32: falx reads the column types `l`, `c`, `r`, `p{...}`, `|` and `@{}`, not `x`"
        );
        assert_eq!(
            table_error("\\begin{tabular}{l}\\cmidrule{1-2} a\\end{tabular}"),
            "2:44: `\\cmidrule` takes a column range such as `{2-3}`"
        );
        assert_eq!(
            table_error("\\begin{tabular}{ll}a \\multicolumn{2}{c}{b}\\end{tabular}"),
            "2:38: a `\\multicolumn` fills a whole cell"
        );
        assert_eq!(
            table_error("\\begin{tabular}{l}\\end{tabular}"),
            "2:17: this table has no rows"
        );
        assert_eq!(
            table_error("\\begin{table}\\caption{x}\\end{table}"),
            "2:30: a table needs a `tabular`"
        );
        assert_eq!(
            table_error("\\hline"),
            "2:17: `\\hline` does not belong inside a line of text"
        );
    }

    fn coloured_source(body: &str) -> String {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{xcolor,upgreek}}\n\
             \\definecolor{{brand}}{{HTML}}{{FF8000}}\n\
             \\begin{{document}}\n{body}\n\\end{{document}}\n"
        )
    }

    fn coloured(body: &str) -> Document {
        let source = coloured_source(body);
        build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)))
    }

    /// The text and colour of each run of text in the first paragraph.
    fn runs(d: &Document) -> Vec<(String, Option<Colour>)> {
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!("expected a paragraph")
        };
        inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Text(t, style, _) => Some((t.clone(), style.colour)),
                _ => None,
            })
            .collect()
    }

    const RED: Option<Colour> = Some(Colour::new(255, 0, 0));
    const BLUE: Option<Colour> = Some(Colour::new(0, 0, 255));

    #[test]
    fn textcolor_colours_its_text_only() {
        let d = coloured("a \\textcolor{red}{b \\textbf{c}} d");
        assert_eq!(
            runs(&d),
            [
                ("a".into(), None),
                ("b".into(), RED),
                ("c".into(), RED),
                ("d".into(), None)
            ]
        );
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let Inline::Text(_, bold, _) = &inlines[4] else {
            panic!()
        };
        assert!(bold.bold && bold.colour == RED);
    }

    #[test]
    fn black_the_source_names_is_not_the_ink() {
        let d = coloured("a \\textcolor{black}{b} {\\color{black} c}");
        assert_eq!(
            runs(&d),
            [
                ("a".into(), None),
                ("b".into(), Some(Colour::BLACK)),
                ("c".into(), Some(Colour::BLACK))
            ]
        );
    }

    #[test]
    fn color_colours_the_rest_of_its_group() {
        let d = coloured("a {b \\color{blue} c {\\color{red} d} e} f");
        assert_eq!(
            runs(&d),
            [
                ("a".into(), None),
                ("b".into(), None),
                ("c".into(), BLUE),
                ("d".into(), RED),
                ("e".into(), BLUE),
                ("f".into(), None)
            ]
        );
    }

    #[test]
    fn a_colour_applies_in_captions_cells_and_references() {
        let d = coloured(
            "\\begin{figure}\\caption{\\textcolor{red}{Cap}}\\label{f}\\end{figure}\n\
             \\textcolor{blue}{\\ref{f}}",
        );
        let Block::Figure { caption, .. } = &d.blocks[0] else {
            panic!()
        };
        let Some(Inline::Text(_, style, _)) = caption.as_ref().and_then(|c| c.last()) else {
            panic!()
        };
        assert_eq!(style.colour, RED);
        let Block::Paragraph { inlines, .. } = &d.blocks[1] else {
            panic!()
        };
        let Inline::Ref(r) = &inlines[0] else {
            panic!()
        };
        assert_eq!(r.style.colour, BLUE);
    }

    #[test]
    fn definecolor_works_in_the_preamble_and_the_body() {
        let d = coloured(
            "\\definecolor{grey}{rgb}{0.2,0.2,0.2}\\textcolor{brand}{a}\\textcolor{grey}{b}\
             \\textcolor{brand!50!black}{c}\\textcolor[HTML]{00FF00}{d}\\textcolor[RGB]{0,0,255}{e}",
        );
        let colours: Vec<Option<Colour>> = runs(&d).into_iter().map(|r| r.1).collect();
        assert_eq!(
            colours,
            [
                Some(Colour::new(255, 128, 0)),
                Some(Colour::new(51, 51, 51)),
                Some(Colour::new(128, 64, 0)),
                Some(Colour::new(0, 255, 0)),
                BLUE,
            ]
        );
    }

    #[test]
    fn math_takes_the_colour_of_its_text() {
        let d = coloured("\\textcolor{red}{$x$} {\\color{blue} $y$} $z$");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let colours: Vec<Option<Colour>> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Math(_, colour) => Some(*colour),
                _ => None,
            })
            .collect();
        assert_eq!(colours, [RED, BLUE, None]);
    }

    #[test]
    fn colour_mistakes_say_what_is_wrong() {
        let message = |body: &str| error(&coloured_source(body));
        assert_eq!(
            message("\\textcolor{mauve}{a}"),
            "5:11: falx does not know the colour `mauve`; `\\definecolor` defines it"
        );
        assert_eq!(
            message("\\color{red} a"),
            "5:1: falx reads `\\color` only inside a group, as in `{\\color{red} text}`"
        );
        assert_eq!(
            message("\\definecolor{c}{HTML}{12} a"),
            "5:22: `12` is not six hex digits"
        );
    }

    #[test]
    fn a_typed_character_in_math_is_read_and_kept_as_typed() {
        let d = doc("Text $\\alpha$ and $\u{3b1} \u{2264} \u{3b2}$ and \\[ x \u{2192} y \\]");
        let Block::Paragraph { inlines, .. } = &d.blocks[0] else {
            panic!()
        };
        let sources: Vec<&str> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Math(f, _) => Some(f.source.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(sources, ["\\alpha", "\u{3b1} \u{2264} \u{3b2}"]);
    }

    #[test]
    fn a_typed_character_in_math_with_no_command_is_an_error() {
        let source =
            "\\documentclass{article}\n\\begin{document}\nText $x + \u{e9}$.\n\\end{document}\n";
        assert_eq!(
            error(source),
            "3:11: `\u{e9}` is not a character falx knows in math"
        );
    }

    #[test]
    fn a_package_takes_the_options_falx_sets_the_same() {
        for preamble in [
            "\\usepackage[numbers,square]{natbib}",
            "\\usepackage[ hidelinks , unicode ]{hyperref}",
            "\\usepackage[reqno]{amsmath}",
            "\\usepackage[rgb]{xcolor}",
            "\\usepackage[]{url}",
        ] {
            let source = format!(
                "\\documentclass{{article}}\n{preamble}\n\\begin{{document}}\n\\end{{document}}\n"
            );
            let built =
                build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
            assert!(built.blocks.is_empty());
        }
    }

    #[test]
    fn a_package_option_falx_does_not_set_is_an_error() {
        assert_eq!(
            error("\\documentclass{article}\n\\usepackage[authoryear]{natbib}"),
            "2:12: falx does not take the option `authoryear` for the package `natbib`"
        );
        assert_eq!(
            error("\\documentclass{article}\n\\usepackage[numbers,sort]{natbib}"),
            "2:12: falx does not take the option `sort` for the package `natbib`"
        );
        assert_eq!(
            error("\\documentclass{article}\n\\usepackage[leqno]{amsmath}"),
            "2:12: falx does not take the option `leqno` for the package `amsmath`"
        );
        assert_eq!(
            error("\\documentclass{article}\n\\usepackage[dvipsnames]{xcolor}"),
            "2:12: falx does not take the option `dvipsnames` for the package `xcolor`"
        );
        // LaTeX passes the option to both packages, and url
        // has no option `numbers`
        assert_eq!(
            error("\\documentclass{article}\n\\usepackage[numbers]{natbib,url}"),
            "2:12: falx does not take the option `numbers` for the package `url`"
        );
    }

    fn bare(source: &str) -> Document {
        build(source, "1 January 2026").unwrap_or_else(|e| panic!("{}", e.display(source)))
    }

    #[test]
    fn boilerplate_is_optional() {
        let body = "\\section{A}\nText $x$.\n";
        assert!(bare(body).same_as(&doc(body)));
        let preamble = "\\title{T}\n\\begin{document}\n\\maketitle\nText.\n\\end{document}\n";
        let class = format!("\\documentclass{{article}}\n{preamble}");
        assert!(bare(preamble).same_as(&bare(&class)));
        let implicit = "\\title{T}\n\\maketitle\nText.\n";
        assert!(bare(implicit).same_as(&bare(&class)));
        let options = bare("\\documentclass[12pt,a4paper]{article}\nText.\n");
        assert_eq!((options.size, options.paper), (12.0, Paper::A4));
        assert!(bare("").blocks.is_empty());
    }

    fn paragraph(d: &Document) -> &[Inline] {
        let Some(Block::Paragraph { inlines, .. }) = d.blocks.first() else {
            panic!("{:?}", d.blocks)
        };
        inlines
    }

    #[test]
    fn const_and_newcommand_define_the_same_constant() {
        let body = "The \\tool works.\n";
        let forms = [
            "const tool = nail\n",
            "\\newcommand{\\tool}{nail}\n",
            "\\newcommand\\tool{nail}\n",
            "\\newcommand*{\\tool}{nail\\xspace}\n",
        ];
        let first = bare(&format!("{}{body}", forms[0]));
        for form in forms {
            assert!(first.same_as(&bare(&format!("{form}{body}"))), "{form}");
        }
        assert_eq!(first.constants.len(), 1);
        assert_eq!(text(paragraph(&first)), "The [nail] works.");
    }

    #[test]
    fn a_constant_is_part_of_the_document() {
        let used = bare("const tool = nail\nThe \\tool works.\n");
        assert!(!used.same_as(&bare("const tool = nail\nThe nail works.\n")));
        assert!(!used.same_as(&bare("const tool = hammer\nThe \\tool works.\n")));
        let unused = bare("const tool = nail\nThe nail works.\n");
        assert!(!unused.same_as(&bare("The nail works.\n")));
        let order = bare("const a = x\nconst b = y\nText.\n");
        assert!(!order.same_as(&bare("const b = y\nconst a = x\nText.\n")));
        assert!(used.same_as(&bare(
            "const tool = nail\n\n% shifted\nThe \\tool  works.\n"
        )));
    }

    #[test]
    fn a_use_reads_its_value_as_text_in_the_style_around_it() {
        let d = bare("const tool = \\emph{nail}\n\\textbf{a \\tool} and \\tool{}s\n");
        let inlines = paragraph(&d);
        assert_eq!(text(inlines), "a [nail] and [nail]s");
        let Inline::Constant {
            style,
            inlines: set,
            span,
            ..
        } = &inlines[2]
        else {
            panic!("{inlines:?}")
        };
        assert!(style.bold);
        let Inline::Text(_, inner, inner_span) = &set[0] else {
            panic!()
        };
        assert!(inner.bold && inner.italic);
        assert_eq!(inner_span, span);
    }

    #[test]
    fn a_value_uses_a_constant_defined_before_it() {
        let d = bare("const a = x\n\\newcommand{\\b}{\\a{} y}\nSee \\b.\n");
        assert_eq!(text(paragraph(&d)), "See [[x] y].");
    }

    #[test]
    fn a_math_constant_stays_in_the_formula_source() {
        let d = bare("const ith = \\texttt{i}^\\texttt{th}\nThe $\\ith$ entry.\n");
        let Inline::Math(formula, _) = &paragraph(&d)[2] else {
            panic!()
        };
        assert_eq!(formula.source, "\\ith");
    }

    #[test]
    fn an_error_in_a_value_names_the_definition_and_the_use() {
        assert_eq!(
            error("const tool = \\textsc{nail}\nThe \\tool."),
            "1:14: falx does not know `\\textsc` (in the constant used at 2:5)"
        );
        assert_eq!(
            error("const a = \\textsc{x}\nconst b = \\a\nThe \\b."),
            "1:11: falx does not know `\\textsc` (in the constant used at 3:5)"
        );
        assert_eq!(
            error("const a = \\b\nconst b = x\nThe \\a."),
            "1:11: falx does not know `\\b` (in the constant used at 3:5)"
        );
        assert_eq!(
            error("const sq = $x \\foo$\nThe \\sq."),
            "1:15: `\\foo` is not a command falx knows (in the constant used at 2:5)"
        );
        assert_eq!(
            error("const R = \\mathbb{R}\nconst s = $\\R \\foo$\n\\s"),
            "2:15: `\\foo` is not a command falx knows (in the constant used at 3:1)"
        );
        assert_eq!(
            error("const R = \\mathbb{R}\nThe \\R."),
            "1:11: falx does not know `\\mathbb` (in the constant used at 2:5)"
        );
    }

    #[test]
    fn a_reference_and_a_citation_in_a_value_resolve() {
        let d = bare(
            "\\usepackage{natbib}\nconst see = see \\ref{s} and \\cite{k}\n\\section{A}\\label{s}\n\\see.\n",
        );
        let Some(Block::Paragraph { inlines, .. }) = d.blocks.get(1) else {
            panic!()
        };
        assert_eq!(text(inlines), "[see 1 and <k>].");
    }

    #[test]
    fn errors() {
        assert_eq!(
            error("\\usepackage{url}\n\\documentclass{article}"),
            "2:1: `\\documentclass` must come first"
        );
        assert_eq!(
            error("Text.\n\\title{T}"),
            "2:1: `\\title` belongs before the document's text"
        );
        assert_eq!(
            error("\\begin{document}\\end{document}\nText."),
            "2:1: nothing may come after `\\end{document}`"
        );
        assert_eq!(
            error("\\documentclass{book}"),
            "1:15: falx sets only the `article` class"
        );
        assert_eq!(
            error("\\documentclass{article}\\usepackage{tikz}"),
            "1:35: falx does not implement the package `tikz`"
        );
        assert_eq!(
            error("\\documentclass{article}\\begin{document}\\ref{x}\\end{document}"),
            "1:40: no `\\label{x}` matches this"
        );
    }
}
