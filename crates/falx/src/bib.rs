//! BibTeX files read into entries, and the text of their fields.

use crate::lang::Error;

/// An entry of a `.bib` file, such as `@article{key, ...}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The entry type in lower case, such as `article`.
    pub kind: String,
    pub key: String,
    /// The fields in file order.
    pub fields: Vec<Field>,
}

impl Entry {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.as_str())
    }
}

/// A field of an entry, or the value of a `@string` macro.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The name in lower case.
    pub name: String,
    /// The text between the delimiters, with `@string` macros expanded
    /// and pieces joined by `#`. Braces inside it are kept.
    pub value: String,
    /// Where each piece of `value` starts in it, and the byte offset in
    /// the file it was copied from, in order.
    pub sources: Vec<(usize, usize)>,
}

impl Field {
    /// The byte offset in the file of the byte at `at` in `value`.
    pub fn offset(&self, at: usize) -> usize {
        match self.sources.iter().rev().find(|(start, _)| *start <= at) {
            Some((start, from)) => from + at - start,
            None => 0,
        }
    }
}

const MONTHS: [(&str, &str); 12] = [
    ("jan", "January"),
    ("feb", "February"),
    ("mar", "March"),
    ("apr", "April"),
    ("may", "May"),
    ("jun", "June"),
    ("jul", "July"),
    ("aug", "August"),
    ("sep", "September"),
    ("oct", "October"),
    ("nov", "November"),
    ("dec", "December"),
];

/// Read the entries of a `.bib` file. Text outside an entry is a
/// comment, as are `@comment` entries. An error's span is a byte range
/// of `text`.
pub fn parse(text: &str) -> Result<Vec<Entry>, Error> {
    let mut parser = Parser {
        text,
        at: 0,
        strings: MONTHS
            .iter()
            .map(|(name, value)| Field {
                name: name.to_string(),
                value: value.to_string(),
                sources: Vec::new(),
            })
            .collect(),
    };
    let mut entries = Vec::new();
    while let Some(i) = parser.text[parser.at..].find('@') {
        parser.at += i + 1;
        if let Some(entry) = parser.entry()? {
            entries.push(entry);
        }
    }
    Ok(entries)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// The `@string` macros.
    strings: Vec<Field>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn error(&self, message: impl Into<String>) -> Error {
        let end = self.text[self.at..]
            .chars()
            .next()
            .map_or(self.at, |c| self.at + c.len_utf8());
        Error::new(message, self.at..end)
    }

    /// A run of bytes up to one that `stop` names.
    fn word(&mut self, stop: impl Fn(u8) -> bool) -> &'a str {
        let start = self.at;
        while self.peek().is_some_and(|b| !stop(b)) {
            self.at += 1;
        }
        &self.text[start..self.at]
    }

    fn entry(&mut self) -> Result<Option<Entry>, Error> {
        self.skip_space();
        let kind = self.word(|b| !b.is_ascii_alphabetic()).to_ascii_lowercase();
        if kind.is_empty() {
            return Err(self.error("an entry type such as `article` goes after `@`"));
        }
        if kind == "comment" {
            return Ok(None);
        }
        self.skip_space();
        let close = match self.peek() {
            Some(b'{') => b'}',
            Some(b'(') => b')',
            _ => return Err(self.error(format!("`@{kind}` is followed by `{{` or `(`"))),
        };
        let open = self.at;
        self.at += 1;
        match kind.as_str() {
            "preamble" => {
                let mut ignored = Field {
                    name: String::new(),
                    value: String::new(),
                    sources: Vec::new(),
                };
                self.value(&mut ignored)?;
                self.finish(close, open)?;
                Ok(None)
            }
            "string" => {
                self.skip_space();
                let field = self.field()?;
                self.strings.push(field);
                self.finish(close, open)?;
                Ok(None)
            }
            _ => {
                self.skip_space();
                let key = self.word(|b| b == b',' || b == close).trim().to_string();
                if key.is_empty() {
                    return Err(self.error(format!("`@{kind}` needs a key")));
                }
                let mut fields = Vec::new();
                while self.peek() == Some(b',') {
                    self.at += 1;
                    self.skip_space();
                    if self.peek() == Some(close) {
                        break;
                    }
                    fields.push(self.field()?);
                    self.skip_space();
                }
                self.finish(close, open)?;
                Ok(Some(Entry { kind, key, fields }))
            }
        }
    }

    fn finish(&mut self, close: u8, open: usize) -> Result<(), Error> {
        self.skip_space();
        if self.peek() == Some(close) {
            self.at += 1;
            return Ok(());
        }
        if self.peek().is_none() {
            return Err(Error::new("this entry is never closed", open..open + 1));
        }
        Err(self.error(format!("expected `,` or `{}` here", close as char)))
    }

    fn field_name(&mut self) -> Result<String, Error> {
        let name = self
            .word(|b| b.is_ascii_whitespace() || matches!(b, b'=' | b',' | b'{' | b'}'))
            .to_ascii_lowercase();
        if name.is_empty() {
            return Err(self.error("a field name goes here"));
        }
        Ok(name)
    }

    // `name = value`
    fn field(&mut self) -> Result<Field, Error> {
        let name = self.field_name()?;
        self.skip_space();
        if self.peek() != Some(b'=') {
            return Err(self.error("expected `=` after the field name"));
        }
        self.at += 1;
        let mut field = Field {
            name,
            value: String::new(),
            sources: Vec::new(),
        };
        self.value(&mut field)?;
        Ok(field)
    }

    // pieces joined by `#`, added to `field`
    fn value(&mut self, field: &mut Field) -> Result<(), Error> {
        loop {
            self.skip_space();
            self.piece(field)?;
            self.skip_space();
            if self.peek() != Some(b'#') {
                return Ok(());
            }
            self.at += 1;
        }
    }

    fn piece(&mut self, field: &mut Field) -> Result<(), Error> {
        let start = self.at;
        let (from, text) = match self.peek() {
            Some(b'{') => (start + 1, self.delimited(b'}')?),
            Some(b'"') => (start + 1, self.delimited(b'"')?),
            Some(b) if b.is_ascii_digit() => (start, self.word(|b| !b.is_ascii_digit())),
            Some(b) if b.is_ascii_alphabetic() => {
                let name = self
                    .word(|b| b.is_ascii_whitespace() || matches!(b, b',' | b'#' | b'}' | b')'))
                    .to_ascii_lowercase();
                // a later definition replaces an earlier one
                let Some(string) = self.strings.iter().rev().find(|s| s.name == name) else {
                    return Err(Error::new(
                        format!("no `@string` defines `{name}`"),
                        start..self.at,
                    ));
                };
                let len = field.value.len();
                field.value.push_str(&string.value);
                if string.sources.is_empty() {
                    // a month has no text in the file, so it
                    // points at the name that wrote it
                    field.sources.push((len, start));
                } else {
                    let sources = string.sources.iter().map(|(at, from)| (len + at, *from));
                    field.sources.extend(sources);
                }
                return Ok(());
            }
            _ => {
                return Err(
                    self.error("a value goes here: `{...}`, `\"...\"`, a number or a macro")
                );
            }
        };
        field.sources.push((field.value.len(), from));
        field.value.push_str(text);
        Ok(())
    }

    // the text up to the `close` that matches the delimiter at the
    // cursor, with braces inside balanced
    fn delimited(&mut self, close: u8) -> Result<&'a str, Error> {
        let open = self.at;
        self.at += 1;
        let start = self.at;
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            match b {
                b'{' => depth += 1,
                b'}' if depth > 0 => depth -= 1,
                b if b == close && depth == 0 => {
                    self.at += 1;
                    return Ok(&self.text[start..self.at - 1]);
                }
                _ => {}
            }
            self.at += 1;
        }
        Err(Error::new(
            format!(
                "this `{}` is never closed",
                self.text.as_bytes()[open] as char
            ),
            open..open + 1,
        ))
    }
}

/// A value as plain text: braces dropped, accents and escapes turned
/// into the characters they write, `--` into a dash, quotes typed as
/// `` ` ``, `'` and `"` curled, and runs of space into one. With
/// `sentence_case`, the value is in the case that `change.case$` sets
/// with `"t"`.
pub fn text(value: &str, sentence_case: bool) -> String {
    match sentence_case {
        true => convert(value, Case::Title),
        false => convert(value, Case::Keep),
    }
}

/// A value as [`text`] gives it, in the case that `change.case$` sets
/// with `"l"`.
pub(crate) fn lower(value: &str) -> String {
    convert(value, Case::Lower)
}

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Keep,
    Title,
    Lower,
}

fn convert(value: &str, case: Case) -> String {
    let chars: Vec<char> = value.trim().chars().collect();
    let mut out = String::new();
    let mut depth = 0usize;
    // `change.case$` keeps the case of the first character and of one
    // that follows a colon and white space, and lowers the rest outside
    // braces. it also lowers the letters of a special character, a
    // group that opens with a backslash at the outer level
    let mut prev_colon = false;
    let mut special = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let keeps = match case {
            Case::Keep => true,
            Case::Title => i == 0 || prev_colon && chars[i - 1].is_whitespace(),
            Case::Lower => false,
        };
        let lowers = special || depth == 0 && !keeps;
        i += 1;
        match c {
            '{' => {
                depth += 1;
                if depth == 1 && chars.get(i) == Some(&'\\') {
                    special = !keeps;
                }
                prev_colon = false;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    special = false;
                }
                prev_colon = false;
            }
            '\\' => {
                let (written, used) = escape(&chars[i..]);
                i += used;
                // the letters after the backslash are never the first
                // character, so an escape at the outer level is lowered
                match special || depth == 0 && case != Case::Keep {
                    true => out.extend(written.chars().flat_map(char::to_lowercase)),
                    false => out.push_str(&written),
                }
                if depth == 0 {
                    prev_colon = false;
                }
            }
            '-' if chars.get(i) == Some(&'-') => {
                i += 1;
                if chars.get(i) == Some(&'-') {
                    i += 1;
                    out.push('\u{2014}');
                } else {
                    out.push('\u{2013}');
                }
                if depth == 0 {
                    prev_colon = false;
                }
            }
            '`' | '\'' => {
                let double = chars.get(i) == Some(&c);
                if double {
                    i += 1;
                }
                out.push(match (c, double) {
                    ('`', true) => '\u{201c}',
                    ('`', false) => '\u{2018}',
                    (_, true) => '\u{201d}',
                    _ => '\u{2019}',
                });
                if depth == 0 {
                    prev_colon = false;
                }
            }
            '"' => {
                out.push('\u{201d}');
                if depth == 0 {
                    prev_colon = false;
                }
            }
            '~' => {
                out.push(' ');
                if depth == 0 {
                    prev_colon = false;
                }
            }
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => {
                out.push(match lowers {
                    true => c.to_ascii_lowercase(),
                    false => c,
                });
                if depth == 0 {
                    prev_colon = c == ':';
                }
            }
        }
    }
    out.trim().to_string()
}

/// What the escape after a backslash writes, and how many characters
/// of `after` it uses.
fn escape(after: &[char]) -> (String, usize) {
    let Some(&first) = after.first() else {
        return (String::new(), 0);
    };
    if !first.is_ascii_alphabetic() {
        if matches!(first, '"' | '\'' | '`' | '^' | '~' | '=' | '.') {
            let (base, used) = accent_target(&after[1..]);
            return (accented(first, base).to_string(), 1 + used);
        }
        // `\&`, `\%`, `\_`, `\ ` and the like write the character
        return (first.to_string(), 1);
    }
    let len = after.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    let name: String = after[..len].iter().collect();
    let symbol = match name.as_str() {
        "ss" => Some("\u{df}"),
        "o" => Some("\u{f8}"),
        "O" => Some("\u{d8}"),
        "ae" => Some("\u{e6}"),
        "AE" => Some("\u{c6}"),
        "oe" => Some("\u{153}"),
        "OE" => Some("\u{152}"),
        "aa" => Some("\u{e5}"),
        "AA" => Some("\u{c5}"),
        "l" => Some("\u{142}"),
        "L" => Some("\u{141}"),
        "i" => Some("i"),
        "j" => Some("j"),
        _ => None,
    };
    if let Some(symbol) = symbol {
        // a control word swallows the spaces after it
        let spaces = after[len..].iter().take_while(|c| **c == ' ').count();
        return (symbol.to_string(), len + spaces);
    }
    if matches!(name.as_str(), "c" | "v" | "u" | "H" | "k" | "r" | "d" | "b") {
        let mut skip = after[len..].iter().take_while(|c| **c == ' ').count();
        let (base, used) = accent_target(&after[len + skip..]);
        skip += used;
        let mark = match name.as_str() {
            "c" => ',',
            "v" => 'v',
            "u" => 'u',
            "H" => 'H',
            _ => ' ',
        };
        return (accented(mark, base).to_string(), len + skip);
    }
    // an unknown command such as `\emph` is dropped and its argument kept
    (String::new(), len)
}

// the letter an accent sits on: `{o}`, `\i`, or a bare letter
fn accent_target(after: &[char]) -> (char, usize) {
    match after {
        ['{', '\\', c, '}', ..] => (*c, 4),
        ['{', c, '}', ..] => (*c, 3),
        ['\\', c, ..] if matches!(c, 'i' | 'j') => (*c, 2),
        [c, ..] => (*c, 1),
        [] => (' ', 0),
    }
}

// each string pairs a letter with the letter it becomes under the accent
fn accented(mark: char, base: char) -> char {
    let pairs = match mark {
        '"' => "aäeëiïoöuüyÿAÄEËIÏOÖUÜ",
        '\'' => "aáeéiíoóuúyýcćnńsśzźAÁEÉIÍOÓUÚYÝCĆNŃSŚZŹ",
        '`' => "aàeèiìoòuùAÀEÈIÌOÒUÙ",
        '^' => "aâeêiîoôuûAÂEÊIÎOÔUÛ",
        '~' => "aãnñoõAÃNÑOÕ",
        ',' => "cçsşCÇSŞtţ",
        'v' => "cčsšzžrřnňeědďCČSŠZŽRŘNŇEĚDĎ",
        'u' => "aăgğAĂGĞ",
        'H' => "oőuűOŐUŰ",
        '=' => "aāeēiīoōuūAĀEĒIĪOŌUŪ",
        '.' => "zżZŻ",
        _ => "",
    };
    let mut chars = pairs.chars();
    while let (Some(from), Some(to)) = (chars.next(), chars.next()) {
        if from == base {
            return to;
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(entry: &Entry) -> Vec<(&str, &str)> {
        entry
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.value.as_str()))
            .collect()
    }

    fn error(text: &str) -> String {
        parse(text).expect_err("an error").display(text)
    }

    #[test]
    fn an_entry_has_a_type_a_key_and_fields() {
        let entries = parse(
            "@Article{key1,\n  Title = {A {Nested} Title},\n  year = 1990,\n  note = \"quoted\",\n}",
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "article");
        assert_eq!(entries[0].key, "key1");
        assert_eq!(
            fields(&entries[0]),
            [
                ("title", "A {Nested} Title"),
                ("year", "1990"),
                ("note", "quoted")
            ]
        );
        assert_eq!(entries[0].field("year"), Some("1990"));
        assert_eq!(entries[0].field("pages"), None);
    }

    #[test]
    fn parentheses_can_delimit_an_entry() {
        let entries = parse("@book(k, title = {T})").unwrap();
        assert_eq!(fields(&entries[0]), [("title", "T")]);
    }

    #[test]
    fn strings_expand_and_join_with_a_hash() {
        let entries = parse(
            "@string{ieee = \"IEEE\"}\n@string{full = ieee # \" Transactions\"}\n\
             @article{k, journal = full, month = mar, title = \"A \" # {B} # \" C\"}",
        )
        .unwrap();
        assert_eq!(
            fields(&entries[0]),
            [
                ("journal", "IEEE Transactions"),
                ("month", "March"),
                ("title", "A B C")
            ]
        );
    }

    #[test]
    fn braces_nest_inside_either_delimiter() {
        let entries = parse("@misc{k, a = {x {y {z}} w}, b = \"q {\"} r\"}").unwrap();
        assert_eq!(
            fields(&entries[0]),
            [("a", "x {y {z}} w"), ("b", "q {\"} r")]
        );
    }

    #[test]
    fn comments_and_text_between_entries_are_skipped() {
        let entries = parse(
            "leading text\n@comment{ignored}\n@preamble{\"\\newcommand{\\x}{y}\"}\n\
             % a line\n@misc{a, title={A}}\njunk\n@misc{b, title={B}}",
        )
        .unwrap();
        let keys: Vec<_> = entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["a", "b"]);
    }

    #[test]
    fn a_field_knows_where_each_piece_came_from() {
        let text = "@string{s = \"xy\"}\n@misc{k,\n  a = {ab} # s # 12 # \"cd\",\n  b = jan}";
        let entries = parse(text).unwrap();
        let a = &entries[0].fields[0];
        assert_eq!(a.value, "abxy12cd");
        let found: String = (0..a.value.len())
            .map(|i| text.as_bytes()[a.offset(i)] as char)
            .collect();
        assert_eq!(found, "abxy12cd");
        let b = &entries[0].fields[1];
        assert_eq!(&text[b.offset(0)..b.offset(0) + 3], "jan");
    }

    #[test]
    fn errors_name_a_line_and_column() {
        assert_eq!(
            error("@misc{a,\n  title {x}}"),
            "2:9: expected `=` after the field name"
        );
        assert_eq!(
            error("@misc{a,\n  title = {x"),
            "2:11: this `{` is never closed"
        );
        assert_eq!(
            error("@misc{a, title = nope}"),
            "1:18: no `@string` defines `nope`"
        );
        assert_eq!(error("@misc a"), "1:7: `@misc` is followed by `{` or `(`");
        assert_eq!(
            error("x\n@ 1"),
            "2:3: an entry type such as `article` goes after `@`"
        );
        assert_eq!(error("@misc{,}"), "1:7: `@misc` needs a key");
        assert_eq!(
            error("@misc{a, title = {x} year = 1}"),
            "1:22: expected `,` or `}` here"
        );
    }

    #[test]
    fn text_drops_braces_and_reads_accents() {
        assert_eq!(
            text("Sj{\\\"o}lander, {\\'E}mile", false),
            "Sjölander, Émile"
        );
        assert_eq!(
            text("Hern{\\'a}ndez \\\"O \\c{c} \\v s \\ss{} \\o", false),
            "Hernández Ö ç š ß ø"
        );
        assert_eq!(
            text("pages 1--5 and 6---7", false),
            "pages 1\u{2013}5 and 6\u{2014}7"
        );
        assert_eq!(text("a\\&b  \n c~d \\emph{e}", false), "a&b c d e");
    }

    #[test]
    fn quotes_curl_as_pdflatex_sets_them() {
        assert_eq!(
            text("O'Neil's ``best'' `single' {\\'e}", false),
            "O\u{2019}Neil\u{2019}s \u{201c}best\u{201d} \u{2018}single\u{2019} \u{e9}"
        );
        assert_eq!(text("``Best'' Of", true), "\u{201c}best\u{201d} of");
        assert_eq!(text("{\"}Q{\"} x", false), "\u{201d}Q\u{201d} x");
    }

    #[test]
    fn sentence_case_keeps_the_first_letter_and_braces() {
        assert_eq!(
            text("Hidden {M}arkov MODELS: {A}pplications to {DNA}", true),
            "Hidden Markov models: Applications to DNA"
        );
    }

    #[test]
    fn sentence_case_follows_change_case() {
        // a letter after a colon keeps its case only after white space
        assert_eq!(text("A: B:C", true), "A: B:c");
        // a special character is lowered unless it comes first, and an
        // accent outside braces is lowered
        assert_eq!(
            text("{\\'E}tudes {\\'E}T \\'Etudes {DNA}", true),
            "\u{c9}tudes \u{e9}t \u{e9}tudes DNA"
        );
        assert_eq!(lower("SECOND: Revised {F}irst"), "second: revised First");
    }

    #[test]
    fn sentence_case_leaves_letters_outside_ascii() {
        assert_eq!(
            text("The Ω Constant and Élan", true),
            "The Ω constant and Élan"
        );
    }
}
