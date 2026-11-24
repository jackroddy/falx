//! The document a source tree describes: blocks of styled text with
//! sections, equations and figures numbered and references resolved.

use std::collections::HashMap;

use crate::lang::{self, Arg, Body, Command, Environment, Error, Math, Node, Span};

/// A typeset-ready document.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub paper: Paper,
    /// The body font size in points: 10, 11 or 12.
    pub size: f32,
    /// The packages the source loads, in order.
    pub packages: Vec<String>,
    pub blocks: Vec<Block>,
}

impl Document {
    /// The images the figures embed, in document order.
    pub fn images(&self) -> Vec<&Image> {
        let mut found = Vec::new();
        collect_images(&self.blocks, &mut found);
        found
    }
}

fn collect_images<'d>(blocks: &'d [Block], found: &mut Vec<&'d Image>) {
    for block in blocks {
        match block {
            Block::Figure { images, .. } => found.extend(images),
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
            | Block::PageBreak => {}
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
    Figure {
        number: String,
        images: Vec<Image>,
        caption: Option<Vec<Inline>>,
        /// The `\label` keys that name this figure, in source order.
        labels: Vec<String>,
    },
    List {
        ordered: bool,
        items: Vec<Item>,
    },
    Quote(Vec<Block>),
    Center(Vec<Block>),
    PageBreak,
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
    /// A fraction of the line width, from `0.5\linewidth` or
    /// `0.5\textwidth`.
    Line(f32),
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
    Math(Formula),
    /// A `\ref` or `\eqref`.
    Ref(Reference),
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
}

/// The packages falx implements. A document may load only these.
const PACKAGES: &[&str] = &["amsmath", "amssymb", "graphicx", "url", "hyperref"];

/// Build the document from its source. `today` is the text `\today`
/// and a missing `\date` print.
pub fn build(source: &str, today: &str) -> Result<Document, Error> {
    let nodes = lang::parse(source)?;
    let mut builder = Builder {
        today: today.to_string(),
        ..Builder::default()
    };
    let mut document = Document {
        paper: Paper::Letter,
        size: 10.0,
        packages: Vec::new(),
        blocks: Vec::new(),
    };
    let mut body = None;
    let mut class = false;
    for node in &nodes {
        match node {
            Node::Space(_) | Node::Par(_) => {}
            Node::Command(c) if c.name == "documentclass" => {
                builder.class(c, &mut document)?;
                class = true;
            }
            node if !class => {
                return Err(Error::new("`\\documentclass` must come first", node.span()));
            }
            Node::Command(c) if c.name == "usepackage" => builder.packages(c)?,
            Node::Command(c) if matches!(c.name, "title" | "author" | "date") => {
                builder.meta(c)?;
            }
            Node::Environment(e) if e.name == "document" && body.is_none() => body = Some(e),
            node => {
                return Err(Error::new(
                    "only `\\documentclass`, `\\usepackage`, `\\title`, `\\author` and `\\date` \
                     may come before `\\begin{document}`",
                    node.span(),
                ));
            }
        }
    }
    if !class {
        return Err(Error::new(
            "a document starts with `\\documentclass{article}`",
            0..0,
        ));
    }
    let Some(body) = body else {
        return Err(Error::new(
            "the document has no `\\begin{document}`",
            source.len()..source.len(),
        ));
    };
    let Body::Nodes(nodes) = &body.body else {
        unreachable!("document is a text environment")
    };
    document.blocks = builder.blocks(nodes, Style::default())?;
    builder.resolve(&mut document.blocks)?;
    document.packages = builder.packages;
    Ok(document)
}

#[derive(Default)]
struct Builder {
    today: String,
    packages: Vec<String>,
    title: Option<Vec<Inline>>,
    authors: Vec<Vec<Inline>>,
    date: Option<Vec<Inline>>,
    sections: [u32; 3],
    equations: u32,
    figures: u32,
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

    fn packages(&mut self, c: &Command<'_>) -> Result<(), Error> {
        if let Some(options) = &c.args[0] {
            return Err(Error::new(
                "falx takes no package options yet",
                options.span(),
            ));
        }
        let names = required(c, 1);
        for name in names
            .raw()
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            if !PACKAGES.contains(&name) {
                return Err(Error::new(
                    format!("falx does not implement the package `{name}`"),
                    names.span(),
                ));
            }
            self.packages.push(name.to_string());
        }
        Ok(())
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

    fn needs(&self, package: Option<&str>, what: &str, span: &Span) -> Result<(), Error> {
        let Some(package) = package else {
            return Ok(());
        };
        let loaded = self
            .packages
            .iter()
            .any(|p| p == package || (package == "url" && p == "hyperref"));
        if loaded {
            Ok(())
        } else {
            Err(Error::new(
                format!("`{what}` needs `\\usepackage{{{package}}}`"),
                span.clone(),
            ))
        }
    }

    fn blocks(&mut self, nodes: &[Node<'_>], style: Style) -> Result<Vec<Block>, Error> {
        let mut blocks = Vec::new();
        let mut open = Open {
            indent: true,
            inlines: Vec::new(),
        };
        for node in nodes {
            match node {
                Node::Par(_) => {
                    close(&mut open, &mut blocks);
                    open.indent = true;
                }
                Node::Command(c) if c.name == "par" => {
                    close(&mut open, &mut blocks);
                    open.indent = true;
                }
                Node::Command(c) if c.name == "noindent" => open.indent = false,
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
                    blocks.push(self.equation(m, false));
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
        Ok(blocks)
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
                    None => vec![Inline::Text(
                        self.today.clone(),
                        Style::default(),
                        c.span.clone(),
                    )],
                };
                return Ok(Some(Block::Title {
                    title,
                    authors: self.authors.clone(),
                    date,
                }));
            }
            "newpage" | "clearpage" => return Ok(Some(Block::PageBreak)),
            "documentclass" | "usepackage" | "title" | "author" | "date" => {
                return Err(Error::new(
                    format!("`\\{}` belongs before `\\begin{{document}}`", c.name),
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

    fn equation(&mut self, m: &Math<'_>, numbered: bool) -> Block {
        let number = numbered.then(|| {
            self.equations += 1;
            self.current = self.equations.to_string();
            self.current_kind = Some(Kind::Equation);
            self.current.clone()
        });
        for label in &m.labels {
            self.add_label(label.name);
        }
        Block::Equation {
            number,
            formula: Formula {
                source: m.formula.clone(),
                start: m.formula_start,
            },
            labels: Vec::new(),
        }
    }

    fn environment(&mut self, e: &Environment<'_>, style: Style) -> Result<Block, Error> {
        let signature = lang::environment(e.name).expect("the parser checked the name");
        self.needs(
            signature.package,
            &format!("\\begin{{{}}}", e.name),
            &e.span,
        )?;
        let nodes = match &e.body {
            Body::Math(m) => {
                let numbered = e.name == "equation";
                if !numbered && let Some(label) = m.labels.first() {
                    return Err(Error::new(
                        "a `\\label` needs a numbered equation",
                        label.span.clone(),
                    ));
                }
                return Ok(self.equation(m, numbered));
            }
            Body::Nodes(nodes) => nodes,
        };
        match e.name {
            "abstract" => Ok(Block::Abstract(self.blocks(nodes, style)?)),
            "center" => Ok(Block::Center(self.blocks(nodes, style)?)),
            "quote" => Ok(Block::Quote(self.blocks(nodes, style)?)),
            "itemize" | "enumerate" => self.list(e, nodes, style),
            "figure" => self.figure(nodes),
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

    fn figure(&mut self, nodes: &[Node<'_>]) -> Result<Block, Error> {
        self.figures += 1;
        let number = self.figures.to_string();
        self.current = number.clone();
        self.current_kind = Some(Kind::Figure);
        let mut images = Vec::new();
        let mut caption = None;
        for node in nodes {
            match node {
                Node::Space(_) | Node::Par(_) => {}
                Node::Command(c) if c.name == "centering" => {}
                Node::Command(c) if c.name == "includegraphics" => {
                    self.needs(Some("graphicx"), "\\includegraphics", &c.span)?;
                    images.push(image(c)?);
                }
                Node::Command(c) if c.name == "caption" => {
                    let Some(Arg::Nodes(text, _)) = &c.args[1] else {
                        unreachable!("caption takes text")
                    };
                    caption = Some(self.inlines(text, Style::default())?);
                }
                Node::Command(c) if c.name == "label" => {
                    self.add_label(required(c, 0).raw());
                }
                node => {
                    return Err(Error::new(
                        "a figure holds `\\centering`, `\\includegraphics`, `\\caption` and `\\label`",
                        node.span(),
                    ));
                }
            }
        }
        Ok(Block::Figure {
            number,
            images,
            caption,
            labels: Vec::new(),
        })
    }

    fn inlines(&mut self, nodes: &[Node<'_>], style: Style) -> Result<Vec<Inline>, Error> {
        let mut inlines = Vec::new();
        for node in nodes {
            self.inline(node, style, &mut inlines)?;
        }
        Ok(trim(inlines))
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
            Node::Group(nodes, _) => {
                for node in nodes {
                    self.inline(node, style, out)?;
                }
            }
            Node::Math(m) if !m.display => out.push(Inline::Math(Formula {
                source: m.formula.clone(),
                start: m.formula_start,
            })),
            Node::Command(c) => self.inline_command(c, style, out)?,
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
        let signature = lang::command(c.name).expect("the parser checked the name");
        self.needs(signature.package, &format!("\\{}", c.name), &c.span)?;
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
            for node in nodes {
                self.inline(node, styled, out)?;
            }
            return Ok(());
        }
        let text = match c.name {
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
            "today" => &self.today.clone(),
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
            "\\" => {
                out.push(Inline::LineBreak);
                return Ok(());
            }
            "label" => {
                self.add_label(required(c, 0).raw());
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
                Block::Figure {
                    number,
                    caption,
                    labels,
                    ..
                } => {
                    self.take_keys(Kind::Figure, Some(number), labels);
                    if let Some(caption) = caption {
                        self.resolve_inlines(caption)?;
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
                Block::PageBreak => {}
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

    fn resolve_inlines(&self, inlines: &mut [Inline]) -> Result<(), Error> {
        for inline in inlines {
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

fn required<'n, 'a>(c: &'n Command<'a>, index: usize) -> &'n Arg<'a> {
    c.args[index]
        .as_ref()
        .expect("the parser reads every required argument")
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

fn parse_width(value: &str) -> Option<Width> {
    for line in ["\\linewidth", "\\textwidth", "\\columnwidth"] {
        if let Some(factor) = value.strip_suffix(line) {
            let factor = factor.trim();
            let factor = if factor.is_empty() {
                1.0
            } else {
                factor.parse().ok()?
            };
            return Some(Width::Line(factor));
        }
    }
    let units = [
        ("pt", 1.0),
        ("in", 72.27),
        ("cm", 28.4528),
        ("mm", 2.84528),
        ("bp", 1.00375),
    ];
    for (unit, points) in units {
        if let Some(number) = value.strip_suffix(unit) {
            let number: f32 = number.trim().parse().ok()?;
            // TeX points are 1/72.27 inch and PDF points 1/72
            return Some(Width::Points(number * points * 72.0 / 72.27));
        }
    }
    None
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

// the TeX ligatures the fonts leave to the input: dashes and quotes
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
                Inline::Kern(_) => "_".into(),
                Inline::Ref(r) if r.paren => format!("({})", r.number),
                Inline::Ref(r) => r.number.clone(),
                Inline::Math(f) => format!("${}$", f.source),
            })
            .collect()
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
            images,
            caption,
            labels,
        } = &d.blocks[0]
        else {
            panic!()
        };
        assert_eq!(number, "1");
        assert_eq!(*labels, ["fig:a"]);
        assert_eq!(images[0].path, "a.png");
        assert_eq!(images[0].width, Some(Width::Line(0.5)));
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

    #[test]
    fn errors() {
        assert_eq!(
            error("\\begin{document}\\end{document}"),
            "1:1: `\\documentclass` must come first"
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
            error("\\documentclass{article}\\begin{document}\\eqref{x}\\end{document}"),
            "1:40: `\\eqref` needs `\\usepackage{amsmath}`"
        );
        assert_eq!(
            error("\\documentclass{article}\\begin{document}\\ref{x}\\end{document}"),
            "1:40: no `\\label{x}` matches this"
        );
    }
}
