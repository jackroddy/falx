//! The source language: a LaTeX inspired syntax, read into a tree of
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
    /// The use of a constant that read `span`, when `span` is in the
    /// constant's value.
    pub used: Option<Span>,
}

impl Error {
    pub fn new(message: impl Into<String>, span: Span) -> Error {
        Error {
            message: message.into(),
            span,
            used: None,
        }
    }

    /// The error as `line:column: message`, counting both from 1, with
    /// the line and column of the use that read it when it is in a
    /// constant's value.
    pub fn display(&self, source: &str) -> String {
        let (line, column) = line_column(source, self.span.start);
        match &self.used {
            Some(used) => {
                let (at_line, at_column) = line_column(source, used.start);
                format!(
                    "{line}:{column}: {} (in the constant used at {at_line}:{at_column})",
                    self.message
                )
            }
            None => format!("{line}:{column}: {}", self.message),
        }
    }

    /// The error found reading the value of a constant that starts at
    /// byte `start`, for the use at `used`.
    pub(crate) fn in_value(mut self, start: usize, used: &Span) -> Error {
        // an error that already names a use is in the value of a
        // constant this value uses, and its span is in the source
        if self.used.is_none() {
            self.span = start + self.span.start..start + self.span.end;
        }
        self.used = Some(used.clone());
        self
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

/// A constant a source defines with `const` or `\newcommand`.
#[derive(Clone, Debug, PartialEq)]
pub struct Constant {
    /// The name without the backslash.
    pub name: String,
    /// The source text of the value, read where the constant is used.
    pub value: String,
    /// The byte the value starts at in the source.
    //
    // a value keeps the length of the source it came from, since a line
    // break in it reads as one space, so its byte `i` is the source's
    // byte `start + i`
    pub start: usize,
}

/// A source read into its top-level nodes, and the constants it
/// defines in definition order.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree<'a> {
    pub nodes: Vec<Node<'a>>,
    pub constants: Vec<Constant>,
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
    /// A use of a constant, its name without the backslash.
    Constant(&'a str, Span),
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
            | Node::Group(_, span)
            | Node::Constant(_, span) => span.clone(),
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
}

const fn sig(name: &'static str, params: &'static [Param], star: bool) -> Signature {
    Signature { name, params, star }
}

use Param::{Optional, OptionalParenRaw, OptionalRaw, Required, RequiredRaw};

/// Every command falx reads. Any other is an error.
pub const COMMANDS: &[Signature] = &[
    sig("documentclass", &[OptionalRaw, RequiredRaw], false),
    sig("usepackage", &[OptionalRaw, RequiredRaw], false),
    sig(
        "DeclareUnicodeCharacter",
        &[RequiredRaw, RequiredRaw],
        false,
    ),
    sig("title", &[Required], false),
    sig("author", &[Required], false),
    sig("date", &[Required], false),
    sig("and", &[], false),
    sig("maketitle", &[], false),
    sig("section", &[Optional, Required], true),
    sig("subsection", &[Optional, Required], true),
    sig("subsubsection", &[Optional, Required], true),
    sig("label", &[RequiredRaw], false),
    sig("cite", &[OptionalRaw, OptionalRaw, RequiredRaw], false),
    sig("citep", &[OptionalRaw, OptionalRaw, RequiredRaw], false),
    sig("citet", &[OptionalRaw, OptionalRaw, RequiredRaw], false),
    sig("bibliographystyle", &[RequiredRaw], false),
    sig("bibliography", &[RequiredRaw], false),
    sig("ref", &[RequiredRaw], false),
    sig("eqref", &[RequiredRaw], false),
    sig("ensuremath", &[RequiredRaw], false),
    sig("emph", &[Required], false),
    sig("textbf", &[Required], false),
    sig("textit", &[Required], false),
    sig("texttt", &[Required], false),
    sig("textrm", &[Required], false),
    sig("url", &[RequiredRaw], false),
    sig("textcolor", &[OptionalRaw, RequiredRaw, Required], false),
    sig("color", &[OptionalRaw, RequiredRaw], false),
    sig(
        "definecolor",
        &[RequiredRaw, RequiredRaw, RequiredRaw],
        false,
    ),
    sig("includegraphics", &[OptionalRaw, RequiredRaw], false),
    sig("caption", &[Optional, Required], false),
    sig("hline", &[], false),
    sig("toprule", &[], false),
    sig("midrule", &[], false),
    sig("bottomrule", &[], false),
    sig("cmidrule", &[OptionalParenRaw, RequiredRaw], false),
    sig("multicolumn", &[RequiredRaw, RequiredRaw, Required], false),
    sig("centering", &[], false),
    sig("item", &[Optional], false),
    sig("noindent", &[], false),
    sig("par", &[], false),
    sig("newpage", &[], false),
    sig("clearpage", &[], false),
    sig("onecolumn", &[], false),
    sig("twocolumn", &[Optional], false),
    sig("hfill", &[], false),
    sig("hspace", &[RequiredRaw], false),
    sig("quad", &[], false),
    sig("qquad", &[], false),
    sig("ldots", &[], false),
    sig("dots", &[], false),
    sig("LaTeX", &[], false),
    sig("TeX", &[], false),
    sig("today", &[], false),
    sig("textbackslash", &[], false),
    sig("textasciitilde", &[], false),
    sig("textasciicircum", &[], false),
    sig("textless", &[], false),
    sig("textgreater", &[], false),
    sig("textbar", &[], false),
    sig("\\", &[OptionalRaw], true),
    sig(" ", &[], false),
    sig(",", &[], false),
    sig("%", &[], false),
    sig("&", &[], false),
    sig("#", &[], false),
    sig("_", &[], false),
    sig("$", &[], false),
    sig("{", &[], false),
    sig("}", &[], false),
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
}

const fn env(
    name: &'static str,
    params: &'static [Param],
    content: Content,
) -> EnvironmentSignature {
    EnvironmentSignature {
        name,
        params,
        content,
    }
}

/// Every environment falx reads. Any other is an error.
pub const ENVIRONMENTS: &[EnvironmentSignature] = &[
    env("document", &[], Content::Text),
    env("abstract", &[], Content::Text),
    env("figure", &[OptionalRaw], Content::Text),
    env("figure*", &[OptionalRaw], Content::Text),
    env("minipage", &[OptionalRaw, RequiredRaw], Content::Text),
    env("subfigure", &[OptionalRaw, RequiredRaw], Content::Text),
    env("table", &[OptionalRaw], Content::Text),
    env("table*", &[OptionalRaw], Content::Text),
    env("tabular", &[OptionalRaw, RequiredRaw], Content::Text),
    env("center", &[], Content::Text),
    env("quote", &[], Content::Text),
    env("itemize", &[], Content::Text),
    env("enumerate", &[], Content::Text),
    env("multicols", &[RequiredRaw, Optional], Content::Text),
    env("equation", &[], Content::Math),
    env("equation*", &[], Content::Math),
    env("displaymath", &[], Content::Math),
    env("align", &[], Content::Math),
    env("align*", &[], Content::Math),
    env("gather", &[], Content::Math),
    env("gather*", &[], Content::Math),
];

/// The commands that keep a source without `\begin{document}` in its
/// preamble, as `doc::build` reads them.
pub const PREAMBLE: &[&str] = &[
    "documentclass",
    "usepackage",
    "bibliographystyle",
    "definecolor",
    "DeclareUnicodeCharacter",
    "title",
    "author",
    "date",
];

pub fn command(name: &str) -> Option<&'static Signature> {
    COMMANDS.iter().find(|s| s.name == name)
}

pub fn environment(name: &str) -> Option<&'static EnvironmentSignature> {
    ENVIRONMENTS.iter().find(|s| s.name == name)
}

/// Read a whole source file into its top-level nodes and the constants
/// its preamble defines.
pub fn parse(source: &str) -> Result<Tree<'_>, Error> {
    let mut parser = Parser {
        source,
        at: 0,
        preamble: true,
        known: &[],
        defined: Vec::new(),
    };
    let nodes = parser.nodes(Stop::End)?;
    Ok(Tree {
        nodes,
        constants: parser.defined,
    })
}

/// Read the value of a constant as text, which may use the `constants`
/// defined before it. Spans are bytes of `value`.
pub fn parse_value<'a>(value: &'a str, constants: &[Constant]) -> Result<Vec<Node<'a>>, Error> {
    let mut parser = Parser {
        source: value,
        at: 0,
        preamble: false,
        known: constants,
        defined: Vec::new(),
    };
    parser.nodes(Stop::End)
}

#[derive(Clone, Copy, PartialEq)]
enum Stop<'s> {
    End,
    Brace,
    Bracket,
    Environment(&'s str),
}

struct Parser<'a, 'c> {
    source: &'a str,
    at: usize,
    /// Whether the top level is still in the preamble, where constants
    /// are defined.
    preamble: bool,
    /// The constants defined before the source being read.
    known: &'c [Constant],
    /// The constants the source defines, in order.
    defined: Vec<Constant>,
}

impl<'a> Parser<'a, '_> {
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
            if stop == Stop::End && self.preamble {
                if nodes.last().is_some_and(|node| !keeps_preamble(node)) {
                    self.preamble = false;
                } else if self.const_line()? {
                    continue;
                } else if self.rest().starts_with("\\newcommand")
                    && !self.rest()["\\newcommand".len()..]
                        .starts_with(|c: char| c.is_ascii_alphabetic())
                {
                    self.newcommand()?;
                    continue;
                }
            }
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
            "newcommand" => {
                return Err(Error::new(
                    "`\\newcommand` belongs before the document's text",
                    start..self.at,
                ));
            }
            _ => {}
        }
        if letters > 0 && self.constant(name) {
            return Ok(Some(Node::Constant(name, start..self.at)));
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

    fn constant(&self, name: &str) -> bool {
        self.known
            .iter()
            .chain(&self.defined)
            .any(|c| c.name == name)
    }

    /// Read a `const name = value` line, when the source is at the start
    /// of one. False when it is not.
    fn const_line(&mut self) -> Result<bool, Error> {
        let line_start = self.source[..self.at].rfind('\n').map_or(0, |i| i + 1);
        if !self.source[line_start..self.at]
            .trim_start_matches([' ', '\t'])
            .is_empty()
        {
            return Ok(false);
        }
        let line = self.rest().split('\n').next().unwrap_or_default();
        let Some(after) = line.strip_prefix("const") else {
            return Ok(false);
        };
        if !after.starts_with([' ', '\t']) {
            return Ok(false);
        }
        let name_at = line.len() - after.trim_start().len();
        let name_len = line[name_at..]
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(line.len() - name_at);
        let Some(value) = line[name_at + name_len..].trim_start().strip_prefix('=') else {
            return Ok(false);
        };
        let at = self.at;
        let name = &line[name_at..name_at + name_len];
        let value_at = line.len() - value.len();
        // a `%` starts a comment here as it does in the rest of the
        // source, and the comment is no part of the value
        let value = &value[..comment_start(value)];
        let lead = value.len() - value.trim_start().len();
        let start = at + value_at + lead;
        let span = at + name_at..at + name_at + name_len;
        self.define(name, span, value.trim(), start)?;
        self.at += line.len();
        Ok(true)
    }

    /// Read a `\newcommand` that defines a constant, from its backslash.
    fn newcommand(&mut self) -> Result<(), Error> {
        self.at += "\\newcommand".len();
        if self.peek() == Some('*') {
            self.at += 1;
        }
        self.skip_spaces();
        let braced = self.peek() == Some('{');
        if braced {
            self.at += 1;
            self.skip_spaces();
        }
        if self.peek() != Some('\\') {
            return Err(Error::new(
                "`\\newcommand` takes the name of a command here",
                self.at..self.at,
            ));
        }
        let name_at = self.at + 1;
        let name_len = self.source[name_at..]
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(self.source.len() - name_at);
        if name_len == 0 {
            return Err(Error::new(
                "a constant's name is letters only",
                self.at..self.at + 1,
            ));
        }
        let name = &self.source[name_at..name_at + name_len];
        self.at = name_at + name_len;
        if braced {
            self.skip_spaces();
            if self.peek() != Some('}') {
                return Err(Error::new(
                    "a constant's name is letters only",
                    name_at - 1..self.at,
                ));
            }
            self.at += 1;
        }
        self.skip_spaces();
        if self.peek() == Some('[') {
            return Err(Error::new(
                "falx reads `\\newcommand` only as a constant, which takes no arguments",
                self.at..self.at + 1,
            ));
        }
        if self.peek() != Some('{') {
            return Err(Error::new(
                "`\\newcommand` takes its value in `{...}` here",
                self.at..self.at,
            ));
        }
        self.at += 1;
        let value_start = self.at;
        let raw = self.raw('{')?;
        if let Some(i) = blank_line(raw) {
            return Err(Error::new(
                "a constant's value cannot hold a blank line",
                value_start + i..value_start + i + 1,
            ));
        }
        // the rest of the source reads `\xspace` as unknown, and a use
        // keeps the space after it without one
        let value = raw.trim_end().strip_suffix("\\xspace").unwrap_or(raw);
        let value = value.replace('\n', " ");
        self.define(name, name_at - 1..name_at + name_len, &value, value_start)
    }

    /// Add the constant `name`, which the definition names at `span`.
    fn define(&mut self, name: &str, span: Span, value: &str, start: usize) -> Result<(), Error> {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(Error::new("a constant's name is letters only", span));
        }
        if known_command(name) {
            return Err(Error::new(
                format!("the constant `\\{name}` would hide falx's command `\\{name}`"),
                span,
            ));
        }
        if self.constant(name) {
            return Err(Error::new(format!("`\\{name}` is already defined"), span));
        }
        check_value(value, start)?;
        self.defined.push(Constant {
            name: name.to_string(),
            value: value.to_string(),
            start,
        });
        Ok(())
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
        // the brace depth inside the argument of `\text` and its kin,
        // 0 outside one
        let mut text_depth = 0usize;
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
                Some('\\') if text_depth > 0 => {
                    i += 1 + rest[i + 1..].chars().next().map_or(0, char::len_utf8);
                }
                Some('\\') => match crate::math::text_argument_start(&rest[i..]) {
                    Some(len) => {
                        text_depth = 1;
                        i += len;
                    }
                    None => i += 1,
                },
                Some('{') if text_depth > 0 => {
                    text_depth += 1;
                    i += 1;
                }
                Some('}') if text_depth > 0 => {
                    text_depth -= 1;
                    i += 1;
                }
                Some(c) if text_depth > 0 && !sets_in_text(c) => {
                    let at = formula_start + i;
                    let message = untypeable_message(c, true);
                    return Err(Error::new(message, at..at + c.len_utf8()));
                }
                Some(c)
                    if text_depth == 0
                        && !c.is_ascii()
                        && crate::math::command_for(c).is_none() =>
                {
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

/// Whether `node`, at the top level, leaves the source in its preamble.
fn keeps_preamble(node: &Node<'_>) -> bool {
    match node {
        Node::Space(_) | Node::Par(_) => true,
        Node::Command(c) => PREAMBLE.contains(&c.name),
        _ => false,
    }
}

/// Whether `\name` is a command falx reads in text or in math.
fn known_command(name: &str) -> bool {
    command(name).is_some()
        || matches!(name, "begin" | "end" | "newcommand")
        || crate::math::knows(name)
}

/// The byte where a `%` comment starts in `text`, or its length.
fn comment_start(text: &str) -> usize {
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '%' => return i,
            _ => {}
        }
    }
    text.len()
}

/// The byte of the line break that starts a blank line in `text`.
fn blank_line(text: &str) -> Option<usize> {
    let mut lines = text.match_indices('\n').map(|(i, _)| i).peekable();
    while let Some(i) = lines.next() {
        if let Some(&next) = lines.peek()
            && text[i + 1..next].trim().is_empty()
        {
            return Some(i);
        }
    }
    None
}

/// Check that a constant's value, which starts at byte `start`, can be
/// written back as the body of a `\newcommand`.
fn check_value(value: &str, start: usize) -> Result<(), Error> {
    let mut opened = Vec::new();
    let mut chars = value.char_indices();
    while let Some((i, c)) = chars.next() {
        let at = start + i;
        match c {
            '\\' if chars.next().is_none() => {
                return Err(Error::new(
                    "a constant's value cannot end in `\\`",
                    at..at + 1,
                ));
            }
            '\\' => {}
            '{' => opened.push(at),
            '}' if opened.pop().is_none() => {
                return Err(Error::new("this `}` closes nothing", at..at + 1));
            }
            '#' => {
                return Err(Error::new(
                    "`#` is only for macro parameters; write `\\#`",
                    at..at + 1,
                ));
            }
            '%' => {
                return Err(Error::new(
                    "falx does not read a comment inside a constant's value",
                    at..at + 1,
                ));
            }
            _ => {}
        }
    }
    match opened.pop() {
        Some(at) => Err(Error::new("this `{` is never closed", at..at + 1)),
        None => Ok(()),
    }
}

/// Whether falx accepts the typed character `c` in text.
pub(crate) fn sets_in_text(c: char) -> bool {
    // the characters that falx's text faces can draw and that pdflatex
    // reads without an error or a missing glyph, with utf8 input and the
    // OT1 and TS1 encodings it loads by default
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
                | '‐'..='—'
                | '‖'
                | '‘'..='’'
                | '“'..='”'
                | '†'..='•'
                | '…'
                | '‰'..='‱'
                | '※'
                | '‽'
                | '⁄'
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
                | '␢'..='␣'
                | '◦'
                | '♪'
                | '\u{3008}'..='\u{3009}'
                | 'ﬀ'..='ﬆ'
                | '\u{feff}'
        )
        // the LaTeX writer declares each Greek letter it writes as
        // its upgreek command with `\DeclareUnicodeCharacter`
        || crate::math::upgreek(c).is_some()
}

/// The error for a typed character that falx does not accept in text,
/// which starts at byte `at`.
pub(crate) fn untypeable(c: char, at: usize) -> Error {
    Error::new(untypeable_message(c, false), at..at + c.len_utf8())
}

/// Why falx does not accept the typed character `c` in text, in a
/// paragraph or, when `in_math`, in the argument of `\text` and its kin.
pub(crate) fn untypeable_message(c: char, in_math: bool) -> String {
    let refused = format!("falx does not accept a typed `{c}` in text");
    match crate::math::command_for(c) {
        Some(name) if in_math => format!("{refused}; write `\\{name}` outside the text"),
        Some(name) => format!("{refused}; write `$\\{name}$`"),
        None => refused,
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
        parse(source)
            .unwrap_or_else(|e| panic!("{}", e.display(source)))
            .nodes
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
    fn a_typed_greek_letter_is_text() {
        assert!(matches!(
            parse_ok("ab \u{3b1}\u{3d1}\u{3a9}")[..],
            [
                Node::Text("ab", _),
                Node::Space(_),
                Node::Text("\u{3b1}\u{3d1}\u{3a9}", _)
            ]
        ));
    }

    #[test]
    fn a_typed_symbol_in_text_is_an_error_that_names_its_command() {
        assert_eq!(
            error("caf\u{e9}\nab \u{2264}"),
            "2:4: falx does not accept a typed `\u{2264}` in text; write `$\\le$`"
        );
    }

    #[test]
    fn a_typed_character_with_no_command_in_text_is_an_error() {
        assert_eq!(
            error("x\u{4e2d}"),
            "1:2: falx does not accept a typed `\u{4e2d}` in text"
        );
    }

    #[test]
    fn characters_the_text_faces_cannot_draw_are_errors() {
        for c in ['\u{2015}', '⁎', '◯', '⟨', '⟩', '\u{2329}', '\u{232a}'] {
            let refused = format!("1:2: falx does not accept a typed `{c}` in text");
            assert!(error(&format!("a{c}")).starts_with(&refused));
        }
        assert_eq!(
            error("a⟨"),
            "1:2: falx does not accept a typed `⟨` in text; write `$\\langle$`"
        );
    }

    #[test]
    fn text_in_math_takes_the_characters_a_paragraph_takes() {
        let nodes = parse_ok("$\\text{caf\u{e9}} + \\textbf{a\u{b7}b\\}\u{2192}} \u{3b1}$");
        let Node::Math(m) = &nodes[0] else { panic!() };
        assert_eq!(
            m.formula,
            "\\text{caf\u{e9}} + \\textbf{a\u{b7}b\\}\u{2192}} \u{3b1}"
        );
        assert_eq!(
            error("$x + \\text{a \u{4e2d}}$"),
            "1:14: falx does not accept a typed `\u{4e2d}` in text"
        );
        assert_eq!(
            error("$\\text {\u{2264}}$"),
            "1:9: falx does not accept a typed `\u{2264}` in text; write `\\le` outside the text"
        );
        let nodes = parse_ok("$\\text{\u{3b1}} \\textbf{\u{3a9}} \u{3b1}$");
        let Node::Math(m) = &nodes[0] else { panic!() };
        assert_eq!(m.formula, "\\text{\u{3b1}} \\textbf{\u{3a9}} \u{3b1}");
        assert_eq!(
            error("$\\mathrm{\u{e9}}$"),
            "1:10: `\u{e9}` is not a character falx knows in math"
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

    fn constants(source: &str) -> Vec<(String, String)> {
        let tree = parse(source).unwrap_or_else(|e| panic!("{}", e.display(source)));
        tree.constants
            .into_iter()
            .map(|c| (c.name, c.value))
            .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn const_lines_in_the_preamble_define_constants() {
        let source = "\\documentclass{article}\nconst tool =  nail gun  \n  const n=3 % a note\n\\title{The \\tool}\nconst R = \\mathbb{R}\nText.\n";
        assert_eq!(
            constants(source),
            pairs(&[("tool", "nail gun"), ("n", "3"), ("R", "\\mathbb{R}")])
        );
        let tree = parse(source).unwrap();
        let start = tree.constants[0].start;
        assert_eq!(&source[start..start + 8], "nail gun");
        assert!(
            !tree
                .nodes
                .iter()
                .any(|n| matches!(n, Node::Text("const", _)))
        );
    }

    #[test]
    fn a_const_line_after_the_preamble_is_text() {
        assert!(constants("Text.\nconst a = b\n").is_empty());
        assert!(constants("\\begin{document}\nconst a = b\n\\end{document}").is_empty());
        assert!(constants("\\usepackage{url} const a = b\n").is_empty());
        // without an `=` the line is the start of the body
        let nodes = parse_ok("const is a keyword\n");
        assert!(matches!(nodes[0], Node::Text("const", _)));
    }

    #[test]
    fn newcommand_defines_a_constant_in_each_form() {
        let source = "\\newcommand{\\a}{x}\n\\newcommand\\b{y}\n\\newcommand*{ \\c }{z}\n\
                      \\newcommand {\\d} {two\n  lines}\n\\newcommand{\\e}{nail\\xspace}\n";
        assert_eq!(
            constants(source),
            pairs(&[
                ("a", "x"),
                ("b", "y"),
                ("c", "z"),
                ("d", "two   lines"),
                ("e", "nail")
            ])
        );
    }

    #[test]
    fn a_use_keeps_the_space_after_it() {
        let nodes = parse_ok("const tool = nail\nthe \\tool works \\tool{}s");
        // the line break that ends the definition is a space
        assert!(matches!(
            &nodes[..],
            [
                Node::Space(_),
                Node::Text("the", _),
                Node::Space(_),
                Node::Constant("tool", _),
                Node::Space(_),
                Node::Text("works", _),
                Node::Space(_),
                Node::Constant("tool", _),
                Node::Group(empty, _),
                Node::Text("s", _),
            ] if empty.is_empty()
        ));
        let Node::Constant(_, span) = &nodes[3] else {
            panic!()
        };
        assert_eq!(span.len(), "\\tool".len());
    }

    #[test]
    fn a_value_reads_the_constants_defined_before_it() {
        let tree = parse("const a = x\nconst b = \\a y\n").unwrap();
        let nodes = parse_value(&tree.constants[1].value, &tree.constants[..1]).unwrap();
        assert!(matches!(nodes[0], Node::Constant("a", _)));
        assert_eq!(
            parse_value("\\b", &tree.constants[..1])
                .unwrap_err()
                .display("\\b"),
            "1:1: falx does not know `\\b`"
        );
    }

    #[test]
    fn definitions_that_are_not_constants_are_errors() {
        assert_eq!(
            error("const my_tool = x"),
            "1:7: a constant's name is letters only"
        );
        assert_eq!(
            error("\\newcommand{\\my_tool}{x}"),
            "1:13: a constant's name is letters only"
        );
        assert_eq!(
            error("const section = x"),
            "1:7: the constant `\\section` would hide falx's command `\\section`"
        );
        assert_eq!(
            error("\\newcommand{\\frac}{x}"),
            "1:13: the constant `\\frac` would hide falx's command `\\frac`"
        );
        assert_eq!(
            error("const text = x"),
            "1:7: the constant `\\text` would hide falx's command `\\text`"
        );
        assert_eq!(
            error("const a = x\n\\newcommand{\\a}{y}"),
            "2:13: `\\a` is already defined"
        );
        assert_eq!(
            error("\\newcommand{\\a}[1]{#1}"),
            "1:16: falx reads `\\newcommand` only as a constant, which takes no arguments"
        );
        assert_eq!(
            error("\\renewcommand{\\a}{x}"),
            "1:1: falx does not know `\\renewcommand`"
        );
        assert_eq!(
            error("\\providecommand{\\a}{x}"),
            "1:1: falx does not know `\\providecommand`"
        );
        assert_eq!(error("\\def\\a{x}"), "1:1: falx does not know `\\def`");
        assert_eq!(
            error("Text.\n\\newcommand{\\a}{x}"),
            "2:1: `\\newcommand` belongs before the document's text"
        );
        assert_eq!(
            error("\\newcommand{\\a}{one\n  \ntwo}"),
            "1:20: a constant's value cannot hold a blank line"
        );
        assert_eq!(
            error("\\newcommand{\\a}{x\\xspace y}\nText \\xspace"),
            "2:6: falx does not know `\\xspace`"
        );
        assert_eq!(error("const a = x}"), "1:12: this `}` closes nothing");
        assert_eq!(error("const a = {x"), "1:11: this `{` is never closed");
        assert_eq!(
            error("const a = x\\"),
            "1:12: a constant's value cannot end in `\\`"
        );
        assert_eq!(
            error("const a = #"),
            "1:11: `#` is only for macro parameters; write `\\#`"
        );
        assert_eq!(
            error("\\newcommand{\\a}{50% off\n}"),
            "1:19: falx does not read a comment inside a constant's value"
        );
    }

    #[test]
    fn line_column_counts_characters() {
        assert_eq!(line_column("é\nαβx", 7), (2, 3));
    }
}
