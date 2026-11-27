//! The source language: a strict subset of LaTeX, read into a tree of
//! nodes that borrow from the source and carry byte spans.

use std::fmt;
use std::ops::Range;

/// A byte range into the source.
pub type Span = Range<usize>;

/// A problem with a document, at a place in its source.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub message: String,
    pub span: Span,
}

impl Error {
    pub fn new(message: impl Into<String>, span: Span) -> Error {
        Error {
            message: message.into(),
            span,
        }
    }

    /// The error as `line:column: message`, counting both from 1.
    pub fn display(&self, source: &str) -> String {
        let (line, column) = line_column(source, self.span.start);
        format!("{line}:{column}: {}", self.message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// The line and column of a byte offset, both counted from 1, with the
/// column in characters.
pub fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(source.len());
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].chars().count() + 1)
}

/// A piece of the source tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Node<'a> {
    /// Ordinary characters, as written.
    Text(&'a str, Span),
    /// Spaces and at most one line break between words.
    Space(Span),
    /// A blank line.
    Par(Span),
    /// `~`, a space that does not break.
    Tie(Span),
    /// `&`, which separates cells inside a `tabular`.
    Amp(Span),
    /// A `{ ... }` group.
    Group(Vec<Node<'a>>, Span),
    Command(Command<'a>),
    Environment(Environment<'a>),
    Math(Math<'a>),
}

impl Node<'_> {
    pub fn span(&self) -> Span {
        match self {
            Node::Text(_, span)
            | Node::Space(span)
            | Node::Par(span)
            | Node::Tie(span)
            | Node::Amp(span)
            | Node::Group(_, span) => span.clone(),
            Node::Command(command) => command.span.clone(),
            Node::Environment(environment) => environment.span.clone(),
            Node::Math(math) => math.span.clone(),
        }
    }
}

/// A command such as `\section*{Intro}`, with the arguments its
/// signature in [`COMMANDS`] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Command<'a> {
    /// The name without the backslash.
    pub name: &'a str,
    pub star: bool,
    pub args: Vec<Option<Arg<'a>>>,
    pub span: Span,
}

/// An environment, `\begin{name} ... \end{name}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment<'a> {
    /// The name, with any trailing `*`.
    pub name: &'a str,
    pub args: Vec<Option<Arg<'a>>>,
    pub body: Body<'a>,
    pub span: Span,
}

/// What an environment holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Body<'a> {
    Nodes(Vec<Node<'a>>),
    Math(Math<'a>),
}

/// A formula: inline `$...$` or `\(...\)`, or display `\[...\]` and
/// the math environments.
#[derive(Clone, Debug, PartialEq)]
pub struct Math<'a> {
    pub display: bool,
    /// The formula, with each `\label{...}` in it blanked to spaces.
    //
    // blanking keeps every byte where it was, so an error at an offset
    // into the formula maps back to `formula_start + offset`
    pub formula: String,
    pub formula_start: usize,
    pub labels: Vec<Label<'a>>,
    pub span: Span,
}

/// A `\label{name}` inside a formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Label<'a> {
    pub name: &'a str,
    pub span: Span,
}

/// An argument to a command or an environment.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg<'a> {
    Nodes(Vec<Node<'a>>, Span),
    Raw(&'a str, Span),
}

impl<'a> Arg<'a> {
    pub fn span(&self) -> Span {
        match self {
            Arg::Nodes(_, span) | Arg::Raw(_, span) => span.clone(),
        }
    }

    /// The argument's text, for an argument read raw.
    pub fn raw(&self) -> &'a str {
        match self {
            Arg::Raw(text, _) => text,
            Arg::Nodes(..) => "",
        }
    }
}

/// How a command or an environment reads one argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// `[...]`, parsed as text.
    Optional,
    /// `[...]`, kept as written.
    OptionalRaw,
    /// `(...)`, kept as written.
    OptionalParenRaw,
    /// `{...}`, parsed as text.
    Required,
    /// `{...}`, kept as written.
    RequiredRaw,
}

/// A command falx reads.
pub struct Signature {
    pub name: &'static str,
    pub params: &'static [Param],
    pub star: bool,
    /// The package a LaTeX document must load to use the command.
    pub package: Option<&'static str>,
}

const fn sig(
    name: &'static str,
    params: &'static [Param],
    star: bool,
    package: Option<&'static str>,
) -> Signature {
    Signature {
        name,
        params,
        star,
        package,
    }
}

use Param::{Optional, OptionalParenRaw, OptionalRaw, Required, RequiredRaw};

/// Every command falx reads. Any other is an error.
pub const COMMANDS: &[Signature] = &[
    sig("documentclass", &[OptionalRaw, RequiredRaw], false, None),
    sig("usepackage", &[OptionalRaw, RequiredRaw], false, None),
    sig("title", &[Required], false, None),
    sig("author", &[Required], false, None),
    sig("date", &[Required], false, None),
    sig("and", &[], false, None),
    sig("maketitle", &[], false, None),
    sig("section", &[Optional, Required], true, None),
    sig("subsection", &[Optional, Required], true, None),
    sig("subsubsection", &[Optional, Required], true, None),
    sig("label", &[RequiredRaw], false, None),
    sig(
        "cite",
        &[OptionalRaw, OptionalRaw, RequiredRaw],
        false,
        None,
    ),
    sig(
        "citep",
        &[OptionalRaw, OptionalRaw, RequiredRaw],
        false,
        Some("natbib"),
    ),
    sig(
        "citet",
        &[OptionalRaw, OptionalRaw, RequiredRaw],
        false,
        Some("natbib"),
    ),
    sig("bibliographystyle", &[RequiredRaw], false, None),
    sig("bibliography", &[RequiredRaw], false, None),
    sig("ref", &[RequiredRaw], false, None),
    sig("eqref", &[RequiredRaw], false, Some("amsmath")),
    sig("ensuremath", &[RequiredRaw], false, None),
    sig("emph", &[Required], false, None),
    sig("textbf", &[Required], false, None),
    sig("textit", &[Required], false, None),
    sig("texttt", &[Required], false, None),
    sig("textrm", &[Required], false, None),
    sig("url", &[RequiredRaw], false, Some("url")),
    sig(
        "textcolor",
        &[OptionalRaw, RequiredRaw, Required],
        false,
        Some("xcolor"),
    ),
    sig("color", &[OptionalRaw, RequiredRaw], false, Some("xcolor")),
    sig(
        "definecolor",
        &[RequiredRaw, RequiredRaw, RequiredRaw],
        false,
        Some("xcolor"),
    ),
    sig(
        "includegraphics",
        &[OptionalRaw, RequiredRaw],
        false,
        Some("graphicx"),
    ),
    sig("caption", &[Optional, Required], false, None),
    sig("hline", &[], false, None),
    sig("toprule", &[], false, Some("booktabs")),
    sig("midrule", &[], false, Some("booktabs")),
    sig("bottomrule", &[], false, Some("booktabs")),
    sig(
        "cmidrule",
        &[OptionalParenRaw, RequiredRaw],
        false,
        Some("booktabs"),
    ),
    sig(
        "multicolumn",
        &[RequiredRaw, RequiredRaw, Required],
        false,
        None,
    ),
    sig("centering", &[], false, None),
    sig("item", &[Optional], false, None),
    sig("noindent", &[], false, None),
    sig("par", &[], false, None),
    sig("newpage", &[], false, None),
    sig("clearpage", &[], false, None),
    sig("hfill", &[], false, None),
    sig("hspace", &[RequiredRaw], false, None),
    sig("quad", &[], false, None),
    sig("qquad", &[], false, None),
    sig("ldots", &[], false, None),
    sig("dots", &[], false, None),
    sig("LaTeX", &[], false, None),
    sig("TeX", &[], false, None),
    sig("today", &[], false, None),
    sig("textbackslash", &[], false, None),
    sig("textasciitilde", &[], false, None),
    sig("textasciicircum", &[], false, None),
    sig("textless", &[], false, None),
    sig("textgreater", &[], false, None),
    sig("textbar", &[], false, None),
    sig("\\", &[OptionalRaw], true, None),
    sig(" ", &[], false, None),
    sig(",", &[], false, None),
    sig("%", &[], false, None),
    sig("&", &[], false, None),
    sig("#", &[], false, None),
    sig("_", &[], false, None),
    sig("$", &[], false, None),
    sig("{", &[], false, None),
    sig("}", &[], false, None),
];

/// What an environment's body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Text,
    Math,
}

/// An environment falx reads.
pub struct EnvironmentSignature {
    pub name: &'static str,
    pub params: &'static [Param],
    pub content: Content,
    pub package: Option<&'static str>,
}

const fn env(
    name: &'static str,
    params: &'static [Param],
    content: Content,
    package: Option<&'static str>,
) -> EnvironmentSignature {
    EnvironmentSignature {
        name,
        params,
        content,
        package,
    }
}

/// Every environment falx reads. Any other is an error.
pub const ENVIRONMENTS: &[EnvironmentSignature] = &[
    env("document", &[], Content::Text, None),
    env("abstract", &[], Content::Text, None),
    env("figure", &[OptionalRaw], Content::Text, None),
    env("minipage", &[OptionalRaw, RequiredRaw], Content::Text, None),
    env(
        "subfigure",
        &[OptionalRaw, RequiredRaw],
        Content::Text,
        Some("subcaption"),
    ),
    env("table", &[OptionalRaw], Content::Text, None),
    env("tabular", &[OptionalRaw, RequiredRaw], Content::Text, None),
    env("center", &[], Content::Text, None),
    env("quote", &[], Content::Text, None),
    env("itemize", &[], Content::Text, None),
    env("enumerate", &[], Content::Text, None),
    env("equation", &[], Content::Math, None),
    env("equation*", &[], Content::Math, Some("amsmath")),
    env("displaymath", &[], Content::Math, None),
    env("align", &[], Content::Math, Some("amsmath")),
    env("align*", &[], Content::Math, Some("amsmath")),
    env("gather", &[], Content::Math, Some("amsmath")),
    env("gather*", &[], Content::Math, Some("amsmath")),
];

pub fn command(name: &str) -> Option<&'static Signature> {
    COMMANDS.iter().find(|s| s.name == name)
}

pub fn environment(name: &str) -> Option<&'static EnvironmentSignature> {
    ENVIRONMENTS.iter().find(|s| s.name == name)
}

/// Read a whole source file into its top-level nodes.
pub fn parse(source: &str) -> Result<Vec<Node<'_>>, Error> {
    let mut parser = Parser { source, at: 0 };
    let nodes = parser.nodes(Stop::End)?;
    Ok(nodes)
}

#[derive(Clone, Copy, PartialEq)]
enum Stop<'s> {
    End,
    Brace,
    Bracket,
    Environment(&'s str),
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.source[self.at..].chars().next()
    }

    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn nodes(&mut self, stop: Stop<'_>) -> Result<Vec<Node<'a>>, Error> {
        let open = self.at;
        let mut nodes = Vec::new();
        loop {
            let start = self.at;
            let Some(c) = self.peek() else {
                return match stop {
                    Stop::End => Ok(nodes),
                    Stop::Brace => Err(Error::new("this `{` is never closed", open - 1..open)),
                    Stop::Bracket => Err(Error::new("this `[` is never closed", open - 1..open)),
                    Stop::Environment(name) => Err(Error::new(
                        format!("`\\begin{{{name}}}` has no `\\end{{{name}}}`"),
                        open..open,
                    )),
                };
            };
            match c {
                '}' if stop == Stop::Brace => {
                    self.at += 1;
                    return Ok(nodes);
                }
                '}' => return Err(Error::new("this `}` closes nothing", start..start + 1)),
                ']' if stop == Stop::Bracket => {
                    self.at += 1;
                    return Ok(nodes);
                }
                '{' => {
                    self.at += 1;
                    let inner = self.nodes(Stop::Brace)?;
                    nodes.push(Node::Group(inner, start..self.at));
                }
                '%' => self.comment(),
                c if c.is_whitespace() => {
                    let par = self.whitespace();
                    let span = start..self.at;
                    nodes.push(if par {
                        Node::Par(span)
                    } else {
                        Node::Space(span)
                    });
                }
                '~' => {
                    self.at += 1;
                    nodes.push(Node::Tie(start..self.at));
                }
                '$' => nodes.push(Node::Math(self.dollar_math()?)),
                '&' if matches!(stop, Stop::Environment("tabular")) => {
                    self.at += 1;
                    nodes.push(Node::Amp(start..self.at));
                }
                '&' => {
                    return Err(Error::new(
                        "`&` is only for tables and alignments; write `\\&` for an ampersand",
                        start..start + 1,
                    ));
                }
                '#' => {
                    return Err(Error::new(
                        "`#` is only for macro parameters; write `\\#`",
                        start..start + 1,
                    ));
                }
                '^' | '_' => {
                    return Err(Error::new(
                        format!("`{c}` is only allowed in math; write `$x{c}2$`"),
                        start..start + 1,
                    ));
                }
                '\\' => {
                    if let Some(node) = self.backslash(stop)? {
                        nodes.push(node);
                    } else {
                        return Ok(nodes);
                    }
                }
                c if !sets_in_text(c) => return Err(untypeable(c, start)),
                _ => {
                    let len = self
                        .rest()
                        .find(|c: char| {
                            matches!(
                                c,
                                '\\' | '{' | '}' | '%' | '~' | '$' | '&' | '#' | '^' | '_'
                            ) || c.is_whitespace()
                                || (c == ']' && stop == Stop::Bracket)
                                || !sets_in_text(c)
                        })
                        .unwrap_or(self.rest().len())
                        .max(c.len_utf8());
                    self.at += len;
                    nodes.push(Node::Text(&self.source[start..self.at], start..self.at));
                }
            }
        }
    }

    // a comment runs to the end of its line and takes the line break
    // and the next line's indent with it, as TeX does
    fn comment(&mut self) {
        match self.rest().find('\n') {
            Some(i) => {
                self.at += i + 1;
                let indent = self.rest().len() - self.rest().trim_start_matches([' ', '\t']).len();
                self.at += indent;
            }
            None => self.at = self.source.len(),
        }
    }

    // whitespace up to the next non-space, true when it holds a blank line
    fn whitespace(&mut self) -> bool {
        let mut newlines = 0;
        while let Some(c) = self.peek() {
            if c == '%' {
                self.comment();
                continue;
            }
            if !c.is_whitespace() {
                break;
            }
            if c == '\n' {
                newlines += 1;
            }
            self.at += c.len_utf8();
        }
        newlines >= 2
    }

    // spaces before an argument: any amount, but not a blank line
    fn skip_spaces(&mut self) {
        let mut newline = false;
        while let Some(c) = self.peek() {
            if c == '\n' {
                if newline {
                    return;
                }
                newline = true;
            } else if !c.is_whitespace() {
                return;
            }
            self.at += c.len_utf8();
        }
    }

    // the node a backslash starts, or None at the `\end` that closes
    // the environment being read
    fn backslash(&mut self, stop: Stop<'_>) -> Result<Option<Node<'a>>, Error> {
        let start = self.at;
        self.at += 1;
        let letters = self.rest().len()
            - self
                .rest()
                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                .len();
        let name = if letters > 0 {
            let name = &self.source[self.at..self.at + letters];
            self.at += letters;
            name
        } else {
            let Some(c) = self.peek() else {
                return Err(Error::new("a `\\` at the end of the file", start..self.at));
            };
            let name = &self.source[self.at..self.at + c.len_utf8()];
            self.at += c.len_utf8();
            name
        };
        match name {
            "begin" => return self.environment(start).map(Some),
            "end" => return self.end(start, stop).map(|()| None),
            "(" => {
                return self
                    .delimited_math(start, "\\)", false)
                    .map(|m| Some(Node::Math(m)));
            }
            "[" => {
                return self
                    .delimited_math(start, "\\]", true)
                    .map(|m| Some(Node::Math(m)));
            }
            ")" | "]" => {
                return Err(Error::new(
                    format!("`\\{name}` closes no formula"),
                    start..self.at,
                ));
            }
            _ => {}
        }
        let Some(signature) = command(name) else {
            return Err(Error::new(
                format!("falx does not know `\\{name}`"),
                start..self.at,
            ));
        };
        if letters > 0 {
            self.skip_spaces();
        }
        let star = signature.star && self.peek() == Some('*');
        if star {
            self.at += 1;
        }
        let args = self.args(signature.params, &format!("\\{name}"))?;
        Ok(Some(Node::Command(Command {
            name,
            star,
            args,
            span: start..self.at,
        })))
    }

    fn args(&mut self, params: &[Param], owner: &str) -> Result<Vec<Option<Arg<'a>>>, Error> {
        let mut args = Vec::with_capacity(params.len());
        for &param in params {
            let before = self.at;
            self.skip_spaces();
            let open = match param {
                OptionalParenRaw => '(',
                Optional | OptionalRaw => '[',
                Required | RequiredRaw => '{',
            };
            if self.peek() != Some(open) {
                if open != '{' {
                    self.at = before;
                    args.push(None);
                    continue;
                }
                return Err(Error::new(
                    format!("`{owner}` takes an argument in `{{...}}` here"),
                    self.at..self.at,
                ));
            }
            let start = self.at;
            self.at += 1;
            let arg = match param {
                Optional => Arg::Nodes(self.nodes(Stop::Bracket)?, start..self.at),
                Required => Arg::Nodes(self.nodes(Stop::Brace)?, start..self.at),
                OptionalRaw | OptionalParenRaw | RequiredRaw => {
                    let text = self.raw(open)?;
                    Arg::Raw(text, start..self.at)
                }
            };
            args.push(Some(arg));
        }
        Ok(args)
    }

    // the text up to the bracket or brace that closes `open`, with
    // braces inside balanced
    fn raw(&mut self, open: char) -> Result<&'a str, Error> {
        let start = self.at;
        let close = match open {
            '[' => ']',
            '(' => ')',
            _ => '}',
        };
        let mut depth = 0usize;
        let mut chars = self.rest().char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                c if c == close && depth == 0 => {
                    self.at = start + i + 1;
                    return Ok(&self.source[start..start + i]);
                }
                _ => {}
            }
        }
        Err(Error::new(
            format!("this `{open}` is never closed"),
            start - 1..start,
        ))
    }

    fn environment_name(&mut self, start: usize) -> Result<&'a str, Error> {
        self.skip_spaces();
        if self.peek() != Some('{') {
            return Err(Error::new(
                "an environment name in `{...}` goes here",
                start..self.at,
            ));
        }
        self.at += 1;
        Ok(self.raw('{')?.trim())
    }

    fn environment(&mut self, start: usize) -> Result<Node<'a>, Error> {
        let name = self.environment_name(start)?;
        let Some(signature) = environment(name) else {
            return Err(Error::new(
                format!("falx does not know the environment `{name}`"),
                start..self.at,
            ));
        };
        let args = self.args(signature.params, &format!("\\begin{{{name}}}"))?;
        let body = match signature.content {
            Content::Text => Body::Nodes(self.nodes(Stop::Environment(name))?),
            Content::Math => {
                let end = format!("\\end{{{name}}}");
                Body::Math(self.delimited_math(start, &end, true)?)
            }
        };
        Ok(Node::Environment(Environment {
            name,
            args,
            body,
            span: start..self.at,
        }))
    }

    fn end(&mut self, start: usize, stop: Stop<'_>) -> Result<(), Error> {
        let name = self.environment_name(start)?;
        match stop {
            Stop::Environment(open) if open == name => Ok(()),
            Stop::Environment(open) => Err(Error::new(
                format!("`\\end{{{name}}}` closes `\\begin{{{open}}}`"),
                start..self.at,
            )),
            _ => Err(Error::new(
                format!("`\\end{{{name}}}` has no `\\begin{{{name}}}`"),
                start..self.at,
            )),
        }
    }

    fn dollar_math(&mut self) -> Result<Math<'a>, Error> {
        let start = self.at;
        self.at += 1;
        if self.peek() == Some('$') {
            return Err(Error::new(
                "`$$` is plain TeX; write display math as `\\[ ... \\]`",
                start..start + 2,
            ));
        }
        self.delimited_math(start, "$", false)
    }

    // a formula from here to `close`, which a backslash cannot escape
    // except as `\$`
    fn delimited_math(
        &mut self,
        start: usize,
        close: &str,
        display: bool,
    ) -> Result<Math<'a>, Error> {
        let formula_start = self.at;
        let rest = self.rest();
        let mut i = 0;
        let end = loop {
            if rest[i..].starts_with(close) {
                break i;
            }
            match rest[i..].chars().next() {
                None => {
                    return Err(Error::new(
                        format!("this formula has no closing `{close}`"),
                        start..formula_start,
                    ));
                }
                Some('\\') if close == "$" && rest[i..].starts_with("\\$") => i += 2,
                Some('\\') if rest[i..].starts_with("\\\\") => i += 2,
                Some(c) if !c.is_ascii() => {
                    let at = formula_start + i;
                    let message = crate::math::typed_message(c);
                    return Err(Error::new(message, at..at + c.len_utf8()));
                }
                Some(c) => i += c.len_utf8(),
            }
        };
        if close == "$" && rest[..end].contains("\n\n") {
            return Err(Error::new(
                "this formula runs into a blank line",
                start..start + 1,
            ));
        }
        self.at = formula_start + end + close.len();
        let (formula, labels) = take_labels(
            &self.source[formula_start..formula_start + end],
            formula_start,
        )?;
        Ok(Math {
            display,
            formula,
            formula_start,
            labels,
            span: start..self.at,
        })
    }
}

/// Whether pdflatex sets the typed character `c` in text.
fn sets_in_text(c: char) -> bool {
    // the characters that pdflatex reads without an error or a missing
    // glyph, with utf8 input and the OT1 and TS1 encodings it loads by
    // default: each code point TeX Live 2026 declares in a .dfu file,
    // compiled in an article alone and with every package falx accepts
    c.is_ascii()
        || matches!(
            c,
            '\u{a0}'..='ª'
                | '\u{ac}'..='º'
                | '¼'..='Ï'
                | 'Ñ'..='Ý'
                | 'ß'..='ï'
                | 'ñ'..='ý'
                | 'ÿ'..='ă'
                | 'Ć'..='ď'
                | 'Ē'..='ė'
                | 'Ě'..='ĥ'
                | 'Ĩ'..='ĭ'
                | 'İ'..='ķ'
                | 'Ĺ'..='ľ'
                | 'Ł'..='ň'
                | 'Ō'..='ť'
                | 'Ũ'..='ű'
                | 'Ŵ'..='ž'
                | 'ƒ'
                | 'Ǆ'..='ǔ'
                | 'Ǣ'..='ǣ'
                | 'Ǧ'..='ǩ'
                | 'ǰ'
                | 'Ǵ'..='ǵ'
                | 'Ș'..='ț'
                | 'Ȳ'..='ȳ'
                | 'ȷ'
                | 'ˆ'..='ˇ'
                | '˘'..='˙'
                | '˜'..='˝'
                | '฿'
                | 'Ḃ'..='ḃ'
                | 'ḍ'
                | 'Ḟ'..='ḡ'
                | 'ḥ'
                | 'Ḱ'..='ḱ'
                | 'ḷ'
                | 'ṃ'
                | 'ṅ'
                | 'ṇ'
                | 'ṛ'
                | 'ṣ'
                | 'ṭ'
                | 'Ẏ'..='ẑ'
                | 'ẞ'
                | 'Ỳ'..='ỳ'
                | '\u{200c}'
                | '‐'..='‖'
                | '‘'..='’'
                | '“'..='”'
                | '†'..='•'
                | '…'
                | '‰'..='‱'
                | '※'
                | '‽'
                | '⁄'
                | '⁎'
                | '⁒'
                | '₡'
                | '₤'
                | '₦'
                | '₩'
                | '₫'..='€'
                | '₱'
                | '℃'
                | '№'..='℗'
                | '℞'
                | '℠'
                | '™'
                | '\u{2126}'..='℧'
                | '℮'
                | '←'..='↓'
                | '\u{2329}'..='\u{232a}'
                | '␢'..='␣'
                | '◦'
                | '◯'
                | '♪'
                | '⟨'..='⟩'
                | '\u{3008}'..='\u{3009}'
                | 'ﬀ'..='ﬆ'
                | '\u{feff}'
        )
}

/// The error for a typed character that pdflatex cannot set in text,
/// which starts at byte `at`.
fn untypeable(c: char, at: usize) -> Error {
    let span = at..at + c.len_utf8();
    match crate::math::command_for(c) {
        Some(name) => Error::new(
            format!("pdflatex cannot set a typed `{c}`; write `$\\{name}$`"),
            span,
        ),
        None => Error::new(format!("pdflatex cannot set a typed `{c}`"), span),
    }
}

fn take_labels(formula: &str, offset: usize) -> Result<(String, Vec<Label<'_>>), Error> {
    let mut blanked = formula.to_string();
    let mut labels = Vec::new();
    let mut from = 0;
    while let Some(i) = formula[from..].find("\\label") {
        let start = from + i;
        let after = &formula[start + "\\label".len()..];
        let open = after.len() - after.trim_start().len();
        let Some(rest) = after[open..].strip_prefix('{') else {
            return Err(Error::new(
                "`\\label` takes a name in `{...}`",
                offset + start..offset + start + 6,
            ));
        };
        let Some(len) = rest.find('}') else {
            return Err(Error::new(
                "this `{` is never closed",
                offset + start..offset + start + 6,
            ));
        };
        let end = start + "\\label".len() + open + 1 + len + 1;
        let name_start = start + "\\label".len() + open + 1;
        labels.push(Label {
            name: &formula[name_start..name_start + len],
            span: offset + start..offset + end,
        });
        blanked.replace_range(start..end, &" ".repeat(end - start));
        from = end;
    }
    Ok((blanked, labels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(source: &str) -> Vec<Node<'_>> {
        parse(source).unwrap_or_else(|e| panic!("{}", e.display(source)))
    }

    fn error(source: &str) -> String {
        parse(source).expect_err("an error").display(source)
    }

    #[test]
    fn text_spaces_and_paragraphs() {
        let nodes = parse_ok("one two\nthree\n\n  four");
        let kinds: Vec<_> = nodes
            .iter()
            .map(|n| match n {
                Node::Text(t, _) => t.to_string(),
                Node::Space(_) => " ".into(),
                Node::Par(_) => "¶".into(),
                _ => "?".into(),
            })
            .collect();
        assert_eq!(kinds, ["one", " ", "two", " ", "three", "¶", "four"]);
    }

    #[test]
    fn comments_take_the_line_break() {
        let nodes = parse_ok("ab% note\n   cd");
        assert!(matches!(
            &nodes[..],
            [Node::Text("ab", _), Node::Text("cd", _)]
        ));
    }

    #[test]
    fn command_with_optional_and_star() {
        let nodes = parse_ok("\\section*[Short]{Long title}");
        let Node::Command(c) = &nodes[0] else {
            panic!()
        };
        assert_eq!(c.name, "section");
        assert!(c.star);
        assert!(matches!(&c.args[0], Some(Arg::Nodes(..))));
        assert!(matches!(&c.args[1], Some(Arg::Nodes(..))));
    }

    #[test]
    fn missing_optional_is_none() {
        let nodes = parse_ok("\\section{A}");
        let Node::Command(c) = &nodes[0] else {
            panic!()
        };
        assert!(c.args[0].is_none());
    }

    #[test]
    fn raw_arguments_keep_the_text() {
        let nodes = parse_ok("\\includegraphics[width=0.5\\linewidth]{plots/a_b.png}");
        let Node::Command(c) = &nodes[0] else {
            panic!()
        };
        assert_eq!(c.args[0].as_ref().unwrap().raw(), "width=0.5\\linewidth");
        assert_eq!(c.args[1].as_ref().unwrap().raw(), "plots/a_b.png");
    }

    #[test]
    fn environments_nest() {
        let nodes =
            parse_ok("\\begin{itemize}\\item a \\begin{center}b\\end{center}\\end{itemize}");
        let Node::Environment(e) = &nodes[0] else {
            panic!()
        };
        assert_eq!(e.name, "itemize");
        let Body::Nodes(body) = &e.body else { panic!() };
        assert!(
            body.iter()
                .any(|n| matches!(n, Node::Environment(e) if e.name == "center"))
        );
    }

    #[test]
    fn math_forms() {
        let nodes = parse_ok("$a$ \\(b\\) \\[c\\] \\begin{equation}d\\end{equation}");
        let formulas: Vec<_> = nodes
            .iter()
            .filter_map(|n| match n {
                Node::Math(m) => Some((m.formula.clone(), m.display)),
                Node::Environment(Environment {
                    body: Body::Math(m),
                    ..
                }) => Some((m.formula.clone(), m.display)),
                _ => None,
            })
            .collect();
        assert_eq!(
            formulas,
            [
                ("a".into(), false),
                ("b".into(), false),
                ("c".into(), true),
                ("d".into(), true)
            ]
        );
    }

    #[test]
    fn labels_are_blanked_in_place() {
        let source = "\\begin{equation}x \\label{eq:x} = 1\\end{equation}";
        let nodes = parse_ok(source);
        let Node::Environment(Environment {
            body: Body::Math(m),
            ..
        }) = &nodes[0]
        else {
            panic!()
        };
        assert_eq!(m.labels[0].name, "eq:x");
        assert_eq!(m.formula.len(), "x \\label{eq:x} = 1".len());
        assert_eq!(m.formula.trim_start_matches('x').trim_start(), "= 1");
        assert_eq!(
            &source[m.formula_start + m.formula.find('=').unwrap()..][..1],
            "="
        );
    }

    #[test]
    fn align_keeps_its_rows_and_blanks_its_labels() {
        let source =
            "\\begin{align*}a &= b \\label{x} \\\\ c \\begin{cases}d\\end{cases}\\end{align*}";
        let nodes = parse_ok(source);
        let Node::Environment(Environment {
            name,
            body: Body::Math(m),
            ..
        }) = &nodes[0]
        else {
            panic!()
        };
        assert_eq!(*name, "align*");
        assert!(m.display);
        assert_eq!(m.labels[0].name, "x");
        assert_eq!(m.formula.matches("\\\\").count(), 1);
        assert!(m.formula.contains("\\begin{cases}d\\end{cases}"));
    }

    #[test]
    fn escaped_dollar_inside_math() {
        let nodes = parse_ok("$a\\$b$");
        let Node::Math(m) = &nodes[0] else { panic!() };
        assert_eq!(m.formula, "a\\$b");
    }

    #[test]
    fn control_symbols() {
        let nodes = parse_ok("50\\% \\& \\\\ next");
        let names: Vec<_> = nodes
            .iter()
            .filter_map(|n| match n {
                Node::Command(c) => Some(c.name),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["%", "&", "\\"]);
    }

    #[test]
    fn errors_name_a_line_and_column() {
        assert_eq!(error("ok\n\\foo{x}"), "2:1: falx does not know `\\foo`");
        assert_eq!(
            error("a & b"),
            "1:3: `&` is only for tables and alignments; write `\\&` for an ampersand"
        );
        assert_eq!(
            error("x^2"),
            "1:2: `^` is only allowed in math; write `$x^2$`"
        );
        assert_eq!(
            error("$$x$$"),
            "1:1: `$$` is plain TeX; write display math as `\\[ ... \\]`"
        );
        assert_eq!(error("{a"), "1:1: this `{` is never closed");
        assert_eq!(error("a}"), "1:2: this `}` closes nothing");
        assert_eq!(
            error("\\begin{center}x\\end{quote}"),
            "1:16: `\\end{quote}` closes `\\begin{center}`"
        );
        assert_eq!(
            error("\\begin{tikzpicture}"),
            "1:1: falx does not know the environment `tikzpicture`"
        );
        assert_eq!(
            error("\\emph x"),
            "1:7: `\\emph` takes an argument in `{...}` here"
        );
        assert_eq!(error("$x"), "1:1: this formula has no closing `$`");
    }

    #[test]
    fn a_typed_greek_letter_in_text_is_an_error_that_names_its_command() {
        assert_eq!(
            error("caf\u{e9}\nab \u{3b1}\u{3b2}"),
            "2:4: pdflatex cannot set a typed `\u{3b1}`; write `$\\alpha$`"
        );
    }

    #[test]
    fn a_typed_character_with_no_command_in_text_is_an_error() {
        assert_eq!(
            error("x\u{4e2d}"),
            "1:2: pdflatex cannot set a typed `\u{4e2d}`"
        );
    }

    #[test]
    fn accented_latin_letters_and_typed_punctuation_in_text_are_read() {
        let text = "na\u{ef}ve caf\u{e9} \u{201c}\u{141}\u{f3}d\u{17a}\u{201d}\u{2014}\u{2192}";
        let nodes = parse_ok(text);
        let words: Vec<&str> = nodes
            .iter()
            .filter_map(|n| match n {
                Node::Text(t, _) => Some(*t),
                _ => None,
            })
            .collect();
        assert_eq!(words.concat(), text.replace(' ', ""));
    }

    #[test]
    fn ampersands_separate_cells_only_in_a_tabular() {
        let nodes = parse_ok("\\begin{tabular}{ll}a & b \\\\ c & d\\end{tabular}");
        let Node::Environment(e) = &nodes[0] else {
            panic!()
        };
        assert_eq!(e.args[1].as_ref().unwrap().raw(), "ll");
        let Body::Nodes(body) = &e.body else { panic!() };
        let amps = body.iter().filter(|n| matches!(n, Node::Amp(_))).count();
        assert_eq!(amps, 2);
        assert_eq!(
            error("\\begin{center}a & b\\end{center}"),
            "1:17: `&` is only for tables and alignments; write `\\&` for an ampersand"
        );
        assert_eq!(
            error("\\begin{tabular}{l}{a & b}\\end{tabular}"),
            "1:22: `&` is only for tables and alignments; write `\\&` for an ampersand"
        );
    }

    #[test]
    fn table_commands_read_their_arguments() {
        let nodes =
            parse_ok("\\cmidrule(lr){2-3}\\cmidrule{1-1}\\multicolumn{2}{c}{x \\textbf{y}}");
        let Node::Command(first) = &nodes[0] else {
            panic!()
        };
        assert_eq!(first.args[0].as_ref().unwrap().raw(), "lr");
        assert_eq!(first.args[1].as_ref().unwrap().raw(), "2-3");
        let Node::Command(second) = &nodes[1] else {
            panic!()
        };
        assert!(second.args[0].is_none());
        let Node::Command(multi) = &nodes[2] else {
            panic!()
        };
        assert_eq!(multi.args[0].as_ref().unwrap().raw(), "2");
        assert_eq!(multi.args[1].as_ref().unwrap().raw(), "c");
        assert!(matches!(&multi.args[2], Some(Arg::Nodes(..))));
    }

    #[test]
    fn a_column_spec_keeps_its_braces() {
        let nodes = parse_ok("\\begin{tabular}{@{}lp{3cm}@{}}a\\end{tabular}");
        let Node::Environment(e) = &nodes[0] else {
            panic!()
        };
        assert_eq!(e.args[1].as_ref().unwrap().raw(), "@{}lp{3cm}@{}");
    }

    #[test]
    fn line_column_counts_characters() {
        assert_eq!(line_column("é\nαβx", 7), (2, 3));
    }
}
