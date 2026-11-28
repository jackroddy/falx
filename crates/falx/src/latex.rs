//! Writes a `Document` as a LaTeX source file.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::colour::Colour;
use crate::doc::{
    AlignKind, AlignRow, Block, CellAlign, Citation, CiteKind, Document, Formula, Image, Inline,
    Item, Panel, PanelKind, Row, Rule, Spacing, Spec, Style, Table, VAlign, Width,
};
use crate::math;

/// Which package forms the LaTeX takes where a construct has a plain form
/// and a package form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Write `\eqref{key}` and load amsmath, instead of `(\ref{key})`.
    pub amsmath: bool,
    /// Write `\url{...}` for a monospace web address and load url,
    /// instead of `\texttt{...}`.
    pub url: bool,
    /// Write `\citep` and `\citet` and load natbib, even for a source
    /// `\cite`. Plain LaTeX writes `\cite`, and `Author et al.~\cite{key}` for `\citet`.
    pub natbib: bool,
}

impl Profile {
    /// Plain LaTeX: the form without a package of every construct.
    pub fn plain() -> Profile {
        Profile::default()
    }

    /// The package form of every construct that has one.
    pub fn packages() -> Profile {
        Profile {
            amsmath: true,
            url: true,
            natbib: true,
        }
    }
}

/// Write a complete `.tex` file for the document.
pub fn write(document: &Document, profile: Profile) -> String {
    let writer = Writer::new(document, profile);
    let mut body = String::new();
    writer.blocks(&document.blocks, true, &mut body);
    let mut title = String::new();
    writer.title(&mut title);
    let mut out = String::new();
    writer.preamble(&mut out);
    out.push_str(&title);
    out.push_str("\n\\begin{document}\n");
    out.push_str(&body);
    out.push_str("\\end{document}\n");
    out
}

struct Writer<'d> {
    document: &'d Document,
    profile: Profile,
    /// The packages the commands written so far are from.
    packages: RefCell<BTreeSet<&'static str>>,
    /// The colours `\textcolor` has named so far.
    colours: RefCell<BTreeSet<Colour>>,
    /// The Greek letters written as text so far, and the upgreek
    /// command of each.
    greek: RefCell<BTreeMap<char, &'static str>>,
}

/// A line longer than this ends at its next space.
const LINE: usize = 72;

impl<'d> Writer<'d> {
    fn new(document: &'d Document, profile: Profile) -> Writer<'d> {
        Writer {
            document,
            profile,
            packages: RefCell::new(BTreeSet::new()),
            colours: RefCell::new(BTreeSet::new()),
            greek: RefCell::new(BTreeMap::new()),
        }
    }

    fn uses(&self, package: &'static str) {
        self.packages.borrow_mut().insert(package);
    }

    /// Record the character `c`, written as text, when it is a Greek
    /// letter that the preamble declares.
    fn uses_letter(&self, c: char) {
        if let Some(command) = math::upgreek(c) {
            self.uses("upgreek");
            self.greek.borrow_mut().insert(c, command);
        }
    }

    /// Write text that needs no escaping, and record its Greek letters.
    fn typed(&self, text: &str, out: &mut String) {
        out.push_str(text);
        text.chars().for_each(|c| self.uses_letter(c));
    }

    /// Write the class, the packages, the Greek letters and the colour
    /// definitions that the body and the title use.
    fn preamble(&self, out: &mut String) {
        let document = self.document;
        let paper = match document.paper {
            crate::doc::Paper::Letter => "letterpaper",
            crate::doc::Paper::A4 => "a4paper",
        };
        out.push_str(&format!(
            "\\documentclass[{}pt,{paper}]{{article}}\n",
            document.size
        ));
        for package in self.packages.borrow().iter() {
            out.push_str(&format!("\\usepackage{{{package}}}\n"));
        }
        for (letter, command) in self.greek.borrow().iter() {
            out.push_str(&format!(
                "\\DeclareUnicodeCharacter{{{:04X}}}{{\\ensuremath{{\\{command}}}}}\n",
                *letter as u32
            ));
        }
        for colour in self.colours.borrow().iter().filter(|c| c.name().is_none()) {
            out.push_str(&format!(
                "\\definecolor{{{}}}{{HTML}}{{{}}}\n",
                colour_name(*colour),
                colour.hex()
            ));
        }
    }

    fn title(&self, out: &mut String) {
        let Some(Block::Title {
            title,
            authors,
            date,
        }) = find_title(&self.document.blocks)
        else {
            return;
        };
        out.push_str("\\title{");
        self.inlines(title, out);
        out.push_str("}\n");
        if !authors.is_empty() {
            out.push_str("\\author{");
            for (i, author) in authors.iter().enumerate() {
                if i > 0 {
                    out.push_str(" \\and ");
                }
                self.inlines(author, out);
            }
            out.push_str("}\n");
        }
        out.push_str("\\date{");
        self.inlines(date, out);
        out.push_str("}\n");
    }

    /// The address of a monospace text that `\url` can hold.
    fn url<'i>(&self, inline: &'i Inline) -> Option<&'i str> {
        let Inline::Text(text, style, _) = inline else {
            return None;
        };
        let address = text.starts_with("http://") || text.starts_with("https://");
        let plain = style.mono && !style.bold && !style.italic;
        // pdflatex prints nothing for a declared Greek letter in
        // `\url`, and reports no error
        let holds = !text.contains(['{', '}', '\\', ' '])
            && !text.chars().any(|c| math::upgreek(c).is_some());
        (self.profile.url && address && plain && holds).then_some(text.as_str())
    }

    /// Write blocks with a blank line between. `indent` is whether a
    /// paragraph first among them is indented without being asked.
    fn blocks(&self, blocks: &[Block], indent: bool, out: &mut String) {
        for (i, block) in blocks.iter().enumerate() {
            let indented = match i {
                0 => indent,
                _ => indents_after(&blocks[i - 1]),
            };
            // a blank line makes the next paragraph indented, so a
            // paragraph that LaTeX leaves flush follows on the next line
            let flush = matches!(block, Block::Paragraph { indent: false, .. }) && !indented;
            if i > 0 && !flush {
                out.push('\n');
            }
            self.block(block, indented, out);
        }
    }

    fn block(&self, block: &Block, indented: bool, out: &mut String) {
        match block {
            Block::Title { .. } => out.push_str("\\maketitle\n"),
            Block::Abstract(inner) => self.environment("abstract", inner, out),
            Block::Quote(inner) => self.environment("quote", inner, out),
            Block::Center(inner) => self.environment("center", inner, out),
            Block::Heading {
                level,
                number,
                title,
                labels,
            } => {
                let name = match level {
                    1 => "section",
                    2 => "subsection",
                    _ => "subsubsection",
                };
                let star = if number.is_some() { "" } else { "*" };
                out.push_str(&format!("\\{name}{star}{{"));
                self.inlines(title, out);
                out.push('}');
                for key in labels {
                    out.push_str(&format!("\\label{{{key}}}"));
                }
                out.push('\n');
            }
            Block::Paragraph { indent, inlines } => {
                if !indent && indented {
                    out.push_str("\\noindent ");
                }
                self.inlines(inlines, out);
                out.push('\n');
            }
            Block::Equation {
                number,
                formula,
                labels,
            } => self.equation(number.is_some(), formula, labels, out),
            Block::Align { kind, rows } => self.align(*kind, rows, out),
            Block::Figure {
                rows,
                caption,
                labels,
                ..
            } => {
                out.push_str("\\begin{figure}[t]\n  \\centering\n");
                for (i, row) in rows.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    for panel in row {
                        self.panel(panel, out);
                    }
                }
                if let Some(caption) = caption {
                    out.push_str("  \\caption{");
                    self.inlines(caption, out);
                    out.push_str("}\n");
                }
                labels_on_lines(labels, out);
                out.push_str("\\end{figure}\n");
            }
            Block::Table {
                labels,
                table,
                caption,
                caption_above,
                centered,
                ..
            } => {
                out.push_str("\\begin{table}[t]\n");
                if *centered {
                    out.push_str("  \\centering\n");
                }
                let write_caption = |out: &mut String| {
                    if let Some(caption) = caption {
                        out.push_str("  \\caption{");
                        self.inlines(caption, out);
                        out.push_str("}\n");
                    }
                };
                if *caption_above {
                    write_caption(out);
                }
                self.tabular(table, "  ", out);
                if !*caption_above {
                    write_caption(out);
                }
                for key in labels {
                    out.push_str(&format!("  \\label{{{key}}}\n"));
                }
                out.push_str("\\end{table}\n");
            }
            Block::Tabular(table) => self.tabular(table, "", out),
            Block::Image(image) => self.image(image, "", out),
            Block::List { ordered, items } => {
                let name = if *ordered { "enumerate" } else { "itemize" };
                out.push_str(&format!("\\begin{{{name}}}\n"));
                for item in items {
                    self.item(item, out);
                }
                out.push_str(&format!("\\end{{{name}}}\n"));
            }
            Block::Bibliography { style, files, .. } => {
                let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
                out.push_str(&format!(
                    "\\bibliographystyle{{{}}}\n\\bibliography{{{}}}\n",
                    style.name(),
                    names.join(",")
                ));
            }
            Block::PageBreak => out.push_str("\\newpage\n"),
        }
    }

    fn tabular(&self, table: &Table, indent: &str, out: &mut String) {
        out.push_str(&format!(
            "{indent}\\begin{{tabular}}{{{}}}\n",
            spec_text(&table.spec)
        ));
        for row in &table.rows {
            out.push_str(indent);
            out.push_str("  ");
            match row {
                Row::Rule(rule, _) => {
                    if *rule != Rule::Hline {
                        self.uses("booktabs");
                    }
                    out.push_str(&rule_text(rule));
                }
                Row::Cells(cells) => {
                    for (i, cell) in cells.iter().enumerate() {
                        let mut text = String::new();
                        self.inlines(&cell.inlines, &mut text);
                        if let Some(own) = &cell.spec {
                            text = format!(
                                "\\multicolumn{{{}}}{{{}}}{{{text}}}",
                                cell.columns,
                                spec_text(own)
                            );
                        }
                        if i == 0 {
                            // a `[` or `*` first in a row would be read as
                            // the argument of the `\\` before it
                            if text.starts_with(['[', '*']) {
                                out.push_str("{}");
                            }
                        } else {
                            out.push_str(" & ");
                        }
                        out.push_str(&text);
                    }
                    out.push_str(" \\\\");
                }
            }
            out.push('\n');
        }
        out.push_str(&format!("{indent}\\end{{tabular}}\n"));
    }

    fn environment(&self, name: &str, inner: &[Block], out: &mut String) {
        out.push_str(&format!("\\begin{{{name}}}\n"));
        self.blocks(inner, true, out);
        out.push_str(&format!("\\end{{{name}}}\n"));
    }

    fn equation(&self, numbered: bool, formula: &Formula, labels: &[String], out: &mut String) {
        let (open, close) = if numbered {
            ("\\begin{equation}", "\\end{equation}")
        } else {
            ("\\[", "\\]")
        };
        out.push_str(open);
        out.push_str("\n  ");
        self.formula(formula.source.trim(), out);
        out.push('\n');
        if numbered {
            labels_on_lines(labels, out);
        }
        out.push_str(close);
        out.push('\n');
    }

    /// An `align` or `gather`, starred when no row is numbered, and
    /// otherwise with `\nonumber` on each row that has no number.
    fn align(&self, kind: AlignKind, rows: &[AlignRow], out: &mut String) {
        let name = match kind {
            AlignKind::Align => "align",
            AlignKind::Gather => "gather",
        };
        self.uses("amsmath");
        let starred = rows.iter().all(|row| row.number.is_none());
        let star = if starred { "*" } else { "" };
        out.push_str(&format!("\\begin{{{name}{star}}}\n"));
        for (i, row) in rows.iter().enumerate() {
            out.push_str("  ");
            self.formula(row.formula.source.trim(), out);
            if !starred && row.number.is_none() {
                out.push_str(" \\nonumber");
            }
            for key in &row.labels {
                out.push_str(&format!(" \\label{{{key}}}"));
            }
            if i + 1 < rows.len() {
                out.push_str(" \\\\");
            }
            out.push('\n');
        }
        out.push_str(&format!("\\end{{{name}{star}}}\n"));
    }

    fn image(&self, image: &Image, indent: &str, out: &mut String) {
        self.uses("graphicx");
        out.push_str(indent);
        out.push_str("\\includegraphics");
        if let Some(width) = image.width {
            out.push_str(&format!("[width={}]", length(width)));
        }
        out.push_str(&format!("{{{}}}\n", image.path));
    }

    /// Write a panel at the figure's indent, after the space before it.
    fn panel(&self, panel: &Panel, out: &mut String) {
        match panel.gap {
            Spacing::Space => {}
            Spacing::Fill => out.push_str("  \\hfill\n"),
            Spacing::Em(ems) => out.push_str(&format!("  {}\n", em_gap(ems))),
            Spacing::Width(width) => out.push_str(&format!("  \\hspace{{{}}}\n", length(width))),
        }
        let (name, letter) = match panel.kind {
            PanelKind::Loose => {
                match &panel.content[..] {
                    [Block::Image(image)] => self.image(image, "  ", out),
                    [Block::Tabular(table)] => self.tabular(table, "  ", out),
                    _ => unreachable!("a loose panel holds one image or one tabular"),
                }
                return;
            }
            PanelKind::Minipage => ("minipage", false),
            PanelKind::Subfigure(_) => {
                self.uses("subcaption");
                ("subfigure", true)
            }
        };
        let align = match panel.align {
            VAlign::Top => 't',
            VAlign::Center => 'c',
            VAlign::Bottom => 'b',
        };
        let width = panel.width.expect("an environment names its width");
        out.push_str(&format!(
            "  \\begin{{{name}}}[{align}]{{{}}}\n",
            length(width)
        ));
        if panel.centered {
            out.push_str("    \\centering\n");
        }
        let mut from = 0;
        for (i, block) in panel.content.iter().enumerate() {
            if let Block::Image(image) = block {
                self.blocks(&panel.content[from..i], true, out);
                self.image(image, "    ", out);
                from = i + 1;
            }
        }
        self.blocks(&panel.content[from..], true, out);
        if let Some(caption) = &panel.caption {
            out.push_str("    \\caption{");
            self.inlines(caption, out);
            out.push_str("}\n");
        }
        for key in &panel.labels {
            out.push_str(&format!("    \\label{{{key}}}\n"));
        }
        debug_assert!(letter || panel.labels.is_empty());
        out.push_str(&format!("  \\end{{{name}}}\n"));
    }

    fn item(&self, item: &Item, out: &mut String) {
        out.push_str("  \\item");
        if let Some(label) = &item.label {
            let mut text = String::new();
            self.inlines(label, &mut text);
            if text.contains(']') {
                text = format!("{{{text}}}");
            }
            out.push_str(&format!("[{text}]"));
        }
        if !item.blocks.is_empty() {
            out.push(' ');
        }
        // LaTeX does not indent the first paragraph of an item
        self.blocks(&item.blocks, false, out);
        if item.blocks.is_empty() {
            out.push('\n');
        }
    }

    /// Write inlines, with one `\textcolor` around each run of one colour.
    fn inlines(&self, inlines: &[Inline], out: &mut String) {
        let mut at = 0;
        while at < inlines.len() {
            let Some(colour) = tint(&inlines[at]) else {
                let end = inlines[at..]
                    .iter()
                    .position(|i| tint(i).is_some())
                    .map_or(inlines.len(), |p| at + p);
                self.uncoloured(&inlines[at..end], out);
                at = end;
                continue;
            };
            // the run ends at the last inline of its colour before one
            // of another colour, and spaces between are inside it
            let mut end = at + 1;
            for (i, inline) in inlines.iter().enumerate().skip(at + 1) {
                match colour_of(inline) {
                    Some(other) if other != colour => break,
                    Some(_) => end = i + 1,
                    None => {}
                }
            }
            self.uses("xcolor");
            self.colours.borrow_mut().insert(colour);
            out.push_str(&format!("\\textcolor{{{}}}{{", colour_name(colour)));
            self.uncoloured(&inlines[at..end], out);
            out.push('}');
            at = end;
        }
    }

    /// Write inlines, leaving out their colour.
    fn uncoloured(&self, inlines: &[Inline], out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text(text, style, _) => match self.url(inline) {
                    Some(address) => {
                        self.uses("url");
                        out.push_str(&format!("\\url{{{address}}}"));
                    }
                    None => styled(*style, out, |out| self.escape(text, out)),
                },
                Inline::Space => {
                    let line_start = out.rfind('\n').map_or(0, |i| i + 1);
                    out.push(if out.len() - line_start > LINE {
                        '\n'
                    } else {
                        ' '
                    });
                }
                Inline::Tie => out.push('~'),
                Inline::LineBreak => out.push_str("\\\\\n"),
                Inline::Kern(ems) => kern(*ems, out),
                Inline::Skip(width) => out.push_str(&format!("\\hspace{{{}}}", length(*width))),
                Inline::Math(formula, _) => {
                    out.push('$');
                    self.formula(&formula.source, out);
                    out.push('$');
                }
                Inline::Ref(r) => self.reference(&r.key, r.paren, r.style, out),
                Inline::Cite(c) => self.citation(c, out),
            }
        }
    }

    fn citation(&self, c: &Citation, out: &mut String) {
        let keys = c.keys.join(",");
        styled(c.style, out, |out| {
            let natbib = self.profile.natbib;
            if natbib {
                self.uses("natbib");
            }
            let command = match (c.kind, natbib) {
                (CiteKind::Paren, true) => "citep",
                (CiteKind::Text, true) => "citet",
                _ => "cite",
            };
            let notes = |out: &mut String, before: Option<&String>, after: Option<&String>| match (
                before, after,
            ) {
                (None, None) => {}
                (None, Some(after)) => {
                    out.push('[');
                    self.typed(after, out);
                    out.push(']');
                }
                (Some(before), after) => {
                    out.push('[');
                    self.typed(before, out);
                    out.push_str("][");
                    self.typed(after.map_or("", |a| a), out);
                    out.push(']');
                }
            };
            if natbib || c.kind == CiteKind::Paren && c.before.is_none() {
                out.push('\\');
                out.push_str(command);
                notes(out, c.before.as_ref(), c.after.as_ref());
                out.push_str(&format!("{{{keys}}}"));
                return;
            }
            // plain LaTeX has one note, and `\citet` is the authors and
            // the number: `\cite[after]{key}` after the text of `before`
            if let Some(before) = &c.before {
                self.typed(before, out);
                out.push(' ');
            }
            if c.kind == CiteKind::Paren {
                out.push_str("\\cite");
                notes(out, None, c.after.as_ref());
                out.push_str(&format!("{{{keys}}}"));
                return;
            }
            for (i, key) in c.keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if let Some(authors) = c.authors.get(i) {
                    self.escape(authors, out);
                    out.push('~');
                }
                out.push_str("\\cite");
                if i + 1 == c.keys.len() {
                    notes(out, None, c.after.as_ref());
                }
                out.push_str(&format!("{{{key}}}"));
            }
        });
    }

    /// Write a formula's source, and record the package of each command
    /// and environment in it.
    fn formula(&self, source: &str, out: &mut String) {
        let source = typed_as_commands(source);
        // what is left outside ASCII is the text of `\text` and its kin
        self.typed(&source, out);
        let mut rest = &source[..];
        while let Some(at) = rest.find('\\') {
            rest = &rest[at + 1..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let name = &rest[..end];
            rest = &rest[end..];
            if name.is_empty() {
                // `\\`, `\{` and the like name no package
                let skip = rest.chars().next().map_or(0, char::len_utf8);
                rest = &rest[skip..];
            } else if let Some(package) = math::package(name) {
                self.uses(package);
            } else if name == "begin"
                && let Some(after) = rest.trim_start().strip_prefix('{')
                && let Some(environment) = after.split('}').next()
                && let Some(package) = math::environment_package(environment.trim())
            {
                self.uses(package);
            }
        }
    }

    /// Write text so LaTeX reads it back as the same characters.
    fn escape(&self, text: &str, out: &mut String) {
        for c in text.chars() {
            let token = match c {
                '#' | '$' | '%' | '&' | '_' | '{' | '}' => {
                    out.push('\\');
                    out.push(c);
                    continue;
                }
                '\\' => "\\textbackslash{}",
                '~' => "\\textasciitilde{}",
                '^' => "\\textasciicircum{}",
                '<' => "\\textless{}",
                '>' => "\\textgreater{}",
                '|' => "\\textbar{}",
                '\u{201c}' => "``",
                '\u{201d}' => "''",
                '\u{2018}' => "`",
                '\u{2019}' => "'",
                '\u{2013}' => "--",
                '\u{2014}' => "---",
                '\u{2026}' => "\\ldots{}",
                c => {
                    // a `[` or `*` right after `\\` would be read as its
                    // argument
                    if matches!(c, '[' | '*') && out.ends_with("\\\\\n") {
                        out.push_str("{}");
                    }
                    join_apart(out, c);
                    out.push(c);
                    self.uses_letter(c);
                    continue;
                }
            };
            join_apart(out, token.chars().next().unwrap_or(' '));
            out.push_str(token);
        }
    }

    fn reference(&self, key: &str, paren: bool, style: Style, out: &mut String) {
        styled(style, out, |out| match (paren, self.profile.amsmath) {
            (true, true) => {
                self.uses("amsmath");
                out.push_str(&format!("\\eqref{{{key}}}"));
            }
            (true, false) => out.push_str(&format!("(\\ref{{{key}}})")),
            (false, _) => out.push_str(&format!("\\ref{{{key}}}")),
        });
    }
}

/// The colour of an inline that has one: text, a reference or a formula.
fn colour_of(inline: &Inline) -> Option<Colour> {
    match inline {
        Inline::Text(_, style, _) => Some(style.colour),
        Inline::Ref(r) => Some(r.style.colour),
        Inline::Cite(c) => Some(c.style.colour),
        Inline::Math(_, colour) => Some(*colour),
        _ => None,
    }
}

/// The colour of an inline when it is not black.
fn tint(inline: &Inline) -> Option<Colour> {
    colour_of(inline).filter(|c| *c != Colour::BLACK)
}

/// The name a colour takes in the LaTeX: its xcolor name, or one that
/// the preamble defines from its hex digits.
fn colour_name(colour: Colour) -> String {
    match colour.name() {
        Some(name) => name.to_string(),
        None => format!("falx{}", colour.hex()),
    }
}

/// The formula with each typed character written as its command, since
/// pdflatex reads math only in ASCII. The argument of `\text` and its
/// kin is text and keeps its characters.
fn typed_as_commands(source: &str) -> Cow<'_, str> {
    if source.is_ascii() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while let Some(c) = source[i..].chars().next() {
        if c == '\\' {
            let len = math::text_argument_start(&source[i..]).map_or_else(
                || escape_len(&source[i..]),
                |start| start + text_len(&source[i + start..]),
            );
            out.push_str(&source[i..i + len]);
            i += len;
            continue;
        }
        i += c.len_utf8();
        let Some(name) = math::command_for(c).filter(|_| !c.is_ascii()) else {
            out.push(c);
            continue;
        };
        out.push('\\');
        out.push_str(name);
        // a letter after the name would read as part of it
        if source[i..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            out.push(' ');
        }
    }
    Cow::Owned(out)
}

/// The length of the `\` at the start of `source` and the character
/// after it.
fn escape_len(source: &str) -> usize {
    1 + source[1..].chars().next().map_or(0, char::len_utf8)
}

/// The length of a text argument's text and its closing `}`, which
/// `source` starts after the `{`.
fn text_len(source: &str) -> usize {
    let mut depth = 0usize;
    let mut i = 0;
    while let Some(c) = source[i..].chars().next() {
        match c {
            '\\' => {
                i += escape_len(&source[i..]);
                continue;
            }
            '{' => depth += 1,
            '}' if depth == 0 => return i + 1,
            '}' => depth -= 1,
            _ => {}
        }
        i += c.len_utf8();
    }
    source.len()
}

/// Write a `\label` on its own line for each key.
fn labels_on_lines(labels: &[String], out: &mut String) {
    for key in labels {
        out.push_str(&format!("  \\label{{{key}}}\n"));
    }
}

/// The first title block, which sets the `\title`, `\author` and
/// `\date` for every `\maketitle`.
fn find_title(blocks: &[Block]) -> Option<&Block> {
    for block in blocks {
        let inner = match block {
            Block::Title { .. } => return Some(block),
            Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
                find_title(inner)
            }
            Block::List { items, .. } => items.iter().find_map(|i| find_title(&i.blocks)),
            _ => None,
        };
        if inner.is_some() {
            return inner;
        }
    }
    None
}

/// Whether `build` indents a paragraph that follows the block without
/// being asked.
fn indents_after(block: &Block) -> bool {
    matches!(
        block,
        Block::Abstract(_)
            | Block::Paragraph { .. }
            | Block::Bibliography { .. }
            | Block::PageBreak
    )
}

/// A column specification as `\begin{tabular}` and `\multicolumn` take it.
fn spec_text(spec: &Spec) -> String {
    let mut text = String::new();
    for (i, gap) in spec.gaps.iter().enumerate() {
        if !gap.padded {
            text.push_str("@{}");
        }
        text.extend(std::iter::repeat_n('|', gap.rules as usize));
        let Some(column) = spec.columns.get(i) else {
            continue;
        };
        match (column.width, column.align) {
            (Some(Width::Points(points)), _) => text.push_str(&format!("p{{{points}bp}}")),
            (Some(Width::Line(fraction)), _) => {
                text.push_str(&format!("p{{{fraction}\\linewidth}}"));
            }
            (None, CellAlign::Left) => text.push('l'),
            (None, CellAlign::Center) => text.push('c'),
            (None, CellAlign::Right) => text.push('r'),
        }
    }
    text
}

fn rule_text(rule: &Rule) -> String {
    match rule {
        Rule::Hline => "\\hline".into(),
        Rule::Top => "\\toprule".into(),
        Rule::Mid => "\\midrule".into(),
        Rule::Bottom => "\\bottomrule".into(),
        Rule::Cmid { columns, trim } => {
            let option = match (trim.left, trim.right) {
                (false, false) => "",
                (true, false) => "(l)",
                (false, true) => "(r)",
                (true, true) => "(lr)",
            };
            format!(
                "\\cmidrule{option}{{{}-{}}}",
                columns.start + 1,
                columns.end
            )
        }
    }
}

/// Wrap what `inner` writes in the commands for the style.
fn styled(style: Style, out: &mut String, inner: impl FnOnce(&mut String)) {
    let mut open = 0;
    for (on, command) in [
        (style.bold, "\\textbf{"),
        (style.italic, "\\textit{"),
        (style.mono, "\\texttt{"),
    ] {
        if on {
            out.push_str(command);
            open += 1;
        }
    }
    inner(out);
    out.extend(std::iter::repeat_n('}', open));
}

/// A length as `\includegraphics` and `\hspace` take it.
fn length(width: Width) -> String {
    match width {
        Width::Points(points) => format!("{}bp", (points * 1000.0).round() / 1000.0),
        Width::Line(fraction) => format!("{fraction}\\linewidth"),
    }
}

/// The command for a space of `ems` between panels.
fn em_gap(ems: f32) -> String {
    if (ems - 1.0).abs() < 1e-4 {
        "\\quad".into()
    } else if (ems - 2.0).abs() < 1e-4 {
        "\\qquad".into()
    } else {
        format!("\\hspace{{{ems}em}}")
    }
}

fn kern(ems: f32, out: &mut String) {
    let near = |to: f32| (ems - to).abs() < 1e-4;
    if near(1.0 / 6.0) {
        out.push_str("\\,");
    } else if near(1.0) {
        out.push_str("\\quad{}");
    } else if near(2.0) {
        out.push_str("\\qquad{}");
    } else {
        out.push_str(&format!("\\hspace{{{ems}em}}"));
    }
}

/// Separate a character from the one before it with `{}` where LaTeX
/// would join the two into one: `--`, `''`, ` `` ` and `?`` `.
fn join_apart(out: &mut String, next: char) {
    let joins = matches!(
        (out.chars().next_back(), next),
        (Some('-'), '-') | (Some('\''), '\'') | (Some('`'), '`') | (Some('?' | '!'), '`')
    );
    if joins {
        out.push_str("{}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cite;
    use crate::doc::{self, Reference};
    use std::collections::HashMap;

    const BIB: &str = "@article{a, title={A}, author={Smith, Ann and Jones, Bo}, year={1999}}\n\
                       @book{b, title={B}, author={Zed, Al and Lee, Di and Kim, Ed}, year={2001}}\n\
                       @misc{c, title={C}, year={2002}}\n";

    fn bibs() -> HashMap<String, String> {
        HashMap::from([("one".to_string(), BIB.to_string())])
    }

    const TODAY: &str = "1 January 2026";

    fn source(preamble: &str, body: &str) -> String {
        format!(
            "\\documentclass{preamble}\n\\usepackage{{amsmath,amssymb,graphicx,subcaption,url}}\n\
             \\begin{{document}}\n{body}\n\\end{{document}}\n"
        )
    }

    fn build(source: &str) -> Document {
        doc::build(source, TODAY).unwrap_or_else(|e| panic!("{}\n{source}", e.display(source)))
    }

    /// Drop what the LaTeX cannot keep: byte offsets into the source, the
    /// whitespace around a formula, and the last bits of a width.
    fn clean(document: &mut Document) {
        clean_blocks(&mut document.blocks);
    }

    fn clean_blocks(blocks: &mut [Block]) {
        for block in blocks {
            match block {
                Block::Title {
                    title,
                    authors,
                    date,
                } => {
                    clean_inlines(title);
                    authors.iter_mut().for_each(|a| clean_inlines(a));
                    // `\today` is one text, and a date written out is
                    // words and spaces
                    let text: String = date
                        .iter()
                        .map(|i| match i {
                            Inline::Text(t, ..) => t.as_str(),
                            _ => " ",
                        })
                        .collect();
                    *date = vec![Inline::Text(text, Style::default(), 0..0)];
                }
                Block::Heading { title: inlines, .. } | Block::Paragraph { inlines, .. } => {
                    clean_inlines(inlines)
                }
                Block::Equation { formula, .. } => clean_formula(formula),
                Block::Align { rows, .. } => {
                    for row in rows {
                        clean_formula(&mut row.formula);
                    }
                }
                Block::Figure { rows, caption, .. } => {
                    for panel in rows.iter_mut().flatten() {
                        round_gap(&mut panel.gap);
                        round_width(&mut panel.width);
                        clean_blocks(&mut panel.content);
                        if let Some(caption) = &mut panel.caption {
                            clean_inlines(caption);
                        }
                    }
                    if let Some(caption) = caption {
                        clean_inlines(caption);
                    }
                }
                Block::Image(image) => {
                    image.span = 0..0;
                    round_width(&mut image.width);
                }
                Block::Table { table, caption, .. } => {
                    clean_table(table);
                    if let Some(caption) = caption {
                        clean_inlines(caption);
                    }
                }
                Block::Tabular(table) => clean_table(table),
                Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
                    clean_blocks(inner)
                }
                Block::List { items, .. } => {
                    for item in items {
                        if let Some(label) = &mut item.label {
                            clean_inlines(label);
                        }
                        clean_blocks(&mut item.blocks);
                    }
                }
                Block::Bibliography { files, .. } => {
                    files.iter_mut().for_each(|file| file.span = 0..0)
                }
                Block::PageBreak => {}
            }
        }
    }

    fn round_width(width: &mut Option<Width>) {
        if let Some(Width::Points(w)) = width {
            *w = (*w * 1000.0).round() / 1000.0;
        }
    }

    fn round_gap(gap: &mut Spacing) {
        if let Spacing::Width(Width::Points(w)) = gap {
            *w = (*w * 1000.0).round() / 1000.0;
        }
    }

    fn clean_table(table: &mut Table) {
        table.span = 0..0;
        let round = |spec: &mut Spec| {
            for column in &mut spec.columns {
                if let Some(Width::Points(w)) = &mut column.width {
                    *w = (*w * 1000.0).round() / 1000.0;
                }
            }
        };
        round(&mut table.spec);
        for row in &mut table.rows {
            let cells = match row {
                Row::Cells(cells) => cells,
                Row::Rule(_, span) => {
                    *span = 0..0;
                    continue;
                }
            };
            for cell in cells {
                cell.span = 0..0;
                if let Some(own) = &mut cell.spec {
                    round(own);
                }
                clean_inlines(&mut cell.inlines);
            }
        }
    }

    fn clean_inlines(inlines: &mut [Inline]) {
        for inline in inlines {
            match inline {
                Inline::Math(formula, _) => clean_formula(formula),
                Inline::Ref(r) => r.span = 0..0,
                Inline::Cite(c) => c.span = 0..0,
                Inline::Text(_, _, span) => *span = 0..0,
                Inline::Skip(Width::Points(w)) => *w = (*w * 1000.0).round() / 1000.0,
                _ => {}
            }
        }
    }

    fn clean_formula(formula: &mut Formula) {
        formula.start = 0;
        formula.source = typed_as_commands(formula.source.trim()).into_owned();
    }

    /// Write the document, build the result, and check that it is the
    /// same document. Returns the LaTeX.
    fn round_trip(document: &Document, profile: Profile) -> String {
        let tex = write(document, profile);
        let mut again = build(&tex);
        if !document.bibliographies().is_empty() {
            cite::resolve(&mut again, &bibs()).unwrap();
        }
        let mut original = document.clone();
        clean(&mut original);
        clean(&mut again);
        assert_eq!(original, again, "\n{tex}");
        assert_eq!(tex, write(&build(&tex), profile), "writing is not stable");
        tex
    }

    fn check(body: &str) -> String {
        let document = build(&source("{article}", body));
        round_trip(&document, Profile::packages())
    }

    #[test]
    fn the_example_paper_round_trips() {
        let paper = include_str!("../../../examples/paper.falx");
        let document = build(paper);
        build(&write(&document, Profile::plain()));
        let tex = round_trip(&document, Profile::packages());
        assert!(tex.contains("\\documentclass[10pt,letterpaper]{article}"));
        assert!(tex.contains("\\section{Mathematics}\\label{sec:math}"));
        assert!(tex.contains("\\eqref{eq:sum}"));
    }

    #[test]
    fn the_math_example_round_trips() {
        let document = build(include_str!("../../../examples/math.falx"));
        let tex = round_trip(&document, Profile::packages());
        assert!(tex.contains("\\begin{align}\n  f(x) &= (x + 1)^2 \\label{eq:f} \\\\"));
        assert!(tex.contains("\\begin{cases}"));
    }

    #[test]
    fn class_options_and_title_block() {
        let source = "\\documentclass[12pt,a4paper]{article}\n\\title{A \\emph{T}}\n\
                      \\author{One \\and Two}\n\\begin{document}\n\\maketitle\nText.\n\
                      \\end{document}\n";
        let document = build(source);
        let tex = round_trip(&document, Profile::plain());
        assert!(tex.starts_with("\\documentclass[12pt,a4paper]{article}\n"));
        assert!(tex.contains("\\author{One \\and Two}\n"));
        assert!(tex.contains(&format!("\\date{{{TODAY}}}")));
        assert!(tex.contains("\\begin{document}\n\\maketitle\n"));
    }

    #[test]
    fn a_document_without_a_title_has_no_title_commands() {
        let tex = check("Text.");
        assert!(!tex.contains("\\title") && !tex.contains("\\maketitle"));
    }

    #[test]
    fn headings_labels_and_references() {
        let tex = check(
            "\\section{A}\\label{a}\n\\subsection{B}\\label{b}\n\\subsubsection{C}\n\
             \\section*{Plain}\nSee \\ref{a}, \\ref{b} and \\textbf{\\ref{c}}.\n\
             \\subsection{D}\\label{c}\n",
        );
        assert!(tex.contains("\\subsection{B}\\label{b}\n"));
        assert!(tex.contains("\\section*{Plain}"));
        assert!(tex.contains("\\textbf{\\ref{c}}"));
    }

    #[test]
    fn a_block_keeps_every_label_that_names_it() {
        let tex = check(
            "\\section{A}\\label{a}\\label{b}\nText \\label{mid} more, \\ref{mid}.\n\
             \\begin{equation}x\\label{e1}\\label{e2}\\end{equation}\n\
             \\begin{figure}\\caption{C}\\label{f1}\\label{f2}\\end{figure}\n\
             \\ref{b} \\eqref{e2} \\ref{f1}",
        );
        // a label inside a paragraph moves to the end of its block
        assert!(tex.contains("\\section{A}\\label{a}\\label{b}\\label{mid}\n"));
        assert!(tex.contains("  x\n  \\label{e1}\n  \\label{e2}\n\\end{equation}"));
        assert!(tex.contains("  \\label{f1}\n  \\label{f2}\n\\end{figure}"));
    }

    #[test]
    fn equations_and_their_labels() {
        let tex = check(
            "\\[ a + b \\]\n\\begin{equation}\nx^2 \\label{sq}\n\\end{equation}\n\
             \\begin{displaymath}y\\end{displaymath}\n\
             \\begin{equation*}z\\end{equation*}\n\
             Inline $\\alpha$ and $\\mathbb{R}$, then \\eqref{sq}.",
        );
        assert!(tex.contains("\\begin{equation}\n  x^2\n  \\label{sq}\n\\end{equation}"));
        assert!(tex.contains("\\[\n  a + b\n\\]"));
        assert!(tex.contains("\\usepackage{amsmath}"));
    }

    #[test]
    fn align_and_gather_round_trip_with_their_numbers_and_labels() {
        let tex = check(
            "\\begin{align}\n  a &= b \\label{r1} \\\\\n  c &= d \\nonumber \\\\\n  e &= f \\label{r3}\n\\end{align}\n\
             \\begin{align*}\n  g &= h \\\\\n  i &= j\n\\end{align*}\n\
             \\begin{gather}\n  k = l \\\\\n  m = n \\nonumber\n\\end{gather}\n\
             \\begin{gather*}\n  o = p\n\\end{gather*}\n\
             See \\eqref{r3}.",
        );
        assert!(tex.contains(
            "\\begin{align}\n  a &= b \\label{r1} \\\\\n  c &= d \\nonumber \\\\\n  e &= f \\label{r3}\n\\end{align}"
        ));
        assert!(tex.contains("\\begin{align*}\n  g &= h \\\\\n  i &= j\n\\end{align*}"));
        assert!(tex.contains("\\begin{gather}\n  k = l \\\\\n  m = n \\nonumber\n\\end{gather}"));
        assert!(tex.contains("\\begin{gather*}\n  o = p\n\\end{gather*}"));
        assert!(tex.contains("\\usepackage{amsmath}"));
    }

    #[test]
    fn math_environments_inside_a_formula_round_trip() {
        let tex = check(
            "\\[ \\begin{cases} x & y \\\\ z & w \\end{cases} \
             \\begin{array}{l|cr} a & b & c \\end{array} \
             \\begin{pmatrix} 1 & 2 \\end{pmatrix} \\begin{split} a &= b \\end{split} \
             \\operatorname*{argmax}_x \\mathop{ab}\\limits \\mkern 3mu \\begingroup x \\endgroup \\]\n\
             Then \\ensuremath{x^2}.",
        );
        assert!(tex.contains("\\begin{cases}"));
        assert!(tex.contains("\\begin{array}{l|cr}"));
        assert!(tex.contains("\\ensuremath") || tex.contains("$x^2$"));
    }

    #[test]
    fn every_inline_round_trips() {
        let tex = check(
            "Plain \\textbf{bold \\textit{both \\texttt{all}}} \\emph{em \\emph{back}} \
             \\textit{i} \\texttt{m} a~b\\\\\nnext\\,thin\\quad wide\\qquad wider $x$ end.",
        );
        assert!(tex.contains("\\,thin\\quad{}wide\\qquad{}wider"));
        assert!(tex.contains("a~b\\\\\nnext"));
    }

    #[test]
    fn every_special_character_round_trips() {
        let tex = check(
            "\\# \\$ \\% \\& \\_ \\{ \\} \\textbackslash{} \\textasciitilde{} \
             \\textasciicircum{} \\textless{} \\textgreater{} \\textbar{} \
             ``quoted'' `single' don't 3--5 a---b wait\\ldots{} end",
        );
        assert!(tex.contains("\\# \\$ \\% \\& \\_ \\{ \\}"));
        for command in [
            "\\textbackslash{}",
            "\\textasciitilde{}",
            "\\textasciicircum{}",
            "\\textless{}",
            "\\textgreater{}",
            "\\textbar{}",
        ] {
            assert!(tex.contains(command), "{command}");
        }
        assert!(tex.contains("``quoted'' `single'"));
        assert!(tex.contains("3--5 a---b"));
        assert!(tex.contains("wait\\ldots{} end"));
    }

    #[test]
    fn characters_that_would_join_are_kept_apart() {
        let document = build(&source("{article}", "a-{}--b '{}' ?{}`c !{}`d {}-{}-"));
        let tex = round_trip(&document, Profile::plain());
        assert!(tex.contains("a-{}--b '{}'"));
        assert!(tex.contains("?{}`c !{}`d"));
    }

    #[test]
    fn a_bracket_after_a_line_break_is_not_its_argument() {
        let document = build(&source("{article}", "a\\\\{}[b] c\\\\{}*d"));
        let tex = round_trip(&document, Profile::plain());
        assert!(tex.contains("a\\\\\n{}[b]"));
        assert!(tex.contains("c\\\\\n{}*d"));
    }

    #[test]
    fn non_ascii_text_is_written_as_is() {
        let document = build(&source(
            "{article}",
            "caf\u{e9} \u{141}\u{f3}d\u{17a} \u{2192}",
        ));
        let tex = round_trip(&document, Profile::plain());
        assert!(tex.contains("caf\u{e9} \u{141}\u{f3}d\u{17a} \u{2192}"));
        assert!(!tex.contains("inputenc"));
    }

    #[test]
    fn blocks_round_trip() {
        let tex = check(
            "\\begin{abstract}\nShort.\n\nTwo.\n\\end{abstract}\n\
             \\section{S}\nAfter a heading.\n\nIndented.\n\n\\noindent Flush.\n\
             \\newpage\nAfter a break.\n\
             \\begin{quote}\nQuoted.\n\\end{quote}\nAfter a quote.\n\
             \\begin{center}\nCentred \\\\ lines.\n\n\\noindent Second.\n\\end{center}\n",
        );
        assert!(tex.contains("\\noindent Flush."));
        assert!(tex.contains("\\newpage\n"));
    }

    #[test]
    fn lists_round_trip() {
        let tex = check(
            "\\begin{itemize}\n\\item One.\n\\item[Own] Two,\n\n second paragraph.\n\
             \\item[$x$ {]}] Math label.\n\
             \\item \\begin{enumerate}\n\\item Inner\n\\end{enumerate}\n\
             \\item \\[ y \\]\n\\end{itemize}\n\
             \\begin{enumerate}\n\\item Only.\n\\end{enumerate}",
        );
        assert!(tex.contains("\\item[Own] Two,"));
        assert!(tex.contains("\\item[{$x$ ]}]"));
    }

    #[test]
    fn figures_round_trip() {
        let tex = check(
            "\\begin{figure}[t]\n\\centering\n\\includegraphics[width=0.6\\linewidth]{a.png}\n\
             \\includegraphics[width=3cm]{dir/b.png}\n\\includegraphics{c.png}\n\
             \\caption{Cap \\emph{tion}.}\n\\label{fig:a}\n\\end{figure}\n\
             \\begin{figure}\n\\includegraphics[width=\\textwidth]{d.png}\n\\end{figure}\n\
             Figure~\\ref{fig:a}.",
        );
        assert!(tex.contains("\\includegraphics[width=0.6\\linewidth]{a.png}"));
        assert!(tex.contains("\\includegraphics{c.png}"));
        assert!(tex.contains("\\usepackage{graphicx}"));
        assert!(tex.contains("  \\label{fig:a}\n\\end{figure}"));
    }

    #[test]
    fn panels_round_trip() {
        let body = "\\begin{figure}[t]\\centering\n\
            \\begin{subfigure}[b]{0.48\\linewidth}\\centering\\includegraphics[width=\\linewidth]{a.png}\\caption{Left \\emph{one}.}\\label{s:a}\\end{subfigure}\n\
            \\hfill\n\
            \\begin{subfigure}[t]{0.48\\linewidth}\\includegraphics{b.png}\\caption{Right.}\\label{s:b}\\end{subfigure}\n\n\
            \\begin{minipage}{4cm}Text and a \\ref{s:a}.\n\n\\begin{tabular}{l}x\\end{tabular}\\includegraphics{c.png}\\end{minipage}\\hspace{0.1\\linewidth}\n\
            \\begin{minipage}[t]{3cm}\\centering one\\end{minipage}\n\
            \\hspace{5mm}\\begin{tabular}{r}y\\end{tabular}\\quad\\includegraphics[width=3cm]{d.png}\n\
            \\caption{Both.}\\label{f}\\end{figure}\n\
            \\ref{s:b} and \\ref{f}.";
        let tex = check(body);
        assert!(tex.contains("\\usepackage{subcaption}"));
        assert!(tex.contains("\\begin{subfigure}[b]{0.48\\linewidth}"));
        assert!(tex.contains("  \\hfill\n"));
        assert!(tex.contains("\\begin{minipage}[c]{113."));
        assert!(tex.contains("  \\quad\n"));
    }

    #[test]
    fn hspace_in_text_round_trips() {
        let tex = check("a\\hspace{3mm}b\\hspace{0.2\\linewidth}c\\hspace{1.5em}d");
        assert!(tex.contains("\\hspace{0.2\\linewidth}"));
        assert!(tex.contains("\\hspace{1.5em}"));
    }

    #[test]
    fn subcaption_is_loaded_for_subfigures_only() {
        let write_of = |body: &str, packages: &str| {
            let source = format!(
                "\\documentclass{{article}}\n\\usepackage{{{packages}}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
            );
            write(&build(&source), Profile::packages())
        };
        let minipage = "\\begin{figure}\\begin{minipage}{1cm}x\\end{minipage}\\end{figure}";
        assert!(!write_of(minipage, "graphicx").contains("subcaption"));
        let subfigure = "\\begin{figure}\\begin{subfigure}{1cm}x\\end{subfigure}\\end{figure}";
        let tex = write_of(subfigure, "subcaption");
        assert_eq!(tex.matches("\\usepackage{subcaption}").count(), 1);
    }

    #[test]
    fn the_figures_example_round_trips() {
        let example = include_str!("../../../examples/figures.falx");
        round_trip(&build(example), Profile::packages());
    }

    #[test]
    fn tables_round_trip() {
        let body = "\\begin{table}[t]\\centering\\caption{Above \\textbf{it}.}\\label{t:a}\n\
            \\begin{tabular}{@{}l|cp{3cm}r@{}}\\toprule\n\
            & \\multicolumn{2}{|c|}{Group \\& $x$} & \\multicolumn{1}{r}{y} \\\\\n\
            \\cmidrule(lr){2-3}\\cmidrule(l){4-4}\\cmidrule(r){1-1}\\cmidrule{2-2}\n\
            [one] & 1 & Some text that wraps & \\textbf{2} \\\\ \\midrule\n\
            two & & \\\\ \\\\ \\bottomrule\\end{tabular}\\end{table}\n\
            \\begin{table}\\begin{tabular}{|l|}\\hline a \\\\ \\hline\\end{tabular}\n\
            \\caption{Below.}\\end{table}\n\
            \\begin{center}\\begin{tabular}{p{0.5\\linewidth}||l}x & y\\end{tabular}\\end{center}\n\
            \\begin{tabular}{l}z\\end{tabular}\n\
            Table~\\ref{t:a}.";
        let source = format!(
            "\\documentclass{{article}}\n\\usepackage{{booktabs}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
        );
        let tex = round_trip(&build(&source), Profile::packages());
        assert!(tex.contains("\\begin{tabular}{@{}l|cp{"));
        assert!(tex.contains("\\multicolumn{2}{|c|}{Group \\& $x$}"));
        assert!(tex.contains("\\cmidrule(lr){2-3}"));
        assert!(tex.contains("{}[one]"));
        assert!(tex.contains("  \\label{t:a}\n\\end{table}"));
    }

    #[test]
    fn booktabs_is_loaded_for_its_rules_only() {
        let source = "\\documentclass{article}\n\\begin{document}\n\
                      \\begin{tabular}{l}\\hline a\\end{tabular}\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert!(!tex.contains("booktabs"));
    }

    #[test]
    fn the_tables_example_round_trips() {
        let example = include_str!("../../../examples/tables.falx");
        round_trip(&build(example), Profile::packages());
    }

    #[test]
    fn the_citations_example_round_trips() {
        let source = include_str!("../../../examples/citations.falx");
        let mut document = build(source);
        let bib = include_str!("../../../examples/citations.bib");
        let files = HashMap::from([("citations".to_string(), bib.to_string())]);
        cite::resolve(&mut document, &files).unwrap();
        let tex = write(&document, Profile::packages());
        let mut again = build(&tex);
        cite::resolve(&mut again, &files).unwrap();
        let mut original = document.clone();
        clean(&mut original);
        clean(&mut again);
        assert_eq!(original, again, "\n{tex}");
        assert!(tex.contains("\\bibliographystyle{plain}\n\\bibliography{citations}\n"));
    }

    #[test]
    fn citations_and_the_bibliography_round_trip() {
        let source = "\\documentclass{article}\n\\usepackage{natbib}\n\\begin{document}\n\
            See \\cite{a} and \\citep[p.~3]{a,b}, \\citet[see][]{c} and \\textbf{\\citep[x][y]{b}}.\n\
            \\begin{tabular}{l}\\citet{b} \\\\\\end{tabular}\n\
            \\bibliographystyle{unsrt}\n\\bibliography{one,two}\n\\end{document}\n";
        let mut document = doc::build(source, TODAY).unwrap();
        let mut both = bibs();
        both.insert("two".into(), String::new());
        cite::resolve(&mut document, &both).unwrap();
        let tex = write(&document, Profile::packages());
        assert!(tex.contains("\\citep{a} and \\citep[p.~3]{a,b}, \\citet[see][]{c}"));
        assert!(tex.contains("\\textbf{\\citep[x][y]{b}}"));
        assert!(tex.contains("\\bibliographystyle{unsrt}\n\\bibliography{one,two}\n"));
        let mut again = build(&tex);
        cite::resolve(&mut again, &both).unwrap();
        let (mut original, mut rebuilt) = (document.clone(), again);
        clean(&mut original);
        clean(&mut rebuilt);
        assert_eq!(original, rebuilt, "\n{tex}");
        assert_eq!(tex, write(&build(&tex), Profile::packages()));
    }

    #[test]
    fn a_coloured_citation_round_trips_and_is_drawn_in_its_colour() {
        let source = "\\documentclass{article}\n\\usepackage{natbib,xcolor}\n\\begin{document}\n\
            See \\textcolor{red}{\\cite{a} and \\citep{b}} and \\cite{c}.\n\
            \\bibliography{one}\n\\end{document}\n";
        let mut document = doc::build(source, TODAY).unwrap();
        cite::resolve(&mut document, &bibs()).unwrap();
        let tex = write(&document, Profile::packages());
        assert!(tex.contains("\\textcolor{red}{\\citep{a} and \\citep{b}} and \\citep{c}"));
        let mut again = build(&tex);
        cite::resolve(&mut again, &bibs()).unwrap();
        let (mut original, mut rebuilt) = (document.clone(), again);
        clean(&mut original);
        clean(&mut rebuilt);
        assert_eq!(original, rebuilt, "\n{tex}");

        let fonts = crate::fonts::Fonts::embedded();
        let pages = crate::layout::layout(&document, &fonts, &HashMap::new()).unwrap();
        let red = pages[0]
            .marks
            .iter()
            .filter(|m| m.colour == Colour::new(255, 0, 0))
            .count();
        // "[1]", " and ", "[2]" each set glyphs; the other text is black
        assert!(red >= 2, "{red} red marks");
    }

    #[test]
    fn plain_latex_writes_cite_for_every_citation() {
        let source = "\\documentclass{article}\n\\usepackage{natbib}\n\\begin{document}\n\
            \\citep{a} \\citet[p.~3]{a,b} \\citep[see][]{c}\n\\bibliography{one}\n\\end{document}\n";
        let mut document = doc::build(source, TODAY).unwrap();
        cite::resolve(&mut document, &bibs()).unwrap();
        let plain = Profile::plain();
        let tex = write(&document, plain);
        assert!(tex.contains(
            "\\cite{a} Smith and Jones~\\cite{a}, Zed et al.~\\cite[p.~3]{b} see \\cite{c}"
        ));
        assert!(!tex.contains("natbib") && !tex.contains("\\citep"));
    }

    #[test]
    fn natbib_citations_write_citep_and_citet() {
        let source = "\\documentclass{article}\n\\begin{document}\n\\cite{a} \\citet{a}\n\\bibliography{one}\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert!(tex.contains("\\citep{a} \\citet{a}"));
        assert!(tex.contains("\\usepackage{natbib}\n"));
        let tex = write(&build(source), Profile::plain());
        assert!(!tex.contains("natbib"));
    }

    #[test]
    fn the_profile_chooses_the_package_forms() {
        let body = "\\begin{equation}x\\label{e}\\end{equation}\n\
                    \\eqref{e} and \\url{https://example.org/a_b%20c}.";
        let document = build(&source("{article}", body));

        let packages = round_trip(&document, Profile::packages());
        assert!(packages.contains("\\eqref{e}"));
        assert!(packages.contains("\\url{https://example.org/a_b%20c}"));

        let plain = write(&document, Profile::plain());
        assert!(plain.contains("(\\ref{e})"));
        assert!(
            plain.contains("\\texttt{https://example.org/a\\_b\\%20c}"),
            "{plain}"
        );
        assert!(!plain.contains("\\eqref") && !plain.contains("\\url{"));
        build(&plain);
    }

    #[test]
    fn packages_are_loaded_only_when_needed() {
        let source = "\\documentclass{article}\n\\begin{document}\nText.\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert!(!tex.contains("\\usepackage"));

        let mut document = build(source);
        let mono = Style {
            mono: true,
            ..Style::default()
        };
        document.blocks.push(Block::Paragraph {
            indent: true,
            inlines: vec![
                Inline::Text("https://example.org".into(), mono, 0..0),
                Inline::Ref(Reference {
                    key: "k".into(),
                    paren: true,
                    style: Style::default(),
                    span: 0..0,
                    number: "1".into(),
                }),
            ],
        });
        let tex = write(&document, Profile::packages());
        assert!(tex.contains("\\usepackage{amsmath}\n\\usepackage{url}\n"));
        let tex = write(&document, Profile::plain());
        assert!(!tex.contains("\\usepackage"));
    }

    #[test]
    fn the_packages_the_source_loads_are_not_copied() {
        let source = "\\documentclass{article}\n\\usepackage{hyperref,amssymb}\n\\begin{document}\n\
                      \\url{https://example.org}\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert_eq!(tex.matches("\\usepackage").count(), 1);
        assert!(tex.contains("\\usepackage{url}\n"));
    }

    #[test]
    fn a_formula_loads_the_packages_of_its_commands() {
        let source = "\\documentclass{article}\n\\usepackage{amsmath,amssymb}\n\\begin{document}\n\
                      $\\mathbb{R} \\\\ x$\n\\[\\begin{cases} a \\end{cases}\\]\n\\end{document}\n";
        let tex = write(&build(source), Profile::plain());
        assert!(tex.contains("\\usepackage{amsmath}\n\\usepackage{amssymb}\n\n"));
        let source = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\
                      $\\text{a} \\begin{array}{c} b \\end{array}$\n\\end{document}\n";
        let tex = write(&build(source), Profile::plain());
        assert!(tex.contains("\\usepackage{amsmath}\n\n"));
        let source = "\\documentclass{article}\n\\begin{document}\n\
                      $\\begin{array}{c} b \\end{array}$\n\\end{document}\n";
        assert!(!write(&build(source), Profile::plain()).contains("\\usepackage"));
    }

    #[test]
    fn escaping() {
        let escaped = |text: &str| {
            let document = build(&source("{article}", ""));
            let mut out = String::new();
            Writer::new(&document, Profile::plain()).escape(text, &mut out);
            out
        };
        assert_eq!(escaped("# $ % & _ { }"), "\\# \\$ \\% \\& \\_ \\{ \\}");
        assert_eq!(escaped("\\"), "\\textbackslash{}");
        assert_eq!(
            escaped("~^<>|"),
            "\\textasciitilde{}\\textasciicircum{}\\textless{}\\textgreater{}\\textbar{}"
        );
        assert_eq!(escaped("\u{201c}a\u{201d} \u{2018}b\u{2019}"), "``a'' `b'");
        assert_eq!(escaped("1\u{2013}2\u{2014}3\u{2026}"), "1--2---3\\ldots{}");
        assert_eq!(escaped("\u{2019}\u{2019}"), "'{}'");
        assert_eq!(escaped("-\u{2013}"), "-{}--");
        assert_eq!(escaped("plain"), "plain");
    }

    #[test]
    fn kerns() {
        let kerned = |ems| {
            let mut out = String::new();
            kern(ems, &mut out);
            out
        };
        assert_eq!(kerned(1.0 / 6.0), "\\,");
        assert_eq!(kerned(1.0), "\\quad{}");
        assert_eq!(kerned(2.0), "\\qquad{}");
        assert_eq!(kerned(0.5), "\\hspace{0.5em}");
    }

    fn coloured_source(body: &str) -> String {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{amsmath,amssymb,xcolor,upgreek}}\n\
             \\definecolor{{brand}}{{HTML}}{{FF8040}}\n\
             \\begin{{document}}\n{body}\n\\end{{document}}\n"
        )
    }

    fn check_coloured(body: &str) -> String {
        let document = build(&coloured_source(body));
        round_trip(&document, Profile::packages())
    }

    #[test]
    fn colours_round_trip_with_one_textcolor_for_each_run() {
        let tex = check_coloured(
            "\\textcolor{red}{a \\textbf{b}} c \\textcolor{red}{d} \\textcolor{red}{e}\\quad \
             \\textcolor{red}{f}\n\n\
             \\textcolor{red}{g} \\textcolor{blue}{h} \\textcolor{red}{i}\n\n\
             {\\color{brand} j $x$ \\ref{s}} \\textcolor{white}{k} \\textcolor{black}{l}\n\
             \\section{S}\\label{s}",
        );
        assert!(
            tex.contains("\\textcolor{red}{a \\textbf{b}} c \\textcolor{red}{d e\\quad{}f}\n"),
            "{tex}"
        );
        assert!(tex.contains("\\textcolor{red}{g} \\textcolor{blue}{h} \\textcolor{red}{i}\n"));
        assert!(tex.contains("\\textcolor{falxFF8040}{j $x$ \\ref{s}} \\textcolor{white}{k} l\n"));
        assert!(tex.contains("\\definecolor{falxFF8040}{HTML}{FF8040}\n"));
        assert_eq!(tex.matches("\\definecolor").count(), 1);
        assert_eq!(tex.matches("\\usepackage{xcolor").count(), 1);
    }

    #[test]
    fn colours_round_trip_in_every_kind_of_text() {
        let tex = check_coloured(
            "\\begin{figure}\\caption{\\textcolor{red}{Cap}}\\end{figure}\n\
             \\begin{itemize}\\item[\\textcolor{blue}{L}] \\textcolor{red}{Item}\\end{itemize}\n\
             \\begin{tabular}{ll}\\textcolor{red}{a} & \\multicolumn{1}{c}{\\textcolor{blue}{b}}\\end{tabular}\n\
             \\textcolor[rgb]{0.5,0,1}{mixed} \\textcolor{red!30!blue}{mix}",
        );
        assert!(tex.contains("\\caption{\\textcolor{red}{Cap}}"));
        assert!(tex.contains("\\item[\\textcolor{blue}{L}] \\textcolor{red}{Item}"));
        assert!(tex.contains("\\textcolor{red}{a} & \\multicolumn{1}{c}{\\textcolor{blue}{b}}"));
        assert!(tex.contains("\\definecolor{falx8000FF}{HTML}{8000FF}\n"));
        assert!(tex.contains("\\definecolor{falx4D00B3}{HTML}{4D00B3}\n"));
    }

    #[test]
    fn a_coloured_title_is_written_after_its_definitions() {
        let source = coloured_source("\\maketitle").replace(
            "\\begin{document}",
            "\\title{\\textcolor{brand}{T}}\n\\begin{document}",
        );
        let tex = round_trip(&build(&source), Profile::plain());
        let define = tex.find("\\definecolor").unwrap();
        assert!(define < tex.find("\\title{\\textcolor{falxFF8040}{T}}").unwrap());
    }

    #[test]
    fn xcolor_and_definitions_are_written_only_for_colours_in_use() {
        let source = "\\documentclass{article}\n\\begin{document}\nText.\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert!(!tex.contains("xcolor") && !tex.contains("definecolor"));

        let mut document = build(source);
        let text = |colour| {
            Inline::Text(
                "x".into(),
                Style {
                    colour,
                    ..Style::default()
                },
                0..0,
            )
        };
        document.blocks.push(Block::Paragraph {
            indent: true,
            inlines: vec![text(Colour::new(255, 0, 0)), text(Colour::BLACK)],
        });
        let tex = write(&document, Profile::plain());
        assert!(tex.contains("\\usepackage{xcolor}\n\n\\begin{document}"));
        assert!(tex.contains("\\textcolor{red}{x}x"));
        assert!(!tex.contains("\\definecolor"));
    }

    #[test]
    fn typed_math_is_written_as_commands() {
        let tex = check(
            "Text $\u{3b1} \u{2264} \u{3b2}$, $x\u{b7}z$ and $\u{2211}_i \u{3b1}x$.\n\\[ x \u{2192} y \u{2208} S \\]",
        );
        assert!(tex.contains("$\\alpha \\le \\beta$"));
        assert!(tex.contains("$x\\cdot z$"));
        assert!(tex.contains("$\\sum_i \\alpha x$"));
        assert!(tex.contains("\\[\n  x \\to y \\in S\n\\]"));
        assert!(tex.is_ascii());
    }

    #[test]
    fn text_in_math_keeps_its_typed_characters() {
        let tex = check("$\\text{a\u{b7}b caf\u{e9}} \u{b7} \\textit{\\{\u{b7}\\}}\u{3b1}$");
        assert!(tex.contains("$\\text{a\u{b7}b caf\u{e9}} \\cdot \\textit{\\{\u{b7}\\}}\\alpha$"));
    }

    #[test]
    fn typed_greek_in_text_stays_typed_and_is_declared() {
        let source = "\\documentclass{article}\n\\usepackage{amsmath}\n\\title{\u{3a9}}\n\
                      \\begin{document}\n\\maketitle\n\
                      \u{3c9} \\textbf{\u{3b2}} \\cite[\u{3b3}]{a} $\\text{\u{3b1}} \u{3b4}$ \u{3b2} \\texttt{https://x.org/\u{3b2}}\n\
                      \\end{document}\n";
        let document = build(source);
        let declared = "\\usepackage{upgreek}\n\
                        \\DeclareUnicodeCharacter{03A9}{\\ensuremath{\\Upomega}}\n\
                        \\DeclareUnicodeCharacter{03B1}{\\ensuremath{\\upalpha}}\n\
                        \\DeclareUnicodeCharacter{03B2}{\\ensuremath{\\upbeta}}\n\
                        \\DeclareUnicodeCharacter{03B3}{\\ensuremath{\\upgamma}}\n\
                        \\DeclareUnicodeCharacter{03C9}{\\ensuremath{\\upomega}}\n\
                        \\title{\u{3a9}}\n";
        for profile in [Profile::plain(), Profile::packages()] {
            let tex = round_trip(&document, profile);
            assert!(tex.contains(declared), "{tex}");
            assert!(tex.contains("\u{3c9} \\textbf{\u{3b2}}"));
            assert!(tex.contains("[\u{3b3}]{a}"));
            assert!(tex.contains("$\\text{\u{3b1}} \\delta$ \u{3b2}"));
            assert!(tex.contains("\\texttt{https://x.org/\u{3b2}}"));
        }
    }

    #[test]
    fn new_math_commands_round_trip() {
        let tex = check_coloured(
            "$\\upalpha \\Upgamma \\mathtt{GLY}_{\\mathsf{ab}} \\boldsymbol{x\\alpha}$ \
             $\\text{a} \\textrm{b} \\textbf{c} \\textit{d} \\texttt{e\\_f} \\operatorname{tr}$ \
             $a \\bmod b \\pmod{c} \\mod d \\, \\; \\: \\! \\quad x$",
        );
        assert!(tex.contains("\\usepackage{amsmath}\n\\usepackage{upgreek}\n"));
        assert!(!tex.contains("xcolor"));
        assert!(tex.contains("\\mathtt{GLY}_{\\mathsf{ab}}"));
    }

    #[test]
    fn every_math_command_in_the_tables_round_trips() {
        let all = crate::math::command_names()
            .map(|name| format!("\\{name} x"))
            .collect::<Vec<_>>()
            .join(" ");
        check_coloured(&format!("${all}$"));
    }

    #[test]
    fn a_long_paragraph_wraps_at_spaces() {
        let words = vec!["word"; 60].join(" ");
        let tex = check(&words);
        assert!(tex.lines().all(|l| l.len() < 80));
    }
}
