//! Writes a `Document` as a LaTeX source file.

use crate::doc::{Block, Document, Formula, Image, Inline, Item, Label, Style, Target, Width};

/// Which package forms the LaTeX takes where a construct has a plain form
/// and a package form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Write `\eqref{key}` and load amsmath, instead of `(\ref{key})`.
    pub amsmath: bool,
    /// Write `\url{...}` for a monospace web address and load url,
    /// instead of `\texttt{...}`.
    pub url: bool,
}

impl Profile {
    /// Plain LaTeX: no package beyond what the document loads itself.
    pub fn plain() -> Profile {
        Profile::default()
    }

    /// The package form of every construct that has one.
    pub fn packages() -> Profile {
        Profile {
            amsmath: true,
            url: true,
        }
    }
}

/// Write a complete `.tex` file for the document.
pub fn write(document: &Document, profile: Profile) -> String {
    let writer = Writer { document, profile };
    let mut out = String::new();
    writer.preamble(&mut out);
    out.push_str("\n\\begin{document}\n");
    writer.blocks(&document.blocks, true, &mut out);
    out.push_str("\\end{document}\n");
    out
}

struct Writer<'d> {
    document: &'d Document,
    profile: Profile,
}

/// A line longer than this ends at its next space.
const LINE: usize = 72;

impl Writer<'_> {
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
        let mut packages = document.packages.clone();
        for (needed, name) in [
            (self.needs_graphicx(), "graphicx"),
            (self.needs_amsmath(), "amsmath"),
            (self.needs_url(), "url"),
        ] {
            let covered = packages.iter().any(|p| p == name)
                || (name == "url" && packages.iter().any(|p| p == "hyperref"));
            if needed && !covered {
                packages.push(name.to_string());
            }
        }
        for package in packages {
            out.push_str(&format!("\\usepackage{{{package}}}\n"));
        }
        if let Some(Block::Title {
            title,
            authors,
            date,
        }) = find_title(&document.blocks)
        {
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
    }

    fn needs_graphicx(&self) -> bool {
        !self.document.images().is_empty()
    }

    fn needs_amsmath(&self) -> bool {
        self.profile.amsmath && any_inline(&self.document.blocks, &|i| self.is_eqref(i))
    }

    fn needs_url(&self) -> bool {
        any_inline(&self.document.blocks, &|i| self.url(i).is_some())
    }

    fn is_eqref(&self, inline: &Inline) -> bool {
        match inline {
            Inline::Text(_, style, _) => style
                .reference
                .is_some_and(|i| self.document.references[i].paren),
            Inline::Ref(r) => r.paren,
            _ => false,
        }
    }

    /// The address of a monospace text that `\url` can hold.
    fn url<'i>(&self, inline: &'i Inline) -> Option<&'i str> {
        let Inline::Text(text, style, _) = inline else {
            return None;
        };
        let address = text.starts_with("http://") || text.starts_with("https://");
        let plain = style.mono && !style.bold && !style.italic && style.reference.is_none();
        let holds = !text.contains(['{', '}', '\\', ' ']);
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
                if let Some(number) = number {
                    self.labels(Target::Section, number, "", out);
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
            Block::Equation { number, formula } => self.equation(number.as_deref(), formula, out),
            Block::Figure {
                number,
                images,
                caption,
            } => {
                out.push_str("\\begin{figure}[t]\n  \\centering\n");
                for image in images {
                    self.image(image, out);
                }
                if let Some(caption) = caption {
                    out.push_str("  \\caption{");
                    self.inlines(caption, out);
                    out.push_str("}\n");
                }
                self.labels(Target::Figure, number, "  ", out);
                out.push_str("\\end{figure}\n");
            }
            Block::List { ordered, items } => {
                let name = if *ordered { "enumerate" } else { "itemize" };
                out.push_str(&format!("\\begin{{{name}}}\n"));
                for item in items {
                    self.item(item, out);
                }
                out.push_str(&format!("\\end{{{name}}}\n"));
            }
            Block::PageBreak => out.push_str("\\newpage\n"),
        }
    }

    fn environment(&self, name: &str, inner: &[Block], out: &mut String) {
        out.push_str(&format!("\\begin{{{name}}}\n"));
        self.blocks(inner, true, out);
        out.push_str(&format!("\\end{{{name}}}\n"));
    }

    fn equation(&self, number: Option<&str>, formula: &Formula, out: &mut String) {
        let source = formula.source.trim();
        match number {
            Some(number) => {
                out.push_str(&format!("\\begin{{equation}}\n  {source}\n"));
                self.labels(Target::Equation, number, "  ", out);
                out.push_str("\\end{equation}\n");
            }
            None => out.push_str(&format!("\\[\n  {source}\n\\]\n")),
        }
    }

    fn image(&self, image: &Image, out: &mut String) {
        out.push_str("  \\includegraphics");
        match image.width {
            Some(Width::Points(points)) => out.push_str(&format!("[width={points}bp]")),
            Some(Width::Line(fraction)) => out.push_str(&format!("[width={fraction}\\linewidth]")),
            None => {}
        }
        out.push_str(&format!("{{{}}}\n", image.path));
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

    /// Write a `\label` for each label of the numbered block.
    fn labels(&self, target: Target, number: &str, indent: &str, out: &mut String) {
        let labels = &self.document.labels;
        let named = labels
            .iter()
            .filter(|l: &&Label| l.target == target && l.number == number);
        for label in named {
            if target == Target::Section {
                out.push_str(&format!("\\label{{{}}}", label.key));
            } else {
                out.push_str(&format!("{indent}\\label{{{}}}\n", label.key));
            }
        }
    }

    fn inlines(&self, inlines: &[Inline], out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text(text, style, _) => match style.reference {
                    Some(i) => {
                        let r = &self.document.references[i];
                        let plain = Style {
                            reference: None,
                            ..*style
                        };
                        self.reference(&r.key, r.paren, plain, out);
                    }
                    None => match self.url(inline) {
                        Some(address) => out.push_str(&format!("\\url{{{address}}}")),
                        None => styled(*style, out, |out| escape(text, out)),
                    },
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
                Inline::Math(formula) => out.push_str(&format!("${}$", formula.source)),
                Inline::Ref(r) => self.reference(&r.key, r.paren, r.style, out),
            }
        }
    }

    fn reference(&self, key: &str, paren: bool, style: Style, out: &mut String) {
        styled(style, out, |out| match (paren, self.profile.amsmath) {
            (true, true) => out.push_str(&format!("\\eqref{{{key}}}")),
            (true, false) => out.push_str(&format!("(\\ref{{{key}}})")),
            (false, _) => out.push_str(&format!("\\ref{{{key}}}")),
        });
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
        Block::Abstract(_) | Block::Paragraph { .. } | Block::PageBreak
    )
}

fn any_inline(blocks: &[Block], test: &dyn Fn(&Inline) -> bool) -> bool {
    blocks.iter().any(|block| match block {
        Block::Title {
            title,
            authors,
            date,
        } => title.iter().any(test) || authors.iter().flatten().any(test) || date.iter().any(test),
        Block::Heading { title: inlines, .. } | Block::Paragraph { inlines, .. } => {
            inlines.iter().any(test)
        }
        Block::Figure {
            caption: Some(caption),
            ..
        } => caption.iter().any(test),
        Block::Abstract(inner) | Block::Quote(inner) | Block::Center(inner) => {
            any_inline(inner, test)
        }
        Block::List { items, .. } => items
            .iter()
            .any(|item| item.label.iter().flatten().any(test) || any_inline(&item.blocks, test)),
        _ => false,
    })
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

/// Write text so LaTeX reads it back as the same characters.
fn escape(text: &str, out: &mut String) {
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
                continue;
            }
        };
        join_apart(out, token.chars().next().unwrap_or(' '));
        out.push_str(token);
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
    use crate::doc::{self, Reference};

    const TODAY: &str = "1 January 2026";

    fn source(preamble: &str, body: &str) -> String {
        format!(
            "\\documentclass{preamble}\n\\usepackage{{amsmath,amssymb,graphicx,url}}\n\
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
        for r in &mut document.references {
            r.span = 0..0;
        }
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
                Block::Figure {
                    images, caption, ..
                } => {
                    for image in images {
                        image.span = 0..0;
                        if let Some(Width::Points(w)) = &mut image.width {
                            *w = (*w * 1000.0).round() / 1000.0;
                        }
                    }
                    if let Some(caption) = caption {
                        clean_inlines(caption);
                    }
                }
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
                Block::PageBreak => {}
            }
        }
    }

    fn clean_inlines(inlines: &mut [Inline]) {
        for inline in inlines {
            match inline {
                Inline::Math(formula) => clean_formula(formula),
                Inline::Ref(r) => r.span = 0..0,
                Inline::Text(_, _, span) => *span = 0..0,
                _ => {}
            }
        }
    }

    fn clean_formula(formula: &mut Formula) {
        formula.start = 0;
        formula.source = formula.source.trim().to_string();
    }

    /// Write the document, build the result, and check that it is the
    /// same document. Returns the LaTeX.
    fn round_trip(document: &Document, profile: Profile) -> String {
        let tex = write(document, profile);
        let mut again = build(&tex);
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
        let document = build(&source("{article}", "caf\u{e9} \u{3b1}\u{3b2} \u{4e2d}"));
        let tex = round_trip(&document, Profile::plain());
        assert!(tex.contains("caf\u{e9} \u{3b1}\u{3b2} \u{4e2d}"));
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
                }),
            ],
        });
        let tex = write(&document, Profile::packages());
        assert!(tex.contains("\\usepackage{amsmath}\n\\usepackage{url}\n"));
        let tex = write(&document, Profile::plain());
        assert!(!tex.contains("\\usepackage"));
    }

    #[test]
    fn hyperref_covers_url() {
        let source = "\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n\
                      \\url{https://example.org}\n\\end{document}\n";
        let tex = write(&build(source), Profile::packages());
        assert_eq!(tex.matches("\\usepackage").count(), 1);
    }

    #[test]
    fn escaping() {
        let escaped = |text: &str| {
            let mut out = String::new();
            escape(text, &mut out);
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

    #[test]
    fn a_long_paragraph_wraps_at_spaces() {
        let words = vec!["word"; 60].join(" ");
        let tex = check(&words);
        assert!(tex.lines().all(|l| l.len() < 80));
    }
}
