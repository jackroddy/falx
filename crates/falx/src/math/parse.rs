//! The subset of LaTeX math that falx reads, parsed into a list of
//! atoms in the sense of *The TeXbook*, chapter 17.
//!
//! The parser accepts only what pdflatex with amsmath accepts. A command it
//! does not know is an error.

use std::borrow::Cow;
use std::ops::Range;

use super::Error;
use crate::fonts::Face;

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
    /// Whether, in display style, the scripts go above and below.
    pub limits: bool,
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
}

impl Atom {
    fn new(class: Class, nucleus: Nucleus) -> Self {
        Atom {
            class,
            nucleus,
            sup: None,
            sub: None,
            limits: false,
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

/// `src`, LaTeX math, as a list of noads.
pub fn parse(src: &str) -> Result<Vec<Noad>, Error> {
    let mut parser = Parser {
        src,
        at: 0,
        alphabet: Alphabet::Default,
    };
    parser.list(End::Eof, 0..0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Eof,
    Brace,
    /// The `]` closing the index of `\sqrt[n]`.
    Bracket,
    Right,
}

struct Parser<'a> {
    src: &'a str,
    /// A byte offset into `src`, always on a character boundary.
    at: usize,
    alphabet: Alphabet,
}

fn prime() -> Noad {
    Noad::Atom(Atom::new(Class::Ord, Nucleus::Char('\u{2032}')))
}

impl Parser<'_> {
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
                    End::Brace => "a `{` is never closed",
                    End::Bracket => "the `[` of a `\\sqrt` is never closed",
                    End::Right => "a `\\left` has no `\\right`",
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
                        "limits" | "nolimits" => match out.last_mut() {
                            Some(Noad::Atom(a)) if a.class == Class::Op => {
                                a.limits = name == "limits";
                            }
                            _ => {
                                return Err(Error::new(
                                    format!("`\\{name}` follows no operator"),
                                    span,
                                ));
                            }
                        },
                        _ => out.push(self.command(&name, span)?),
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

    /// `c` as it is typed, as an atom. `span` is where it was.
    fn char_noad(&mut self, c: char, span: Range<usize>) -> Result<Noad, Error> {
        if c == '~' {
            return Ok(Noad::Space(6.0));
        }
        let (c, class) = match c {
            '+' => ('+', Class::Bin),
            '-' | '\u{2212}' => ('\u{2212}', Class::Bin),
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
                return match unicode_command(c) {
                    Some(name) => self.command(name, span),
                    None => {
                        let message = format!("`{c}` is not a character falx knows in math");
                        Err(Error::new(message, span))
                    }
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
            "text" | "textrm" | "textbf" | "textit" | "texttt" => {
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
                let text = self.raw_argument(name)?.replace(' ', "");
                atom(Class::Op, Nucleus::Text(text, Face::Regular))
            }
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
                    op.limits = limits;
                    return Ok(Noad::Atom(op));
                }
                if let Some(&(_, limits)) = OPERATOR_NAMES.iter().find(|op| op.0 == name) {
                    let mut op = Atom::new(Class::Op, Nucleus::Text(name.into(), Face::Regular));
                    op.limits = limits;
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
    UPGREEK.iter().any(|g| g.0 == name).then_some("upgreek")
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

/// The command that sets the non-ASCII character `c`, which LaTeX reads
/// without a Unicode setup only in this form.
fn unicode_command(c: char) -> Option<&'static str> {
    if c == '\u{b7}' {
        return Some("cdot");
    }
    let greek = GREEK.iter().find(|g| g.1 == c).map(|g| g.0);
    let symbol = SYMBOLS.iter().find(|s| s.1 == c).map(|s| s.0);
    let operator = LARGE_OPS.iter().find(|op| op.1 == c).map(|op| op.0);
    greek.or(symbol).or(operator)
}

/// `src` with each non-ASCII character that falx reads written as its
/// command, so that pdflatex reads it too.
pub fn ascii_form(src: &str) -> Cow<'_, str> {
    if src.is_ascii() {
        return Cow::Borrowed(src);
    }
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{2212}' {
            out.push('-');
        } else if !c.is_ascii()
            && let Some(name) = unicode_command(c)
        {
            out.push('\\');
            out.push_str(name);
            // a letter after the name would read as part of it
            if chars.peek().is_some_and(char::is_ascii_alphabetic) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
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
        let limits: Vec<bool> = ops.iter().map(|a| a.limits).collect();
        assert_eq!(limits, [true, false, false, true, true, false]);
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
        assert_eq!(err(r"x \text{é}").span, 8..10);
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
    fn typed_unicode_is_the_command_it_stands_for() {
        assert_eq!(
            chars("α β Γ ≤ ≥ × · → ∈"),
            chars(r"\alpha \beta \Gamma \le \ge \times \cdot \to \in")
        );
        assert_eq!(chars("x − y"), chars("x - y"));
        assert_eq!(chars("a→b")[1], ('→', Class::Rel));
        let e = err("x \u{e9}");
        assert_eq!(e.span, 2..4);
        assert!(e.message.contains("not a character falx knows"));
    }

    #[test]
    fn ascii_form_writes_commands_and_keeps_names_apart_from_letters() {
        assert_eq!(ascii_form("x+y"), "x+y");
        assert_eq!(ascii_form("αx+β"), r"\alpha x+\beta");
        assert_eq!(ascii_form("a≤b"), r"a\le b");
        assert_eq!(ascii_form("a ≤ 2"), r"a \le 2");
        assert_eq!(ascii_form("a−b"), "a-b");
        assert_eq!(ascii_form("∑_i"), r"\sum_i");
        for src in ["αx+β", "a ≤ b·c → d ∈ S", "∑_{i}^n x_i ≥ −1"] {
            assert_eq!(parse(&ascii_form(src)), parse(src), "{src}");
        }
    }

    #[test]
    fn every_non_ascii_character_of_the_tables_has_a_command() {
        let typed = GREEK
            .iter()
            .map(|g| g.1)
            .chain(SYMBOLS.iter().map(|s| s.1))
            .chain(LARGE_OPS.iter().map(|op| op.1))
            .filter(|c| !c.is_ascii());
        for c in typed {
            let name = unicode_command(c).unwrap_or_else(|| panic!("{c} has no command"));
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
                let set = crate::math::layout(&fonts, &src, display, 10.0)
                    .unwrap_or_else(|e| panic!("{src}: {e}"));
                assert!(set.width > 0.0, "{src}");
                assert!(set.glyphs.iter().all(|g| g.id != 0), "{src} uses .notdef");
            }
        }
    }

    #[test]
    fn the_new_alphabets_and_faces_lay_out_with_glyphs() {
        let fonts = crate::fonts::Fonts::embedded();
        for src in [
            r"\mathsf{AZaz09} \mathtt{AZaz09} \boldsymbol{AZaz09\alpha\Gamma}",
            r"\text{a} \textrm{a} \textbf{a} \textit{a} \texttt{a\_1}",
            r"\mathtt{GLY}_{\mathtt{x}} \operatorname{tr} a \bmod b \pmod{p} \mod q",
        ] {
            let set = crate::math::layout(&fonts, src, false, 10.0).unwrap();
            assert!(set.glyphs.iter().all(|g| g.id != 0), "{src} uses .notdef");
        }
    }
}
