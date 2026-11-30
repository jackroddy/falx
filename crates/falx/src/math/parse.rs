//! The subset of LaTeX math that falx reads, parsed into a list of
//! atoms in the sense of *The TeXbook*, chapter 17.
//!
//! A command the parser does not know is an error.

use std::borrow::Cow;
use std::ops::Range;

use super::Error;
use crate::fonts::Face;
use crate::lang::{self, Constant};

/// What an atom is to the spacing around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Ord,
    /// A large operator or an operator name, such as `\sum` or `\log`.
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    /// A `\left ... \right` group.
    Inner,
}

/// The size a list is set at: display, text, script or scriptscript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Display,
    Text,
    Script,
    ScriptScript,
}

/// One item of a math list.
#[derive(Debug, Clone, PartialEq)]
pub enum Noad {
    Atom(Atom),
    /// A change of style for the rest of the list.
    Style(Style),
    /// A space in mu, eighteen to the em.
    Space(f32),
}

/// A nucleus with optional scripts.
#[derive(Debug, Clone, PartialEq)]
pub struct Atom {
    pub class: Class,
    pub nucleus: Nucleus,
    pub sup: Option<Vec<Noad>>,
    pub sub: Option<Vec<Noad>>,
    pub limits: Limits,
}

/// Where the scripts of an operator go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limits {
    /// After it, as `\nolimits` says.
    Never,
    /// Above and below in display style and after it otherwise, which is
    /// what TeX does with an operator that says nothing.
    Display,
    /// Above and below in every style, as `\limits` says.
    Always,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Nucleus {
    /// Nothing, as in the base of `{}^2`.
    Empty,
    /// One character of the math font.
    Char(char),
    /// A large operator, set larger in display style.
    LargeOp(char),
    /// Upright text in a text face, from `\text`, `\mathrm`, an operator
    /// name or `\texttt` and its kin.
    Text(String, Face),
    Group(Vec<Noad>),
    Frac(Vec<Noad>, Vec<Noad>),
    Sqrt {
        index: Option<Vec<Noad>>,
        radicand: Vec<Noad>,
    },
    /// A list between delimiters that grow to its height, `None` for
    /// `.`.
    Fenced {
        left: Option<char>,
        body: Vec<Noad>,
        right: Option<char>,
    },
    /// A combining accent over a list.
    Accent {
        accent: char,
        base: Vec<Noad>,
    },
    Array(Array),
}

/// Rows of cells in columns, from `array` or one of the environments
/// built on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Array {
    pub kind: Kind,
    /// How the cells of each column sit in it.
    pub columns: Vec<Align>,
    /// Whether a vertical rule goes before each column, and after the
    /// last: one more than `columns`.
    pub rules: Vec<bool>,
    pub rows: Vec<Vec<Vec<Noad>>>,
}

/// The environment an [`Array`] is, which sets the space and the style of
/// its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Array,
    /// `matrix` and its kin, which have no space outside the columns.
    Matrix,
    Cases,
    /// `aligned` and `split`: pairs of right and left columns in display
    /// style.
    Aligned,
    Gathered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Atom {
    fn new(class: Class, nucleus: Nucleus) -> Self {
        Atom {
            class,
            nucleus,
            sup: None,
            sub: None,
            limits: Limits::Never,
        }
    }
}

/// The letters a `\mathbf`, `\mathit`, `\mathcal`, `\mathbb`, `\mathsf`,
/// `\mathtt` or `\boldsymbol` argument is set in, or the default italic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    Default,
    Italic,
    Bold,
    BoldItalic,
    Sans,
    Mono,
    Calligraphic,
    Blackboard,
}

/// The commands whose argument is text, which takes the characters a
/// paragraph takes.
const TEXT_COMMANDS: [&str; 5] = ["text", "textrm", "textbf", "textit", "texttt"];

/// The length of the text command and the `{` that `src` starts with, as
/// 6 for `\text{a}`, or `None` when `src` starts with no text command.
pub(crate) fn text_argument_start(src: &str) -> Option<usize> {
    let after = src.strip_prefix('\\')?;
    let name_len = after.len()
        - after
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len();
    if !TEXT_COMMANDS.contains(&&after[..name_len]) {
        return None;
    }
    let rest = &after[name_len..];
    let spaces = rest.len() - rest.trim_start().len();
    rest[spaces..]
        .starts_with('{')
        .then_some(1 + name_len + spaces + 1)
}

/// The formula with each typed character written as its command, since
/// pdflatex reads math only in ASCII. The argument of `\text` and its
/// kin is text and keeps its characters.
pub(crate) fn typed_as_commands(source: &str) -> Cow<'_, str> {
    if source.is_ascii() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while let Some(c) = source[i..].chars().next() {
        if c == '\\' {
            let len = text_argument_start(&source[i..]).map_or_else(
                || escape_len(&source[i..]),
                |start| start + text_len(&source[i + start..]),
            );
            out.push_str(&source[i..i + len]);
            i += len;
            continue;
        }
        i += c.len_utf8();
        let Some(name) = command_for(c).filter(|_| !c.is_ascii()) else {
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

/// `src`, LaTeX math, as a list of noads. A use of one of `constants`
/// reads its value in place.
pub fn parse(src: &str, constants: &[Constant]) -> Result<Vec<Noad>, Error> {
    Parser::new(src, constants).list(End::Eof, 0..0)
}

/// `src`, one row of an alignment, as its cells. Each cell after the
/// first, third and so on starts with an empty atom when `pairs`, as
/// amsmath's right and left columns do, so that a `=` there is spaced as a
/// relation after an atom.
pub fn cells(src: &str, pairs: bool, constants: &[Constant]) -> Result<Vec<Vec<Noad>>, Error> {
    let mut parser = Parser::new(src, constants);
    let mut cells = Vec::new();
    loop {
        let mut cell = parser.list(End::Row, 0..0)?;
        if pairs && cells.len() % 2 == 1 {
            cell.insert(0, empty());
        }
        cells.push(cell);
        if parser.ended != Ended::Cell {
            return Ok(cells);
        }
    }
}

/// The byte ranges of the rows of `src`, which `\\` outside any group or
/// environment ends. A last row with nothing in it is dropped.
pub fn split_rows(src: &str) -> Result<Vec<Range<usize>>, Error> {
    let mut rows = Vec::new();
    let (mut from, mut depth) = (0, 0i32);
    let mut chars = src.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '\\' => {
                let name_start = at + 1;
                let mut end = name_start;
                while let Some(&(i, n)) = chars.peek()
                    && n.is_ascii_alphabetic()
                {
                    end = i + 1;
                    chars.next();
                }
                match &src[name_start..end] {
                    "begin" => depth += 1,
                    "end" => depth -= 1,
                    "" if src[name_start..].starts_with('\\') && depth == 0 => {
                        chars.next();
                        if src[at + 2..].trim_start().starts_with('[') {
                            return Err(Error::new(
                                "a `[` after `\\\\` is read as a length; falx does not read one",
                                at..at + 2,
                            ));
                        }
                        rows.push(from..at);
                        from = at + 2;
                    }
                    "" => {
                        chars.next();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if rows.is_empty() || !src[from..].trim().is_empty() {
        rows.push(from..src.len());
    }
    Ok(rows)
}

/// The package a LaTeX document must load for the math environment `name`.
pub fn environment_package(name: &str) -> Option<&'static str> {
    (name != "array" && environment(name).is_some()).then_some("amsmath")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Eof,
    Brace,
    /// The `]` closing the index of `\sqrt[n]`.
    Bracket,
    Right,
    /// A cell of an environment, up to its `&`, its `\\` or its `\end`.
    Cell,
    /// A row of an alignment, up to its `&` or the end of the text.
    Row,
    Group,
}

/// What stopped the list of a [`End::Cell`] or [`End::Row`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ended {
    Cell,
    Row,
    /// The `\end{name}`, and its bytes.
    Environment(String, Range<usize>),
}

struct Parser<'a> {
    src: &'a str,
    /// A byte offset into `src`, always on a character boundary.
    at: usize,
    alphabet: Alphabet,
    ended: Ended,
    constants: &'a [Constant],
}

fn empty() -> Noad {
    Noad::Atom(Atom::new(Class::Ord, Nucleus::Empty))
}

fn prime() -> Noad {
    Noad::Atom(Atom::new(Class::Ord, Nucleus::Char('\u{2032}')))
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, constants: &'a [Constant]) -> Parser<'a> {
        Parser {
            src,
            at: 0,
            alphabet: Alphabet::Default,
            ended: Ended::Row,
            constants,
        }
    }

    /// The value of the constant `name` read as math, when it is one.
    /// `span` is the use.
    fn constant(&self, name: &str, span: Range<usize>) -> Option<Result<Vec<Noad>, Error>> {
        let i = self.constants.iter().position(|c| c.name == name)?;
        // a value sees only the constants defined before it, so no
        // value can reach itself
        let mut inner = Parser::new(&self.constants[i].value, &self.constants[..i]);
        inner.alphabet = self.alphabet;
        Some(inner.list(End::Eof, 0..0).map_err(|mut e| {
            // the span stays in the value of the innermost constant,
            // and the use is the outermost
            e.constant = Some((e.constant.map_or(i, |(inner, _)| inner), span));
            e
        }))
    }

    fn peek(&self) -> Option<char> {
        self.src[self.at..].chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.next();
        }
    }

    /// The name after the `\` that began at `start`: a run of letters, or
    /// one other character.
    fn command_name(&mut self, start: usize) -> Result<&str, Error> {
        let Some(c) = self.next() else {
            return Err(Error::new(
                "a `\\` at the end of the formula names nothing",
                start..start + 1,
            ));
        };
        let from = self.at - c.len_utf8();
        if c.is_ascii_alphabetic() {
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.next();
            }
        }
        Ok(&self.src[from..self.at])
    }

    /// The list up to `end`, which `open` is the bytes that began.
    fn list(&mut self, end: End, open: Range<usize>) -> Result<Vec<Noad>, Error> {
        let mut out = Vec::new();
        loop {
            self.skip_spaces();
            let at = self.at;
            let Some(c) = self.next() else {
                let message = match end {
                    End::Eof => return Ok(out),
                    End::Row => {
                        self.ended = Ended::Row;
                        return Ok(out);
                    }
                    End::Brace => "a `{` is never closed",
                    End::Bracket => "the `[` of a `\\sqrt` is never closed",
                    End::Right => "a `\\left` has no `\\right`",
                    End::Cell => "a `\\begin` has no `\\end`",
                    End::Group => "a `\\begingroup` has no `\\endgroup`",
                };
                return Err(Error::new(message, open));
            };
            match c {
                '{' => {
                    let group = self.list(End::Brace, at..at + 1)?;
                    out.push(Noad::Atom(Atom::new(Class::Ord, Nucleus::Group(group))));
                }
                '}' if end == End::Brace => return Ok(out),
                '}' => return Err(Error::new("a `}` closes no `{`", at..at + 1)),
                ']' if end == End::Bracket => return Ok(out),
                '&' if matches!(end, End::Cell | End::Row) => {
                    self.ended = Ended::Cell;
                    return Ok(out);
                }
                '^' | '_' => {
                    let script = self.argument()?;
                    attach(&mut out, c == '^', script, at..at + 1)?;
                }
                '\'' => match out.last_mut() {
                    Some(Noad::Atom(Atom { sup: Some(sup), .. }))
                        if sup.iter().all(|n| *n == prime()) =>
                    {
                        sup.push(prime())
                    }
                    _ => attach(&mut out, true, vec![prime()], at..at + 1)?,
                },
                '\\' => {
                    let name = self.command_name(at)?.to_string();
                    let span = at..self.at;
                    match name.as_str() {
                        "right" if end == End::Right => return Ok(out),
                        "right" => {
                            return Err(Error::new("a `\\right` has no `\\left`", span));
                        }
                        "left" => out.push(self.fenced(span)?),
                        "begin" => out.push(self.environment(span)?),
                        "begingroup" => {
                            let group = self.list(End::Group, span)?;
                            out.extend(group);
                        }
                        "endgroup" if end == End::Group => return Ok(out),
                        "endgroup" => {
                            return Err(Error::new("an `\\endgroup` has no `\\begingroup`", span));
                        }
                        "end" if end == End::Cell => {
                            let environment = self.braced_name("end", span.end)?;
                            self.ended = Ended::Environment(environment, at..self.at);
                            return Ok(out);
                        }
                        "end" => {
                            return Err(Error::new("an `\\end` has no `\\begin`", span));
                        }
                        "\\" if end == End::Cell => {
                            self.ended = Ended::Row;
                            return Ok(out);
                        }
                        "limits" | "nolimits" => match out.last_mut() {
                            Some(Noad::Atom(a)) if a.class == Class::Op => {
                                a.limits = if name == "limits" {
                                    Limits::Always
                                } else {
                                    Limits::Never
                                };
                            }
                            _ => {
                                return Err(Error::new(
                                    format!("`\\{name}` follows no operator"),
                                    span,
                                ));
                            }
                        },
                        _ => match self.constant(&name, span.clone()) {
                            Some(value) => out.extend(value?),
                            None => out.push(self.command(&name, span)?),
                        },
                    }
                }
                c => out.push(self.char_noad(c, at..self.at)?),
            }
        }
    }

    /// The argument of a command or a script: a braced list, or the one
    /// character or command that comes next.
    fn argument(&mut self) -> Result<Vec<Noad>, Error> {
        self.skip_spaces();
        let at = self.at;
        match self.next() {
            Some('{') => self.list(End::Brace, at..at + 1),
            Some('\\') => {
                let name = self.command_name(at)?.to_string();
                let span = at..self.at;
                if matches!(name.as_str(), "left" | "right" | "limits" | "nolimits") {
                    return Err(Error::new(
                        format!("`\\{name}` cannot be an argument; put it in braces"),
                        span,
                    ));
                }
                if let Some(value) = self.constant(&name, span.clone()) {
                    return value;
                }
                Ok(vec![self.command(&name, span)?])
            }
            Some(c @ ('}' | '^' | '_' | ']')) => Err(Error::new(
                format!("an argument is missing before `{c}`"),
                at..at + 1,
            )),
            Some(c) => Ok(vec![self.char_noad(c, at..self.at)?]),
            None => Err(Error::new(
                "an argument is missing at the end of the formula",
                at..at,
            )),
        }
    }

    /// The text of a braced argument of `command`, as typed, with `\` taking
    /// one of the characters TeX lets it escape in text.
    fn raw_argument(&mut self, command: &str) -> Result<String, Error> {
        self.skip_spaces();
        let open = self.at;
        if self.next() != Some('{') {
            return Err(Error::new(
                format!("`\\{command}` takes its text in braces"),
                open..open + 1,
            ));
        }
        let mut text = String::new();
        let mut depth = 0;
        loop {
            let at = self.at;
            match self.next() {
                None => return Err(Error::new("a `{` is never closed", open..open + 1)),
                Some('}') if depth == 0 => return Ok(text),
                Some('}') => depth -= 1,
                Some('{') => depth += 1,
                Some('\\') => match self.next() {
                    Some(c @ ('&' | '%' | '$' | '#' | '_' | '{' | '}')) => text.push(c),
                    _ => {
                        return Err(Error::new(
                            format!(
                                "`\\{command}` takes plain text, and `\\` there escapes only `& % $ # _ {{ }}`"
                            ),
                            at..self.at.max(at + 1),
                        ));
                    }
                },
                Some(c @ ('&' | '%' | '$' | '#' | '^' | '_')) => {
                    return Err(Error::new(
                        format!("`{c}` in text must be written `\\{c}` or is not text"),
                        at..at + 1,
                    ));
                }
                Some('~') => text.push(' '),
                Some(c) if TEXT_COMMANDS.contains(&command) => {
                    if !lang::sets_in_text(c) {
                        return Err(Error::new(lang::untypeable_message(c, true), at..self.at));
                    }
                    text.push(c);
                }
                Some(c) if c.is_ascii() => text.push(c),
                Some(c) => {
                    return Err(Error::new(
                        format!("`{c}` is not ASCII, which pdflatex needs without extra setup"),
                        at..self.at,
                    ));
                }
            }
        }
    }

    /// The delimiter after `\left` or `\right`.
    fn delimiter(&mut self, command: &str, after: usize) -> Result<Option<char>, Error> {
        self.skip_spaces();
        let at = self.at;
        let missing = || {
            Error::new(
                format!("`\\{command}` needs a delimiter, such as `(` or `.`"),
                after..after,
            )
        };
        let c = match self.next().ok_or_else(missing)? {
            '.' => return Ok(None),
            '\\' => {
                let name = self.command_name(at)?;
                match symbol(name) {
                    Some((c, _)) if is_delimiter(c) => c,
                    _ => {
                        let message = format!("`\\{name}` is not a delimiter");
                        return Err(Error::new(message, at..self.at));
                    }
                }
            }
            c if is_delimiter(c) => c,
            c => {
                return Err(Error::new(format!("`{c}` is not a delimiter"), at..self.at));
            }
        };
        Ok(Some(c))
    }

    /// A `\left ... \right` group, `left` being the span of the `\left`
    /// just read.
    fn fenced(&mut self, left: Range<usize>) -> Result<Noad, Error> {
        let open = self.delimiter("left", left.end)?;
        let body = self.list(End::Right, left.clone())?;
        let close = self.delimiter("right", self.at)?;
        Ok(Noad::Atom(Atom::new(
            Class::Inner,
            Nucleus::Fenced {
                left: open,
                body,
                right: close,
            },
        )))
    }

    /// The name in the `{...}` after `\begin` or `\end`.
    fn braced_name(&mut self, command: &str, after: usize) -> Result<String, Error> {
        self.skip_spaces();
        let at = self.at;
        if self.next() != Some('{') {
            let message = format!("`\\{command}` takes an environment name in braces");
            return Err(Error::new(message, after..after.max(at + 1)));
        }
        let Some(len) = self.src[self.at..].find('}') else {
            return Err(Error::new("a `{` is never closed", at..at + 1));
        };
        let name = self.src[self.at..self.at + len].trim().to_string();
        self.at += len + 1;
        Ok(name)
    }

    /// The environment whose `\begin` is `begin`, with the delimiters
    /// around it that its name gives.
    fn environment(&mut self, begin: Range<usize>) -> Result<Noad, Error> {
        let name = self.braced_name("begin", begin.end)?;
        let whole = begin.start..self.at;
        let Some(env) = environment(&name) else {
            let message = format!("falx does not know the math environment `{name}`");
            return Err(Error::new(message, whole));
        };
        let kind = env.kind;
        let (mut columns, mut rules) = (Vec::new(), Vec::new());
        if kind == Kind::Array {
            (columns, rules) = self.column_spec()?;
        }
        let rows = self.rows(&name, begin, kind == Kind::Aligned)?;
        let widest = rows.iter().map(Vec::len).max().unwrap_or(0);
        let limit = match kind {
            Kind::Array => columns.len(),
            _ => env.columns.unwrap_or(widest),
        };
        if widest > limit {
            let message = format!(
                "a row of `{name}` has {widest} cells, and the environment has {limit} columns"
            );
            return Err(Error::new(message, whole));
        }
        match kind {
            Kind::Array => {}
            Kind::Matrix => columns = vec![Align::Center; widest],
            Kind::Cases => columns = vec![Align::Left; 2],
            Kind::Gathered => columns = vec![Align::Center],
            Kind::Aligned => {
                columns = (0..widest)
                    .map(|i| {
                        if i % 2 == 0 {
                            Align::Right
                        } else {
                            Align::Left
                        }
                    })
                    .collect();
            }
        }
        if rules.is_empty() {
            rules = vec![false; columns.len() + 1];
        }
        let array = Atom::new(
            Class::Ord,
            Nucleus::Array(Array {
                kind,
                columns,
                rules,
                rows,
            }),
        );
        if env.left.is_none() && env.right.is_none() && kind != Kind::Cases {
            return Ok(Noad::Atom(array));
        }
        let fenced = Nucleus::Fenced {
            left: env.left,
            body: vec![Noad::Atom(array)],
            right: env.right,
        };
        Ok(Noad::Atom(Atom::new(Class::Inner, fenced)))
    }

    /// The `{lcr|}` after `\begin{array}`: how each column aligns, and
    /// where its rules are.
    fn column_spec(&mut self) -> Result<(Vec<Align>, Vec<bool>), Error> {
        self.skip_spaces();
        let open = self.at;
        if self.next() != Some('{') {
            return Err(Error::new(
                "`\\begin{array}` takes its columns in braces, as `{lcr}`",
                open..open + 1,
            ));
        }
        let (mut columns, mut rules) = (Vec::new(), vec![false]);
        loop {
            let at = self.at;
            match self.next() {
                Some('}') => break,
                Some('l') => columns.push(Align::Left),
                Some('c') => columns.push(Align::Center),
                Some('r') => columns.push(Align::Right),
                Some('|') => {
                    let last = rules.len() - 1;
                    rules[last] = true;
                    continue;
                }
                Some(c) if c.is_whitespace() => continue,
                Some(c) => {
                    let message =
                        format!("falx reads the column types `l`, `c`, `r` and `|`, not `{c}`");
                    return Err(Error::new(message, at..at + c.len_utf8()));
                }
                None => return Err(Error::new("a `{` is never closed", open..open + 1)),
            }
            rules.push(false);
        }
        if columns.is_empty() {
            return Err(Error::new("this array has no columns", open..self.at));
        }
        Ok((columns, rules))
    }

    /// The rows of the environment `name`, up to its `\end`. `begin` is
    /// where it started.
    fn rows(
        &mut self,
        name: &str,
        begin: Range<usize>,
        pairs: bool,
    ) -> Result<Vec<Vec<Vec<Noad>>>, Error> {
        let (mut rows, mut row) = (Vec::new(), Vec::new());
        loop {
            let mut cell = self.list(End::Cell, begin.clone())?;
            if pairs && row.len() % 2 == 1 {
                cell.insert(0, empty());
            }
            match std::mem::replace(&mut self.ended, Ended::Row) {
                Ended::Cell => row.push(cell),
                Ended::Row => {
                    row.push(cell);
                    rows.push(std::mem::take(&mut row));
                }
                Ended::Environment(closed, span) => {
                    if closed != name {
                        let message = format!("`\\end{{{closed}}}` closes `\\begin{{{name}}}`");
                        return Err(Error::new(message, span));
                    }
                    // a `\\` before the `\end` starts no row
                    if !(row.is_empty() && cell.is_empty()) || rows.is_empty() {
                        row.push(cell);
                        rows.push(row);
                    }
                    return Ok(rows);
                }
            }
        }
    }

    /// A number of mu, as in `\mkern-3mu`.
    fn mu(&mut self, command: &str, span: Range<usize>) -> Result<f32, Error> {
        self.skip_spaces();
        let from = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
        {
            self.next();
        }
        let number = self.src[from..self.at].parse::<f32>().map_err(|_| {
            let message = format!("`\\{command}` takes a number of mu, as `\\{command}3mu`");
            Error::new(message, span.clone())
        })?;
        if !self.src[self.at..].starts_with("mu") {
            let message = format!("falx reads `\\{command}` in `mu` only");
            return Err(Error::new(message, span));
        }
        self.at += 2;
        Ok(number)
    }

    /// `c` as it is typed, as an atom. `span` is where it was.
    fn char_noad(&mut self, c: char, span: Range<usize>) -> Result<Noad, Error> {
        if c == '~' {
            return Ok(Noad::Space(6.0));
        }
        let (c, class) = match c {
            '+' => ('+', Class::Bin),
            '-' => ('\u{2212}', Class::Bin),
            '*' => ('\u{2217}', Class::Bin),
            '=' | '<' | '>' | ':' => (c, Class::Rel),
            ',' | ';' => (c, Class::Punct),
            '(' | '[' => (c, Class::Open),
            ')' | ']' | '!' | '?' => (c, Class::Close),
            '.' | '/' | '|' | '@' | '0'..='9' => (self.digit(c), Class::Ord),
            'a'..='z' | 'A'..='Z' => (self.letter(c), Class::Ord),
            '&' | '#' | '$' | '%' => {
                let message = format!("`{c}` is not valid in math; write `\\{c}`");
                return Err(Error::new(message, span));
            }
            c => {
                return match command_for(c) {
                    Some(name) => self.command(name, span),
                    None => Err(Error::new(typed_message(c), span)),
                };
            }
        };
        Ok(Noad::Atom(Atom::new(class, Nucleus::Char(c))))
    }

    /// `c` set in the current alphabet, when it is a Latin letter.
    fn letter(&self, c: char) -> char {
        let upper = c.is_ascii_uppercase();
        let index = c as u32 - if upper { 'A' } else { 'a' } as u32;
        let from = |base: u32| char::from_u32(base + index).unwrap_or(c);
        match (self.alphabet, upper) {
            (Alphabet::Default | Alphabet::Italic, _) if c == 'h' => '\u{210e}',
            (Alphabet::Default | Alphabet::Italic, true) => from(0x1d434),
            (Alphabet::Default | Alphabet::Italic, false) => from(0x1d44e),
            (Alphabet::Bold, true) => from(0x1d400),
            (Alphabet::Bold, false) => from(0x1d41a),
            (Alphabet::BoldItalic, true) => from(0x1d468),
            (Alphabet::BoldItalic, false) => from(0x1d482),
            (Alphabet::Sans, true) => from(0x1d5a0),
            (Alphabet::Sans, false) => from(0x1d5ba),
            (Alphabet::Mono, true) => from(0x1d670),
            (Alphabet::Mono, false) => from(0x1d68a),
            (Alphabet::Calligraphic, true) => {
                // TeX's \mathcal has capitals only
                let hole = match c {
                    'B' => Some('\u{212c}'),
                    'E' => Some('\u{2130}'),
                    'F' => Some('\u{2131}'),
                    'H' => Some('\u{210b}'),
                    'I' => Some('\u{2110}'),
                    'L' => Some('\u{2112}'),
                    'M' => Some('\u{2133}'),
                    'R' => Some('\u{211b}'),
                    _ => None,
                };
                hole.unwrap_or_else(|| from(0x1d49c))
            }
            (Alphabet::Calligraphic, false) => c,
            (Alphabet::Blackboard, true) => {
                let hole = match c {
                    'C' => Some('\u{2102}'),
                    'H' => Some('\u{210d}'),
                    'N' => Some('\u{2115}'),
                    'P' => Some('\u{2119}'),
                    'Q' => Some('\u{211a}'),
                    'R' => Some('\u{211d}'),
                    'Z' => Some('\u{2124}'),
                    _ => None,
                };
                hole.unwrap_or_else(|| from(0x1d538))
            }
            (Alphabet::Blackboard, false) => from(0x1d552),
        }
    }

    /// `c` set in the current alphabet, when it is a digit.
    fn digit(&self, c: char) -> char {
        let base = match self.alphabet {
            Alphabet::Bold | Alphabet::BoldItalic => 0x1d7ce,
            Alphabet::Blackboard => 0x1d7d8,
            Alphabet::Sans => 0x1d7e2,
            Alphabet::Mono => 0x1d7f6,
            _ => return c,
        };
        match c.to_digit(10) {
            Some(d) => char::from_u32(base + d).unwrap_or(c),
            None => c,
        }
    }

    /// The Greek letter `c` in the current alphabet. Lowercase is italic
    /// and uppercase upright unless `\mathbf` or `\mathit` says otherwise.
    fn greek(&self, c: char) -> char {
        let index = c as u32 - if c.is_uppercase() { 0x391 } else { 0x3b1 };
        let from = |base: u32| char::from_u32(base + index);
        let styled = match (self.alphabet, c) {
            (Alphabet::Bold, 'Α'..='Ω') => from(0x1d6a8),
            (Alphabet::Bold, 'α'..='ω') => from(0x1d6c2),
            (Alphabet::BoldItalic, 'Α'..='Ω') => from(0x1d71c),
            (Alphabet::BoldItalic, 'α'..='ω') => from(0x1d736),
            (Alphabet::Italic, 'Α'..='Ω') => from(0x1d6e2),
            (_, 'α'..='ω') => from(0x1d6fc),
            // the variants have their own code points
            (_, '\u{3d1}') => Some('\u{1d717}'),
            (_, '\u{3d5}') => Some('\u{1d719}'),
            (_, '\u{3d6}') => Some('\u{1d71b}'),
            (_, '\u{3f1}') => Some('\u{1d71a}'),
            (_, '\u{3f5}') => Some('\u{1d716}'),
            _ => None,
        };
        styled.unwrap_or(c)
    }

    fn command(&mut self, name: &str, span: Range<usize>) -> Result<Noad, Error> {
        let atom = |class, nucleus| Ok(Noad::Atom(Atom::new(class, nucleus)));
        match name {
            "frac" => {
                let num = self.argument()?;
                let den = self.argument()?;
                atom(Class::Ord, Nucleus::Frac(num, den))
            }
            "sqrt" => {
                self.skip_spaces();
                let open = self.at;
                let index = if self.peek() == Some('[') {
                    self.next();
                    Some(self.list(End::Bracket, open..open + 1)?)
                } else {
                    None
                };
                let radicand = self.argument()?;
                atom(Class::Ord, Nucleus::Sqrt { index, radicand })
            }
            name if TEXT_COMMANDS.contains(&name) => {
                let face = match name {
                    "textbf" => Face::Bold,
                    "textit" => Face::Italic,
                    "texttt" => Face::Mono,
                    _ => Face::Regular,
                };
                let text = self.raw_argument(name)?;
                atom(Class::Ord, Nucleus::Text(text, face))
            }
            "mathrm" => {
                let text = self.raw_argument(name)?.replace(' ', "");
                atom(Class::Ord, Nucleus::Text(text, Face::Regular))
            }
            "operatorname" => {
                let starred = self.peek() == Some('*');
                if starred {
                    self.next();
                }
                let text = self.raw_argument(name)?.replace(' ', "");
                let mut op = Atom::new(Class::Op, Nucleus::Text(text, Face::Regular));
                if starred {
                    op.limits = Limits::Display;
                }
                Ok(Noad::Atom(op))
            }
            "mathop" => {
                let body = self.argument()?;
                let mut op = Atom::new(Class::Op, Nucleus::Group(body));
                op.limits = Limits::Display;
                Ok(Noad::Atom(op))
            }
            "ensuremath" => atom(Class::Ord, Nucleus::Group(self.argument()?)),
            "mkern" => Ok(Noad::Space(self.mu(name, span)?)),
            "bmod" => atom(Class::Bin, Nucleus::Text("mod".into(), Face::Regular)),
            "mod" | "pmod" => {
                let modulus = self.argument()?;
                let word = Noad::Atom(Atom::new(
                    Class::Ord,
                    Nucleus::Text("mod".into(), Face::Regular),
                ));
                let parens = name == "pmod";
                let mut list = vec![Noad::Space(18.0)];
                if parens {
                    list.push(Noad::Atom(Atom::new(Class::Open, Nucleus::Char('('))));
                }
                list.extend([word, Noad::Space(6.0)]);
                list.extend(modulus);
                if parens {
                    list.push(Noad::Atom(Atom::new(Class::Close, Nucleus::Char(')'))));
                }
                atom(Class::Ord, Nucleus::Group(list))
            }
            "mathbf" | "mathit" | "mathcal" | "mathbb" | "mathsf" | "mathtt" | "boldsymbol" => {
                let alphabet = match name {
                    "mathbf" => Alphabet::Bold,
                    "mathit" => Alphabet::Italic,
                    "mathcal" => Alphabet::Calligraphic,
                    "mathsf" => Alphabet::Sans,
                    "mathtt" => Alphabet::Mono,
                    "boldsymbol" => Alphabet::BoldItalic,
                    _ => Alphabet::Blackboard,
                };
                let outer = std::mem::replace(&mut self.alphabet, alphabet);
                let body = self.argument();
                self.alphabet = outer;
                atom(Class::Ord, Nucleus::Group(body?))
            }
            "displaystyle" => Ok(Noad::Style(Style::Display)),
            "textstyle" => Ok(Noad::Style(Style::Text)),
            "scriptstyle" => Ok(Noad::Style(Style::Script)),
            "scriptscriptstyle" => Ok(Noad::Style(Style::ScriptScript)),
            "," => Ok(Noad::Space(3.0)),
            ":" | ">" => Ok(Noad::Space(4.0)),
            ";" => Ok(Noad::Space(5.0)),
            "!" => Ok(Noad::Space(-3.0)),
            " " => Ok(Noad::Space(6.0)),
            "quad" => Ok(Noad::Space(18.0)),
            "qquad" => Ok(Noad::Space(36.0)),
            _ => {
                if let Some(&(_, accent)) = ACCENTS.iter().find(|a| a.0 == name) {
                    let base = self.argument()?;
                    return atom(Class::Ord, Nucleus::Accent { accent, base });
                }
                if let Some(&(_, c, limits)) = LARGE_OPS.iter().find(|op| op.0 == name) {
                    let mut op = Atom::new(Class::Op, Nucleus::LargeOp(c));
                    op.limits = limits_of(limits);
                    return Ok(Noad::Atom(op));
                }
                if let Some(&(_, limits)) = OPERATOR_NAMES.iter().find(|op| op.0 == name) {
                    let mut op = Atom::new(Class::Op, Nucleus::Text(name.into(), Face::Regular));
                    op.limits = limits_of(limits);
                    return Ok(Noad::Atom(op));
                }
                if let Some(&(_, c)) = GREEK.iter().find(|g| g.0 == name) {
                    return atom(Class::Ord, Nucleus::Char(self.greek(c)));
                }
                if let Some(&(_, c)) = UPGREEK.iter().find(|g| g.0 == name) {
                    return atom(Class::Ord, Nucleus::Char(c));
                }
                match symbol(name) {
                    Some((c, class)) => atom(class, Nucleus::Char(c)),
                    None => Err(Error::new(
                        format!("`\\{name}` is not a command falx knows"),
                        span,
                    )),
                }
            }
        }
    }
}

/// Put `script` on the last atom of `list` as its superscript, or its
/// subscript, adding an empty atom when the list does not end in one.
/// `span` is the `^` or `_` that began it.
fn attach(
    list: &mut Vec<Noad>,
    sup: bool,
    script: Vec<Noad>,
    span: Range<usize>,
) -> Result<(), Error> {
    if !matches!(list.last(), Some(Noad::Atom(_))) {
        list.push(Noad::Atom(Atom::new(Class::Ord, Nucleus::Empty)));
    }
    let Some(Noad::Atom(atom)) = list.last_mut() else {
        unreachable!("an atom was just pushed");
    };
    let slot = if sup { &mut atom.sup } else { &mut atom.sub };
    if slot.is_some() {
        let which = if sup { "superscript" } else { "subscript" };
        return Err(Error::new(
            format!("a second {which} on one atom; group the first, as in `{{x^a}}^b`"),
            span,
        ));
    }
    *slot = Some(script);
    Ok(())
}

/// The package whose command `\name` is, when it is not LaTeX's own.
pub fn package(name: &str) -> Option<&'static str> {
    match name {
        "text" | "operatorname" | "boldsymbol" | "mod" | "iint" | "implies" | "lvert" | "rvert"
        | "lVert" | "rVert" => Some("amsmath"),
        "mathbb" => Some("amssymb"),
        _ => UPGREEK.iter().any(|g| g.0 == name).then_some("upgreek"),
    }
}

/// The commands the parser reads that no table holds, and the ones
/// `doc` takes out of an alignment's rows.
const STRUCTURE: &[&str] = &[
    "frac",
    "sqrt",
    "mathrm",
    "operatorname",
    "mathop",
    "ensuremath",
    "mkern",
    "bmod",
    "mod",
    "pmod",
    "mathbf",
    "mathit",
    "mathcal",
    "mathbb",
    "mathsf",
    "mathtt",
    "boldsymbol",
    "displaystyle",
    "textstyle",
    "scriptstyle",
    "scriptscriptstyle",
    "quad",
    "qquad",
    "left",
    "right",
    "begin",
    "end",
    "begingroup",
    "endgroup",
    "limits",
    "nolimits",
    "label",
    "nonumber",
    "notag",
];

/// Whether `\name` is a command falx reads in math.
pub(crate) fn knows(name: &str) -> bool {
    STRUCTURE.contains(&name)
        || TEXT_COMMANDS.contains(&name)
        || ACCENTS.iter().any(|a| a.0 == name)
        || GREEK.iter().any(|g| g.0 == name)
        || UPGREEK.iter().any(|g| g.0 == name)
        || LARGE_OPS.iter().any(|op| op.0 == name)
        || OPERATOR_NAMES.iter().any(|op| op.0 == name)
        || symbol(name).is_some()
}

/// The name of every command the tables hold, which tests set one by one.
#[cfg(test)]
pub(crate) fn command_names() -> impl Iterator<Item = &'static str> {
    GREEK
        .iter()
        .map(|g| g.0)
        .chain(UPGREEK.iter().map(|g| g.0))
        .chain(SYMBOLS.iter().map(|s| s.0))
        .chain(LARGE_OPS.iter().map(|op| op.0))
        .chain(OPERATOR_NAMES.iter().map(|op| op.0))
        .chain(ACCENTS.iter().map(|a| a.0))
}

/// Why the typed non-ASCII character `c`, which has no command, is not
/// valid in a formula.
pub fn typed_message(c: char) -> String {
    if c == '\u{2212}' {
        return "falx has no command for a typed `\u{2212}` in math; write `-`".to_string();
    }
    format!("`{c}` is not a character falx knows in math")
}

/// The upgreek command for `c`, when `c` is a Greek letter that
/// [`command_for`] writes as a Greek letter command.
pub fn upgreek(c: char) -> Option<&'static str> {
    if !GREEK.iter().any(|g| g.1 == c) {
        return None;
    }
    UPGREEK.iter().find(|g| g.1 == c).map(|g| g.0)
}

/// The command that sets the non-ASCII character `c` in math.
pub fn command_for(c: char) -> Option<&'static str> {
    if c == '\u{b7}' {
        return Some("cdot");
    }
    let greek = GREEK.iter().find(|g| g.1 == c).map(|g| g.0);
    let symbol = SYMBOLS.iter().find(|s| s.1 == c).map(|s| s.0);
    let operator = LARGE_OPS.iter().find(|op| op.1 == c).map(|op| op.0);
    greek.or(symbol).or(operator)
}

fn is_delimiter(c: char) -> bool {
    matches!(
        c,
        '(' | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '|'
            | '/'
            | '\\'
            | '\u{2016}'
            | '\u{2308}'
            | '\u{2309}'
            | '\u{230a}'
            | '\u{230b}'
            | '\u{27e8}'
            | '\u{27e9}'
            | '\u{2191}'
            | '\u{2193}'
    )
}

/// The character and class of the symbol command `\name`.
fn symbol(name: &str) -> Option<(char, Class)> {
    SYMBOLS
        .iter()
        .find(|s| s.0 == name)
        .map(|&(_, c, class)| (c, class))
}

/// How a math environment is set.
struct Environment {
    name: &'static str,
    kind: Kind,
    /// The delimiters it is set between.
    left: Option<char>,
    right: Option<char>,
    /// The most columns it has, when it has a fixed number.
    columns: Option<usize>,
}

const fn env(
    name: &'static str,
    kind: Kind,
    left: Option<char>,
    right: Option<char>,
    columns: Option<usize>,
) -> Environment {
    Environment {
        name,
        kind,
        left,
        right,
        columns,
    }
}

const ENVIRONMENTS: &[Environment] = &[
    env("array", Kind::Array, None, None, None),
    env("matrix", Kind::Matrix, None, None, None),
    env("pmatrix", Kind::Matrix, Some('('), Some(')'), None),
    env("bmatrix", Kind::Matrix, Some('['), Some(']'), None),
    env("Bmatrix", Kind::Matrix, Some('{'), Some('}'), None),
    env("vmatrix", Kind::Matrix, Some('|'), Some('|'), None),
    env(
        "Vmatrix",
        Kind::Matrix,
        Some('\u{2016}'),
        Some('\u{2016}'),
        None,
    ),
    env("cases", Kind::Cases, Some('{'), None, Some(2)),
    env("aligned", Kind::Aligned, None, None, None),
    env("split", Kind::Aligned, None, None, Some(2)),
    env("gathered", Kind::Gathered, None, None, Some(1)),
];

fn environment(name: &str) -> Option<&'static Environment> {
    ENVIRONMENTS.iter().find(|e| e.name == name)
}

fn limits_of(display: bool) -> Limits {
    if display {
        Limits::Display
    } else {
        Limits::Never
    }
}

/// Accent commands and the combining character each sets.
const ACCENTS: &[(&str, char)] = &[
    ("hat", '\u{302}'),
    ("tilde", '\u{303}'),
    ("bar", '\u{304}'),
    ("dot", '\u{307}'),
    ("ddot", '\u{308}'),
    ("vec", '\u{20d7}'),
];

/// Greek letters by name. Lowercase is set in italic and uppercase
/// upright.
const GREEK: &[(&str, char)] = &[
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ϵ'),
    ("varepsilon", 'ε'),
    ("zeta", 'ζ'),
    ("eta", 'η'),
    ("theta", 'θ'),
    ("vartheta", 'ϑ'),
    ("iota", 'ι'),
    ("kappa", 'κ'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("nu", 'ν'),
    ("xi", 'ξ'),
    ("pi", 'π'),
    ("varpi", 'ϖ'),
    ("rho", 'ρ'),
    ("varrho", 'ϱ'),
    ("sigma", 'σ'),
    ("varsigma", 'ς'),
    ("tau", 'τ'),
    ("upsilon", 'υ'),
    ("phi", 'ϕ'),
    ("varphi", 'φ'),
    ("chi", 'χ'),
    ("psi", 'ψ'),
    ("omega", 'ω'),
    ("Gamma", 'Γ'),
    ("Delta", 'Δ'),
    ("Theta", 'Θ'),
    ("Lambda", 'Λ'),
    ("Xi", 'Ξ'),
    ("Pi", 'Π'),
    ("Sigma", 'Σ'),
    ("Upsilon", 'Υ'),
    ("Phi", 'Φ'),
    ("Psi", 'Ψ'),
    ("Omega", 'Ω'),
];

/// The upright Greek letters of the upgreek package, by name. Each
/// takes the character of the Greek letter of the same name, which the
/// math font draws upright.
const UPGREEK: &[(&str, char)] = &[
    ("upalpha", 'α'),
    ("upbeta", 'β'),
    ("upgamma", 'γ'),
    ("updelta", 'δ'),
    ("upepsilon", 'ϵ'),
    ("upvarepsilon", 'ε'),
    ("upzeta", 'ζ'),
    ("upeta", 'η'),
    ("uptheta", 'θ'),
    ("upvartheta", 'ϑ'),
    ("upiota", 'ι'),
    ("upkappa", 'κ'),
    ("uplambda", 'λ'),
    ("upmu", 'μ'),
    ("upnu", 'ν'),
    ("upxi", 'ξ'),
    ("upomicron", 'ο'),
    ("uppi", 'π'),
    ("upvarpi", 'ϖ'),
    ("uprho", 'ρ'),
    ("upvarrho", 'ϱ'),
    ("upsigma", 'σ'),
    ("upvarsigma", 'ς'),
    ("uptau", 'τ'),
    ("upupsilon", 'υ'),
    ("upphi", 'ϕ'),
    ("upvarphi", 'φ'),
    ("upchi", 'χ'),
    ("uppsi", 'ψ'),
    ("upomega", 'ω'),
    ("Upalpha", 'Α'),
    ("Upbeta", 'Β'),
    ("Upgamma", 'Γ'),
    ("Updelta", 'Δ'),
    ("Upepsilon", 'Ε'),
    ("Upzeta", 'Ζ'),
    ("Upeta", 'Η'),
    ("Uptheta", 'Θ'),
    ("Upiota", 'Ι'),
    ("Upkappa", 'Κ'),
    ("Uplambda", 'Λ'),
    ("Upmu", 'Μ'),
    ("Upnu", 'Ν'),
    ("Upxi", 'Ξ'),
    ("Upomicron", 'Ο'),
    ("Uppi", 'Π'),
    ("Uprho", 'Ρ'),
    ("Upsigma", 'Σ'),
    ("Uptau", 'Τ'),
    ("Upupsilon", 'Υ'),
    ("Upphi", 'Φ'),
    ("Upchi", 'Χ'),
    ("Uppsi", 'Ψ'),
    ("Upomega", 'Ω'),
];

/// Symbol commands, and the class of each. A character typed as it is
/// takes its class from here too.
const SYMBOLS: &[(&str, char, Class)] = &[
    // relations
    ("le", '≤', Class::Rel),
    ("leq", '≤', Class::Rel),
    ("ge", '≥', Class::Rel),
    ("geq", '≥', Class::Rel),
    ("ne", '≠', Class::Rel),
    ("neq", '≠', Class::Rel),
    ("approx", '≈', Class::Rel),
    ("equiv", '≡', Class::Rel),
    ("sim", '∼', Class::Rel),
    ("simeq", '≃', Class::Rel),
    ("cong", '≅', Class::Rel),
    ("propto", '∝', Class::Rel),
    ("ll", '≪', Class::Rel),
    ("gg", '≫', Class::Rel),
    ("in", '∈', Class::Rel),
    ("notin", '∉', Class::Rel),
    ("ni", '∋', Class::Rel),
    ("subset", '⊂', Class::Rel),
    ("subseteq", '⊆', Class::Rel),
    ("supset", '⊃', Class::Rel),
    ("supseteq", '⊇', Class::Rel),
    ("mid", '∣', Class::Rel),
    ("parallel", '∥', Class::Rel),
    ("perp", '⊥', Class::Rel),
    ("prec", '≺', Class::Rel),
    ("succ", '≻', Class::Rel),
    ("to", '→', Class::Rel),
    ("rightarrow", '→', Class::Rel),
    ("leftarrow", '←', Class::Rel),
    ("gets", '←', Class::Rel),
    ("leftrightarrow", '↔', Class::Rel),
    ("Rightarrow", '⇒', Class::Rel),
    ("Leftarrow", '⇐', Class::Rel),
    ("Leftrightarrow", '⇔', Class::Rel),
    ("longrightarrow", '⟶', Class::Rel),
    ("longleftarrow", '⟵', Class::Rel),
    ("implies", '⟹', Class::Rel),
    ("iff", '⟺', Class::Rel),
    ("mapsto", '↦', Class::Rel),
    ("uparrow", '↑', Class::Rel),
    ("downarrow", '↓', Class::Rel),
    // binary operators
    ("pm", '±', Class::Bin),
    ("mp", '∓', Class::Bin),
    ("times", '×', Class::Bin),
    ("cdot", '⋅', Class::Bin),
    ("div", '÷', Class::Bin),
    ("ast", '∗', Class::Bin),
    ("circ", '∘', Class::Bin),
    ("bullet", '∙', Class::Bin),
    ("cup", '∪', Class::Bin),
    ("cap", '∩', Class::Bin),
    ("wedge", '∧', Class::Bin),
    ("land", '∧', Class::Bin),
    ("vee", '∨', Class::Bin),
    ("lor", '∨', Class::Bin),
    ("setminus", '∖', Class::Bin),
    ("oplus", '⊕', Class::Bin),
    ("otimes", '⊗', Class::Bin),
    ("star", '⋆', Class::Bin),
    // ordinary symbols
    ("infty", '∞', Class::Ord),
    ("partial", '∂', Class::Ord),
    ("nabla", '∇', Class::Ord),
    ("forall", '∀', Class::Ord),
    ("exists", '∃', Class::Ord),
    ("neg", '¬', Class::Ord),
    ("lnot", '¬', Class::Ord),
    ("emptyset", '∅', Class::Ord),
    ("ell", 'ℓ', Class::Ord),
    ("hbar", 'ℏ', Class::Ord),
    ("prime", '′', Class::Ord),
    ("dots", '…', Class::Ord),
    ("ldots", '…', Class::Ord),
    ("cdots", '⋯', Class::Ord),
    ("vdots", '⋮', Class::Ord),
    ("ddots", '⋱', Class::Ord),
    ("angle", '∠', Class::Ord),
    ("top", '⊤', Class::Ord),
    ("bot", '⊥', Class::Ord),
    ("aleph", 'ℵ', Class::Ord),
    ("Re", 'ℜ', Class::Ord),
    ("Im", 'ℑ', Class::Ord),
    ("|", '‖', Class::Ord),
    ("backslash", '\\', Class::Ord),
    ("vert", '|', Class::Ord),
    ("Vert", '‖', Class::Ord),
    ("$", '$', Class::Ord),
    ("%", '%', Class::Ord),
    ("#", '#', Class::Ord),
    ("&", '&', Class::Ord),
    ("_", '_', Class::Ord),
    // delimiters
    ("{", '{', Class::Open),
    ("}", '}', Class::Close),
    ("lbrace", '{', Class::Open),
    ("rbrace", '}', Class::Close),
    ("langle", '⟨', Class::Open),
    ("rangle", '⟩', Class::Close),
    ("lfloor", '⌊', Class::Open),
    ("rfloor", '⌋', Class::Close),
    ("lceil", '⌈', Class::Open),
    ("rceil", '⌉', Class::Close),
    ("lvert", '|', Class::Open),
    ("rvert", '|', Class::Close),
    ("lVert", '‖', Class::Open),
    ("rVert", '‖', Class::Close),
    // punctuation
    ("colon", ':', Class::Punct),
];

/// Large operators: the name, the character, and whether its scripts go
/// above and below in display style.
const LARGE_OPS: &[(&str, char, bool)] = &[
    ("sum", '∑', true),
    ("prod", '∏', true),
    ("coprod", '∐', true),
    ("bigcup", '⋃', true),
    ("bigcap", '⋂', true),
    ("bigvee", '⋁', true),
    ("bigwedge", '⋀', true),
    ("bigoplus", '⨁', true),
    ("bigotimes", '⨂', true),
    ("int", '∫', false),
    ("iint", '∬', false),
    ("oint", '∮', false),
];

/// Operator names, set upright, and whether their scripts go above and
/// below in display style.
const OPERATOR_NAMES: &[(&str, bool)] = &[
    ("log", false),
    ("ln", false),
    ("lg", false),
    ("exp", false),
    ("sin", false),
    ("cos", false),
    ("tan", false),
    ("sec", false),
    ("csc", false),
    ("cot", false),
    ("arcsin", false),
    ("arccos", false),
    ("arctan", false),
    ("sinh", false),
    ("cosh", false),
    ("tanh", false),
    ("arg", false),
    ("deg", false),
    ("dim", false),
    ("hom", false),
    ("ker", false),
    ("det", true),
    ("gcd", true),
    ("Pr", true),
    ("lim", true),
    ("liminf", true),
    ("limsup", true),
    ("max", true),
    ("min", true),
    ("sup", true),
    ("inf", true),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Result<Vec<Noad>, Error> {
        super::parse(src, &[])
    }

    fn atoms(src: &str) -> Vec<Atom> {
        parse(src)
            .unwrap()
            .into_iter()
            .map(|n| match n {
                Noad::Atom(a) => a,
                other => panic!("expected an atom, got {other:?}"),
            })
            .collect()
    }

    fn chars(src: &str) -> Vec<(char, Class)> {
        atoms(src)
            .into_iter()
            .map(|a| match a.nucleus {
                Nucleus::Char(c) => (c, a.class),
                other => panic!("expected a character, got {other:?}"),
            })
            .collect()
    }

    fn err(src: &str) -> Error {
        parse(src).unwrap_err()
    }

    #[test]
    fn letters_are_italic_and_symbols_take_their_class() {
        assert_eq!(
            chars(r"x - 2 \le \alpha \Gamma"),
            [
                ('𝑥', Class::Ord),
                ('−', Class::Bin),
                ('2', Class::Ord),
                ('≤', Class::Rel),
                ('𝛼', Class::Ord),
                ('Γ', Class::Ord),
            ]
        );
        assert_eq!(chars("h")[0].0, 'ℎ');
    }

    #[test]
    fn scripts_attach_to_the_atom_before_them_or_to_an_empty_one() {
        let a = &atoms("x_i^{2k}")[0];
        assert_eq!(a.sub.as_ref().unwrap().len(), 1);
        assert_eq!(a.sup.as_ref().unwrap().len(), 2);
        let a = &atoms("{x^a}^b")[0];
        assert!(matches!(&a.nucleus, Nucleus::Group(g) if g.len() == 1));
        assert!(a.sup.is_some());
        let a = &atoms("^2")[0];
        assert_eq!(a.nucleus, Nucleus::Empty);
        assert!(a.sup.is_some());
    }

    #[test]
    fn primes_are_superscripts() {
        let a = &atoms("f''")[0];
        assert_eq!(a.sup.as_ref().unwrap().len(), 2);
        assert_eq!(err("f'^2").message[..8], *"a second");
    }

    #[test]
    fn commands_take_braced_or_single_arguments() {
        let [frac, sqrt] = &atoms(r"\frac12 \sqrt[3]{x+1}")[..] else {
            panic!("expected two atoms");
        };
        assert!(matches!(&frac.nucleus, Nucleus::Frac(n, d) if n.len() == 1 && d.len() == 1));
        match &sqrt.nucleus {
            Nucleus::Sqrt { index, radicand } => {
                assert_eq!(index.as_ref().unwrap().len(), 1);
                assert_eq!(radicand.len(), 3);
            }
            other => panic!("expected a radical, got {other:?}"),
        }
    }

    #[test]
    fn left_and_right_fence_a_list_and_dot_is_no_delimiter() {
        let a = &atoms(r"\left\lceil x \right.")[0];
        assert_eq!(a.class, Class::Inner);
        assert_eq!(
            a.nucleus,
            Nucleus::Fenced {
                left: Some('⌈'),
                body: parse("x").unwrap(),
                right: None,
            }
        );
    }

    #[test]
    fn operators_know_whether_they_take_limits() {
        let ops = atoms(r"\sum \int \log \lim \int\limits \sum\nolimits");
        let limits: Vec<Limits> = ops.iter().map(|a| a.limits).collect();
        use Limits::{Always, Display, Never};
        assert_eq!(limits, [Display, Never, Never, Display, Always, Never]);
        assert!(ops.iter().all(|a| a.class == Class::Op));
        assert_eq!(ops[2].nucleus, Nucleus::Text("log".into(), Face::Regular));
    }

    #[test]
    fn text_keeps_its_spaces_and_mathrm_drops_them() {
        let [text, rm] = &atoms(r"\text{for all} \mathrm{d x}")[..] else {
            panic!("expected two atoms");
        };
        assert_eq!(text.nucleus, Nucleus::Text("for all".into(), Face::Regular));
        assert_eq!(rm.nucleus, Nucleus::Text("dx".into(), Face::Regular));
        let a = &atoms(r"\text{a \& b}")[0];
        assert_eq!(a.nucleus, Nucleus::Text("a & b".into(), Face::Regular));
    }

    #[test]
    fn styles_and_spaces_are_items_of_the_list() {
        assert_eq!(
            parse(r"\displaystyle \, \quad ~").unwrap(),
            [
                Noad::Style(Style::Display),
                Noad::Space(3.0),
                Noad::Space(18.0),
                Noad::Space(6.0),
            ]
        );
    }

    fn group_chars(src: &str) -> Vec<char> {
        let Nucleus::Group(group) = &atoms(src)[0].nucleus else {
            panic!("expected a group");
        };
        group
            .iter()
            .map(|n| match n {
                Noad::Atom(Atom {
                    nucleus: Nucleus::Char(c),
                    ..
                }) => *c,
                other => panic!("expected a character, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn alphabets_change_letters_and_digits_inside_their_argument_only() {
        assert_eq!(group_chars(r"\mathbf{a1}"), ['𝐚', '𝟏']);
        assert_eq!(group_chars(r"\mathbb R"), ['ℝ']);
        assert_eq!(group_chars(r"\mathcal{LB}"), ['ℒ', 'ℬ']);
        assert_eq!(group_chars(r"\mathit x"), ['𝑥']);
        assert_eq!(atoms(r"\mathbf{a} a")[1].nucleus, Nucleus::Char('𝑎'));
    }

    #[test]
    fn mistakes_say_what_is_wrong_and_where() {
        let e = err(r"x + \foo{y}");
        assert_eq!(e.message, "`\\foo` is not a command falx knows");
        assert_eq!(e.span, 4..8);
        assert!(err("x^1^2").message.starts_with("a second superscript"));
        assert_eq!(err("x^1^2").span, 3..4);
        assert_eq!(err("a{x"), Error::new("a `{` is never closed", 1..2));
        assert_eq!(err("x}"), Error::new("a `}` closes no `{`", 1..2));
        assert_eq!(
            err(r"\left( x"),
            Error::new("a `\\left` has no `\\right`", 0..5)
        );
        assert_eq!(
            err(r"x \right)"),
            Error::new("a `\\right` has no `\\left`", 2..8)
        );
        assert_eq!(
            err(r"\left x \right)"),
            Error::new("`x` is not a delimiter", 6..7)
        );
        assert_eq!(
            err(r"\frac{a}"),
            Error::new("an argument is missing at the end of the formula", 8..8)
        );
        assert_eq!(
            err(r"x \limits"),
            Error::new("`\\limits` follows no operator", 2..9)
        );
    }

    #[test]
    fn spans_are_bytes_not_characters() {
        assert_eq!(err("é").span, 0..2);
        assert_eq!(err("x \\text{\u{4e2d}}").span, 8..11);
    }

    #[test]
    fn what_latex_would_reject_is_an_error() {
        for src in [
            "a & b",
            "50%",
            "$x$",
            "#1",
            r"\\",
            r"\/",
            r"\varnothing",
            r"x \right",
            r"\text{\alpha}",
            r"\text{a$b}",
            r"\text x",
            r"\frac{a}",
            r"x^\left(",
            "x^",
            r"\",
            r"\mathbf",
        ] {
            assert!(parse(src).is_err(), "{src:?} parsed");
        }
    }

    #[test]
    fn upright_greek_is_the_plain_greek_character() {
        assert_eq!(
            chars(r"\upalpha \Upgamma \upvarepsilon \alpha"),
            [
                ('α', Class::Ord),
                ('Γ', Class::Ord),
                ('ε', Class::Ord),
                ('𝛼', Class::Ord),
            ]
        );
        assert_eq!(package("upalpha"), Some("upgreek"));
        assert_eq!(package("alpha"), None);
    }

    #[test]
    fn sans_mono_and_bold_italic_alphabets() {
        assert_eq!(group_chars(r"\mathsf{aZ1}"), ['𝖺', '𝖹', '𝟣']);
        assert_eq!(group_chars(r"\mathtt{aZ1}"), ['𝚊', '𝚉', '𝟷']);
        assert_eq!(group_chars(r"\boldsymbol{aZ1}"), ['𝒂', '𝒁', '𝟏']);
        assert_eq!(group_chars(r"\boldsymbol{\alpha\Gamma}"), ['𝜶', '𝜞']);
        assert_eq!(atoms(r"\mathtt{a} a")[1].nucleus, Nucleus::Char('𝑎'));
    }

    #[test]
    fn text_commands_choose_their_face() {
        let faces: Vec<_> = atoms(r"\text{a} \textrm{b} \textbf{c} \textit{d} \texttt{e}")
            .into_iter()
            .map(|a| a.nucleus)
            .collect();
        assert_eq!(
            faces,
            [
                Nucleus::Text("a".into(), Face::Regular),
                Nucleus::Text("b".into(), Face::Regular),
                Nucleus::Text("c".into(), Face::Bold),
                Nucleus::Text("d".into(), Face::Italic),
                Nucleus::Text("e".into(), Face::Mono),
            ]
        );
        let a = &atoms(r"\texttt{a\_b \& c}")[0];
        assert_eq!(a.nucleus, Nucleus::Text("a_b & c".into(), Face::Mono));
    }

    #[test]
    fn mod_commands_make_the_word_and_its_spaces() {
        let [bmod] = &atoms(r"\bmod")[..] else {
            panic!("expected one atom");
        };
        assert_eq!(bmod.class, Class::Bin);
        let [pmod] = &atoms(r"\pmod{n}")[..] else {
            panic!("expected one atom");
        };
        let Nucleus::Group(list) = &pmod.nucleus else {
            panic!("expected a group");
        };
        // space, `(`, `mod`, space, `n`, `)`
        assert_eq!(list.len(), 6);
        let Nucleus::Group(list) = &atoms(r"\mod 2")[0].nucleus else {
            panic!("expected a group");
        };
        assert_eq!(list.len(), 4);
    }

    #[test]
    fn a_typed_character_is_the_command_it_stands_for() {
        assert_eq!(
            chars("\u{3b1} \u{3b2} \u{393} \u{2264} \u{2265} \u{d7} \u{b7} \u{2192} \u{2208}"),
            chars(r"\alpha \beta \Gamma \le \ge \times \cdot \to \in")
        );
        assert_eq!(chars("a\u{2192}b")[1], ('\u{2192}', Class::Rel));
    }

    #[test]
    fn a_typed_minus_sign_is_an_error_that_names_the_hyphen() {
        assert!(err("x \u{2212} y").message.ends_with("write `-`"));
    }

    #[test]
    fn a_typed_character_with_no_command_is_an_error() {
        let e = err("x \u{e9}");
        assert_eq!(e.span, 2..4);
        assert!(e.message.contains("not a character falx knows"));
    }

    #[test]
    fn every_non_ascii_character_of_the_tables_reads_as_its_command() {
        let typed = GREEK
            .iter()
            .map(|g| g.1)
            .chain(SYMBOLS.iter().map(|s| s.1))
            .chain(LARGE_OPS.iter().map(|op| op.1))
            .filter(|c| !c.is_ascii());
        for c in typed {
            let name = command_for(c).unwrap_or_else(|| panic!("{c} has no command"));
            let typed = parse(&c.to_string()).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert_eq!(typed, parse(&format!(r"\{name}")).unwrap(), "{c}");
        }
    }

    #[test]
    fn every_command_in_the_tables_parses_and_lays_out_with_glyphs() {
        let fonts = crate::fonts::Fonts::embedded();
        for name in command_names() {
            let src = format!(r"\{name} x");
            for display in [false, true] {
                let set = crate::math::layout(&fonts, &src, &[], display, 10.0)
                    .unwrap_or_else(|e| panic!("{src}: {e}"));
                assert!(set.width > 0.0, "{src}");
                assert!(set.glyphs.iter().all(|g| g.id != 0), "{src} uses .notdef");
            }
        }
    }

    fn array(src: &str) -> Array {
        let mut noads = parse(src).unwrap();
        let Some(Noad::Atom(atom)) = noads.pop() else {
            panic!("expected an atom in {src}");
        };
        match atom.nucleus {
            Nucleus::Array(array) => array,
            Nucleus::Fenced { mut body, .. } => match body.pop() {
                Some(Noad::Atom(Atom {
                    nucleus: Nucleus::Array(array),
                    ..
                })) => array,
                other => panic!("expected an array, got {other:?}"),
            },
            other => panic!("expected an array, got {other:?}"),
        }
    }

    #[test]
    fn an_array_has_the_columns_and_rules_of_its_spec() {
        let a = array(r"\begin{array}{l|cr} a & b & c \\ d & e & f \end{array}");
        assert_eq!(a.kind, Kind::Array);
        assert_eq!(a.columns, [Align::Left, Align::Center, Align::Right]);
        assert_eq!(a.rules, [false, true, false, false]);
        assert_eq!(a.rows.len(), 2);
        assert!(a.rows.iter().all(|row| row.len() == 3));
    }

    #[test]
    fn a_row_break_before_the_end_starts_no_row() {
        let a = array(r"\begin{matrix} a & b \\ c & d \\ \end{matrix}");
        assert_eq!(a.rows.len(), 2);
        assert_eq!(a.columns.len(), 2);
    }

    #[test]
    fn matrices_and_cases_are_fenced_by_their_names() {
        let fenced = |src| match &parse(src).unwrap()[..] {
            [
                Noad::Atom(Atom {
                    nucleus: Nucleus::Fenced { left, right, .. },
                    ..
                }),
            ] => (*left, *right),
            other => panic!("expected one fenced atom, got {other:?}"),
        };
        let pmatrix = fenced(r"\begin{pmatrix} a \end{pmatrix}");
        assert_eq!(pmatrix, (Some('('), Some(')')));
        let bmatrix = fenced(r"\begin{bmatrix} a \end{bmatrix}");
        assert_eq!(bmatrix, (Some('['), Some(']')));
        let vmatrix = fenced(r"\begin{vmatrix} a \end{vmatrix}");
        assert_eq!(vmatrix, (Some('|'), Some('|')));
        let cases = fenced(r"\begin{cases} a & b \end{cases}");
        assert_eq!(cases, (Some('{'), None));
        let columns = array(r"\begin{cases} a \end{cases}").columns;
        assert_eq!(columns, [Align::Left; 2]);
    }

    #[test]
    fn the_left_cells_of_an_alignment_start_with_an_empty_atom() {
        let a = array(r"\begin{aligned} a &= b & c &= d \end{aligned}");
        let aligns = [Align::Right, Align::Left, Align::Right, Align::Left];
        assert_eq!(a.columns, aligns);
        let row = &a.rows[0];
        assert_ne!(row[0][0], empty());
        assert_eq!(row[1][0], empty());
        assert_eq!(row[3][0], empty());
    }

    #[test]
    fn a_wrong_environment_or_row_is_an_error() {
        let message = |src| err(src).message;
        assert_eq!(
            message(r"\begin{cases} a & b & c \end{cases}"),
            "a row of `cases` has 3 cells, and the environment has 2 columns"
        );
        assert_eq!(
            message(r"\begin{array}{cc} a & b & c \end{array}"),
            "a row of `array` has 3 cells, and the environment has 2 columns"
        );
        assert_eq!(
            message(r"\begin{matrix} a \end{cases}"),
            "`\\end{cases}` closes `\\begin{matrix}`"
        );
        assert_eq!(
            message(r"\begin{tabbing} a \end{tabbing}"),
            "falx does not know the math environment `tabbing`"
        );
        assert_eq!(message(r"\begin{matrix} a"), "a `\\begin` has no `\\end`");
        assert_eq!(
            message(r"\begin{array}{p} a \end{array}"),
            "falx reads the column types `l`, `c`, `r` and `|`, not `p`"
        );
        assert_eq!(message(r"a & b"), "`&` is not valid in math; write `\\&`");
        assert_eq!(message(r"a \\ b"), "`\\\\` is not a command falx knows");
        assert_eq!(message(r"a \end{x}"), "an `\\end` has no `\\begin`");
        assert_eq!(
            message(r"{ \begin{matrix} a & b \end{matrix} & c }"),
            "`&` is not valid in math; write `\\&`"
        );
    }

    #[test]
    fn a_group_that_begins_is_spliced_into_the_list() {
        let spliced = parse(r"a \begingroup b c \endgroup d").unwrap();
        assert_eq!(spliced, parse("abcd").unwrap());
        assert_eq!(
            err(r"\begingroup a").message,
            "a `\\begingroup` has no `\\endgroup`"
        );
        assert_eq!(
            err(r"a \endgroup").message,
            "an `\\endgroup` has no `\\begingroup`"
        );
    }

    #[test]
    fn mkern_is_a_space_in_mu() {
        assert_eq!(parse(r"a\mkern18mu b").unwrap()[1], Noad::Space(18.0));
        assert_eq!(parse(r"\mkern-3mu").unwrap(), [Noad::Space(-3.0)]);
        assert_eq!(parse(r"\mkern -3.5mu").unwrap(), [Noad::Space(-3.5)]);
        assert_eq!(
            err(r"\mkern3pt").message,
            "falx reads `\\mkern` in `mu` only"
        );
        assert_eq!(
            err(r"\mkern mu").message,
            "`\\mkern` takes a number of mu, as `\\mkern3mu`"
        );
    }

    #[test]
    fn mathop_and_operatorname_star_take_display_limits() {
        let ops =
            atoms(r"\mathop{ab}\limits \mathop{c}\nolimits \operatorname*{d} \operatorname{e}");
        let limits: Vec<Limits> = ops.iter().map(|a| a.limits).collect();
        let expected = [
            Limits::Always,
            Limits::Never,
            Limits::Display,
            Limits::Never,
        ];
        assert_eq!(limits, expected);
        assert!(ops.iter().all(|a| a.class == Class::Op));
        assert_eq!(parse(r"\ensuremath{x}").unwrap(), parse("{x}").unwrap());
    }

    #[test]
    fn rows_split_at_a_row_break_outside_groups_and_environments() {
        let rows = |src: &str| {
            split_rows(src)
                .unwrap()
                .into_iter()
                .map(|r| src[r].trim().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(r"a &= b \\ c &= d \\"), ["a &= b", "c &= d"]);
        assert_eq!(rows("a"), ["a"]);
        assert_eq!(
            rows(r"\begin{cases} x \\ y \end{cases} \\ {a \\ b} \\ z"),
            [r"\begin{cases} x \\ y \end{cases}", r"{a \\ b}", "z"]
        );
        assert_eq!(rows(r"a \{ \\ b"), [r"a \{", "b"]);
        assert_eq!(
            split_rows(r"a \\[2pt] b").unwrap_err().message,
            "a `[` after `\\\\` is read as a length; falx does not read one"
        );
    }

    #[test]
    fn the_cells_of_a_row_split_at_ampersands() {
        let cells = cells(r"a &= b & c", true, &[]).unwrap();
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[1][0], empty());
        assert_eq!(cells[2].len(), 1);
    }

    #[test]
    fn amsmath_is_the_package_of_its_environments() {
        assert_eq!(environment_package("pmatrix"), Some("amsmath"));
        assert_eq!(environment_package("array"), None);
    }

    #[test]
    fn the_new_alphabets_and_faces_lay_out_with_glyphs() {
        let fonts = crate::fonts::Fonts::embedded();
        for src in [
            r"\mathsf{AZaz09} \mathtt{AZaz09} \boldsymbol{AZaz09\alpha\Gamma}",
            r"\text{a} \textrm{a} \textbf{a} \textit{a} \texttt{a\_1}",
            r"\mathtt{GLY}_{\mathtt{x}} \operatorname{tr} a \bmod b \pmod{p} \mod q",
        ] {
            let set = crate::math::layout(&fonts, src, &[], false, 10.0).unwrap();
            assert!(set.glyphs.iter().all(|g| g.id != 0), "{src} uses .notdef");
        }
    }

    fn table(list: &[(&str, &str)]) -> Vec<Constant> {
        list.iter()
            .map(|(name, value)| Constant {
                name: name.to_string(),
                value: value.to_string(),
                start: 0,
            })
            .collect()
    }

    #[test]
    fn a_constant_reads_its_value_in_place() {
        let constants = table(&[("ith", r"\texttt{i}^\texttt{th}"), ("R", r"\mathbb{R}")]);
        let with = |src| super::parse(src, &constants).unwrap();
        assert_eq!(with(r"\ith"), parse(r"\texttt{i}^\texttt{th}").unwrap());
        assert_eq!(with(r"x \R^2"), parse(r"x \mathbb{R}^2").unwrap());
        assert_eq!(with(r"\frac\R2"), parse(r"\frac{\mathbb{R}}2").unwrap());
        assert_eq!(with(r"\mathbf{\R}"), parse(r"\mathbf{\mathbb{R}}").unwrap());
        assert_eq!(with(r"\R{}^2"), parse(r"\mathbb{R}{}^2").unwrap());
    }

    #[test]
    fn a_value_uses_only_the_constants_before_it() {
        let constants = table(&[("a", "x"), ("b", r"\a + y"), ("c", r"\d"), ("d", "z")]);
        assert_eq!(
            super::parse(r"\b", &constants).unwrap(),
            parse("x + y").unwrap()
        );
        let e = super::parse(r"q \c", &constants).unwrap_err();
        assert_eq!(e.message, r"`\d` is not a command falx knows");
        assert_eq!((e.span, e.constant), (0..2, Some((2, 2..4))));
    }

    #[test]
    fn an_error_in_a_value_names_the_value_and_the_outermost_use() {
        let constants = table(&[("a", r"x \foo"), ("b", r"y + \a")]);
        let e = super::parse(r"1 + \b", &constants).unwrap_err();
        assert_eq!(e.message, r"`\foo` is not a command falx knows");
        assert_eq!((e.span, e.constant), (2..6, Some((0, 4..6))));
        let e = cells(r"a &= \b", true, &constants).unwrap_err();
        assert_eq!(e.constant, Some((0, 5..7)));
    }

    #[test]
    fn every_name_the_parser_knows_is_a_command() {
        for name in STRUCTURE
            .iter()
            .filter(|n| !matches!(**n, "label" | "nonumber" | "notag"))
        {
            let src = format!(r"\{name}");
            if let Err(e) = parse(&src) {
                assert!(!e.message.contains("is not a command falx knows"), "{name}");
            }
            assert!(knows(name));
        }
        assert!(knows("alpha") && knows("sum") && knows("text") && knows("le"));
        assert!(!knows("tool"));
    }
}
