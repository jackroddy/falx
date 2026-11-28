//! The reference list as `plain.bst`, `unsrt.bst`, `plainnat.bst` and
//! `unsrtnat.bst` set it: the order of the entries and the text of each,
//! ported from the `.bst` files function by function.

use std::ops::Range;

use crate::bib::{self, Entry};
use crate::colour::Colour;
use crate::doc::{BibStyle, Inline, Style};

/// The longest string an entry holds, `entry.max$`, in bytes. It cuts
/// each sort key.
const ENTRY_MAX: usize = 500;

/// Put `entries` in the order of the reference list of `style`. Returns,
/// for each entry in that order, whether natbib gives it an
/// `extra.label`, which makes an empty date print.
pub(crate) fn sort(entries: &mut Vec<&Entry>, style: BibStyle) -> Vec<bool> {
    let n = entries.len();
    let mut extra = vec![false; n];
    let order: Vec<usize> = match style {
        BibStyle::Unsrt => (0..n).collect(),
        BibStyle::Plain => {
            let keys: Vec<Vec<u8>> = entries.iter().map(|e| plain_sort_key(e)).collect();
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
            order
        }
        BibStyle::PlainNat | BibStyle::UnsrtNat => {
            // `presort` sorts by the label and then `sort.label`, and
            // `forward.pass` gives an extra label to each run of equal
            // labels in that order. then the list is sorted by
            // `sort.label` alone
            let labels: Vec<String> = entries.iter().map(|e| label(e)).collect();
            let sort_labels: Vec<Vec<u8>> = entries
                .iter()
                .enumerate()
                .map(|(seq, entry)| match style {
                    BibStyle::PlainNat => plainnat_sort_label(entry),
                    _ => format!("{:010}", seq + 1).into_bytes(),
                })
                .collect();
            let first: Vec<Vec<u8>> = (0..n)
                .map(|i| {
                    let mut key = sortify(&labels[i]).into_bytes();
                    key.extend_from_slice(b"    ");
                    key.extend_from_slice(&sort_labels[i]);
                    cut(key)
                })
                .collect();
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| first[a].cmp(&first[b]));
            for pair in order.windows(2) {
                if labels[pair[0]] == labels[pair[1]] {
                    extra[pair[0]] = true;
                    extra[pair[1]] = true;
                }
            }
            order.sort_by(|&a, &b| sort_labels[a].cmp(&sort_labels[b]));
            order
        }
    };
    let sorted: Vec<&Entry> = order.iter().map(|&i| entries[i]).collect();
    *entries = sorted;
    order.iter().map(|&i| extra[i]).collect()
}

fn cut(mut key: Vec<u8>) -> Vec<u8> {
    key.truncate(ENTRY_MAX);
    key
}

/// The sort key of `presort` in `plain.bst`.
fn plain_sort_key(entry: &Entry) -> Vec<u8> {
    let mut key = presort_names(entry, None);
    key.push_str("    ");
    key.push_str(&sortify(raw(entry, "year").unwrap_or("")));
    key.push_str("    ");
    key.push_str(&sort_format_title(raw(entry, "title").unwrap_or("")));
    cut(key.into_bytes())
}

/// `sort.label` of `presort` in `plainnat.bst`.
fn plainnat_sort_label(entry: &Entry) -> Vec<u8> {
    let year = raw(entry, "year").unwrap_or("");
    let mut key = presort_names(entry, Some(year));
    key.push_str("    ");
    key.push_str(&sortify(year));
    key.push_str("    ");
    key.push_str(&entry.key);
    cut(key.into_bytes())
}

/// The names part of `presort`: `author.sort`, `author.editor.sort`,
/// `author.organization.sort` or `editor.organization.sort` by type.
/// `year` is given for the natbib form of `sort.format.names`.
fn presort_names(entry: &Entry, year: Option<&str>) -> String {
    let organization = || raw(entry, "organization").map(|o| sortify(chop_word(o, "The ")));
    let key = || raw(entry, "key").map(sortify);
    let names = |field| raw(entry, field).map(|names| sort_format_names(names, year));
    let found = match entry.kind.as_str() {
        "book" | "inbook" => names("author").or_else(|| names("editor")).or_else(key),
        "proceedings" => names("editor").or_else(organization).or_else(key),
        "manual" => names("author").or_else(organization).or_else(key),
        _ => names("author").or_else(key),
    };
    found.unwrap_or_default()
}

/// `sort.format.names`. With `year`, the natbib form, which sorts a
/// list of three or more after the shorter lists of the same first
/// author, and `and others` last.
fn sort_format_names(raw: &str, year: Option<&str>) -> String {
    let names = names(raw);
    let count = names.len();
    let mut out = String::new();
    for (i, name) in names.iter().enumerate() {
        let t = name.sort_form();
        if i > 0 {
            out.push_str("   ");
        }
        let last = i + 1 == count;
        match year {
            None if last && t == "others" => out.push_str("et al"),
            Some(_) if i > 0 && last && t == "others" => out.push_str("zzzzz"),
            Some(year) if i == 1 && count > 2 => {
                out.push_str(&format!("zz{year}   "));
                out.push_str(&sortify(&t));
            }
            _ => out.push_str(&sortify(&t)),
        }
    }
    out
}

/// `sort.format.title`: the title without a leading "A ", "An " or
/// "The ".
fn sort_format_title(title: &str) -> String {
    sortify(chop_word(chop_word(chop_word(title, "The "), "An "), "A "))
}

fn chop_word<'a>(s: &'a str, word: &str) -> &'a str {
    s.strip_prefix(word).unwrap_or(s)
}

/// `sortify`: `purify$`, then lower case.
fn sortify(s: &str) -> String {
    purify(s).to_ascii_lowercase()
}

/// `purify$`: letters, digits and white space only, with `-` and `~` as
/// spaces, and each special character as the letters it is written with.
//
// bibtex counts each byte from 128 up as a letter, so every character
// outside ASCII stays
fn purify(s: &str) -> String {
    let alnum = |c: char| c.is_ascii_alphanumeric() || !c.is_ascii();
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == '-' || c == '~' {
            out.push(' ');
        } else if alnum(c) {
            out.push(c);
        } else if c == '{' {
            depth += 1;
            if depth == 1 && chars.get(i + 1) == Some(&'\\') {
                // a special character runs to its closing brace. each
                // control sequence in it is dropped, except a foreign
                // letter such as `\ss`, and its letters and digits stay
                i += 1;
                while i < chars.len() && depth > 0 {
                    i += 1;
                    let start = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let name: String = chars[start..i].iter().collect();
                    match name.as_str() {
                        "oe" | "OE" | "ae" | "AE" | "ss" => out.push_str(&name),
                        "i" | "j" | "o" | "O" | "l" | "L" | "aa" | "AA" => out.push_str(&name[..1]),
                        _ => {}
                    }
                    while i < chars.len() && depth > 0 && chars[i] != '\\' {
                        match chars[i] {
                            c if alnum(c) => out.push(c),
                            '}' => depth -= 1,
                            '{' => depth += 1,
                            _ => {}
                        }
                        i += 1;
                    }
                }
                continue;
            }
        } else if c == '}' {
            depth = depth.saturating_sub(1);
        }
        i += 1;
    }
    out
}

/// `calc.label` in the natbib styles: the names as a citation gives
/// them, then `(` and the year.
fn label(entry: &Entry) -> String {
    let lab_names = |field| raw(entry, field).map(format_lab_names);
    let key = || raw(entry, "key").map(str::to_string);
    let organization = || raw(entry, "organization").map(|o| text_prefix(chop_word(o, "The "), 3));
    let short = match entry.kind.as_str() {
        "book" | "inbook" => lab_names("author")
            .or_else(|| lab_names("editor"))
            .or_else(key),
        "proceedings" => lab_names("editor").or_else(key).or_else(organization),
        "manual" => lab_names("author").or_else(key).or_else(organization),
        _ => lab_names("author").or_else(key),
    };
    let short = short.unwrap_or_else(|| entry.key.chars().take(3).collect());
    let year = match raw(entry, "year") {
        Some(year) if short != raw(entry, "key").unwrap_or("") => year,
        _ => "",
    };
    format!("{short}({year}")
}

/// `format.lab.names`: "Smith", "Smith and Jones" or "Smith et al.".
pub(crate) fn format_lab_names(raw: &str) -> String {
    let names = names(raw);
    let mut out = names.first().map(Name::von_last).unwrap_or_default();
    match &names[..] {
        [_, _, _, ..] => out.push_str(" et al."),
        [_, second] if second.is_others() => out.push_str(" et al."),
        [_, second] => out.push_str(&format!(" and {}", second.von_last())),
        _ => {}
    }
    out
}

/// `text.prefix$`: the first `n` characters of `s`, counting a special
/// character as one.
fn text_prefix(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut count = 0;
    let mut chars = s.chars().peekable();
    while count < n {
        let Some(c) = chars.next() else { break };
        out.push(c);
        match c {
            '{' if depth == 0 && chars.peek() == Some(&'\\') => {
                let mut inner = 1;
                for c in chars.by_ref() {
                    out.push(c);
                    match c {
                        '{' => inner += 1,
                        '}' => inner -= 1,
                        _ => {}
                    }
                    if inner == 0 {
                        break;
                    }
                }
                count += 1;
            }
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => count += 1,
        }
    }
    out.extend(std::iter::repeat_n('}', depth));
    out
}

// ---

/// A name as `format.name$` splits it: the tokens of its First, von,
/// Last and Jr parts.
pub(crate) struct Name<'a> {
    first: Vec<&'a str>,
    von: Vec<&'a str>,
    last: Vec<&'a str>,
    jr: Vec<&'a str>,
}

impl Name<'_> {
    /// `and others` at the end of a list.
    fn is_others(&self) -> bool {
        self.first.is_empty()
            && self.von.is_empty()
            && self.jr.is_empty()
            && self.last == ["others"]
    }

    /// The name as `{ff~}{vv~}{ll}{, jj}` sets it: "Martin Luther King, Jr.".
    fn full(&self) -> String {
        let parts = [&self.first, &self.von, &self.last].map(|part| part.join(" "));
        let mut out: Vec<&str> = parts.iter().map(String::as_str).collect();
        out.retain(|part| !part.is_empty());
        let mut out = bib::text(&out.join(" "), false);
        if !self.jr.is_empty() {
            out = format!("{out}, {}", bib::text(&self.jr.join(" "), false));
        }
        out
    }

    /// The name as `{vv~}{ll}` sets it: "von Neumann".
    pub(crate) fn von_last(&self) -> String {
        let mut tokens = self.von.clone();
        tokens.extend(&self.last);
        bib::text(&tokens.join(" "), false)
    }

    /// The name as `{vv{ } }{ll{ }}{  ff{ }}{  jj{ }}` sets it, unpurified.
    fn sort_form(&self) -> String {
        let mut out = String::new();
        if !self.von.is_empty() {
            out = format!("{} ", self.von.join(" "));
        }
        out.push_str(&self.last.join(" "));
        for part in [&self.first, &self.jr] {
            if !part.is_empty() {
                out.push_str(&format!("  {}", part.join(" ")));
            }
        }
        out
    }
}

/// The names of a field of names, split at each `and` outside braces,
/// `and others` included.
pub(crate) fn names(raw: &str) -> Vec<Name<'_>> {
    let mut names = Vec::new();
    let mut start = 0;
    for word in pieces(raw, char::is_whitespace) {
        if raw[word.clone()].eq_ignore_ascii_case("and") {
            names.push(&raw[start..word.start]);
            start = word.end;
        }
    }
    names.push(&raw[start..]);
    names
        .into_iter()
        .filter(|name| !name.trim().is_empty())
        .map(split_name)
        .collect()
}

/// A name split into its parts as `format.name$` splits it.
fn split_name(name: &str) -> Name<'_> {
    let parts: Vec<Vec<&str>> = pieces(name, |c| c == ',')
        .into_iter()
        .map(|part| {
            let part = &name[part];
            pieces(part, |c| c.is_whitespace() || c == '~')
                .into_iter()
                .map(|token| &part[token])
                .collect()
        })
        .collect();
    let tokens = &parts[0];
    let (first, von_start, jr) = match &parts[..] {
        [_, first] => (first.clone(), 0, Vec::new()),
        [_, jr, first, ..] => (first.clone(), 0, jr.clone()),
        _ => {
            // the von part starts at the first lower case token
            // before the last
            let start = (0..tokens.len().saturating_sub(1))
                .find(|&i| is_von(tokens[i]))
                .unwrap_or(tokens.len().saturating_sub(1));
            (tokens[..start].to_vec(), start, Vec::new())
        }
    };
    // and runs to the last lower case token before the last
    let mut von_end = tokens.len().saturating_sub(1);
    while von_end > von_start && !is_von(tokens[von_end - 1]) {
        von_end -= 1;
    }
    Name {
        first,
        von: tokens[von_start..von_end].to_vec(),
        last: tokens[von_end..].to_vec(),
        jr,
    }
}

/// Whether a token is in lower case, as `format.name$` decides: by its
/// first ASCII letter outside braces, or the first letter of a special
/// character.
fn is_von(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            'A'..='Z' => return false,
            'a'..='z' => return true,
            '{' if chars.get(i + 1) == Some(&'\\') => {
                let start = i + 2;
                let mut end = start;
                while end < chars.len() && chars[end].is_ascii_alphabetic() {
                    end += 1;
                }
                let name: String = chars[start..end].iter().collect();
                match name.as_str() {
                    "OE" | "AE" | "AA" | "O" | "L" => return false,
                    "i" | "j" | "oe" | "ae" | "aa" | "o" | "l" | "ss" => return true,
                    _ => {}
                }
                let mut depth = 1;
                for &c in &chars[end..] {
                    match c {
                        'A'..='Z' => return false,
                        'a'..='z' => return true,
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                return false;
            }
            '{' => {
                let mut depth = 0;
                while i < chars.len() {
                    match chars[i] {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// The byte ranges of the pieces of `text` between the characters that
/// `at` names outside braces, without white space at their ends. Empty
/// pieces are left out when `at` takes white space.
fn pieces(text: &str, at: impl Fn(char) -> bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut push = |from: usize, to: usize| {
        let piece = &text[from..to];
        let lead = piece.len() - piece.trim_start().len();
        found.push(from + lead..from + lead + piece.trim().len());
    };
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            c if depth == 0 && at(c) => {
                push(start, i);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    push(start, text.len());
    // a comma keeps its empty parts, so `{}, Jr, First` keeps its places
    if at(' ') {
        found.retain(|piece| !piece.is_empty());
    }
    found
}

// ---

/// The value of a field as `empty$` reads it: none when the field is
/// missing or only white space.
fn raw<'e>(entry: &'e Entry, name: &str) -> Option<&'e str> {
    entry.field(name).filter(|value| !value.trim().is_empty())
}

const ITALIC: Style = Style {
    bold: false,
    italic: true,
    mono: false,
    colour: Colour::BLACK,
};

const MONO: Style = Style {
    bold: false,
    italic: false,
    mono: true,
    colour: Colour::BLACK,
};

/// The entry as the `.bst` file of `style` sets it, and the fields it
/// prints. `extra_label` is whether natbib gives the entry an
/// `extra.label`.
pub(crate) fn bibitem(
    entry: &Entry,
    style: BibStyle,
    extra_label: bool,
) -> (Vec<Inline>, Vec<&'static str>) {
    let mut bst = Bst {
        entry,
        natbib: matches!(style, BibStyle::PlainNat | BibStyle::UnsrtNat),
        extra_label,
        out: Output::default(),
        printed: Vec::new(),
    };
    // falx reads no `crossref`, so each function takes the branch for
    // an entry without one
    match entry.kind.as_str() {
        "article" => bst.article(),
        "book" => bst.book(),
        "booklet" => bst.booklet(),
        "inbook" => bst.inbook(),
        "incollection" => bst.incollection(),
        "inproceedings" | "conference" => bst.inproceedings(),
        "manual" if bst.natbib => bst.manual_natbib(),
        "manual" => bst.manual(),
        "mastersthesis" => bst.thesis("Master's thesis", false),
        "phdthesis" => bst.thesis("PhD thesis", true),
        "proceedings" if bst.natbib => bst.proceedings_natbib(),
        "proceedings" => bst.proceedings(),
        "techreport" => bst.techreport(),
        "unpublished" => bst.unpublished(),
        _ => bst.misc(),
    }
    (bst.out.finish(), bst.printed)
}

/// An entry being set by its `.bst` function.
struct Bst<'e> {
    entry: &'e Entry,
    natbib: bool,
    extra_label: bool,
    out: Output,
    /// The fields the function has printed.
    printed: Vec<&'static str>,
}

/// A piece of an entry, as a `.bst` function leaves it for `output`.
/// `None` is an empty string, which `output` skips.
type Piece = Option<Vec<Inline>>;

impl<'e> Bst<'e> {
    fn empty(&self, name: &str) -> bool {
        raw(self.entry, name).is_none()
    }

    /// The raw value of a field the entry prints.
    fn take(&mut self, name: &'static str) -> Option<&'e str> {
        let value = raw(self.entry, name)?;
        self.printed.push(name);
        Some(value)
    }

    /// A field printed as typed, such as `publisher output`.
    fn field(&mut self, name: &'static str) -> Piece {
        self.take(name).map(|value| roman(&bib::text(value, false)))
    }

    fn emphasize(&mut self, name: &'static str) -> Piece {
        self.take(name)
            .map(|value| italic(&bib::text(value, false)))
    }

    fn output(&mut self, piece: Piece) {
        self.out.output(piece);
    }

    fn new_block(&mut self) {
        self.out.new_block();
    }

    fn new_sentence(&mut self) {
        self.out.new_sentence();
    }

    fn new_block_checkb(&mut self, a: &str, b: &str) {
        if !(self.empty(a) && self.empty(b)) {
            self.new_block();
        }
    }

    fn new_sentence_checkb(&mut self, a: &str, b: &str) {
        if !(self.empty(a) && self.empty(b)) {
            self.new_sentence();
        }
    }

    // --- the format functions

    fn format_names(&mut self, name: &'static str) -> Option<String> {
        let names = names(self.take(name)?);
        let count = names.len();
        let mut out = String::new();
        for (i, name) in names.iter().enumerate() {
            let t = name.full();
            if i == 0 {
                out = t;
            } else if i + 1 < count {
                out.push_str(&format!(", {t}"));
            } else {
                if count > 2 {
                    out.push(',');
                }
                match name.is_others() {
                    true => out.push_str(" et al."),
                    false => out.push_str(&format!(" and {t}")),
                }
            }
        }
        Some(out)
    }

    fn format_authors(&mut self) -> Piece {
        self.format_names("author").map(|names| roman(&names))
    }

    fn format_editors_text(&mut self) -> Option<String> {
        let editors = self.format_names("editor")?;
        // `num.names$` counts `others` as a name
        match names(raw(self.entry, "editor")?).len() > 1 {
            true => Some(format!("{editors}, editors")),
            false => Some(format!("{editors}, editor")),
        }
    }

    fn format_editors(&mut self) -> Piece {
        self.format_editors_text().map(|editors| roman(&editors))
    }

    /// `format.key` in the natbib styles: the `key` when `name` is empty.
    fn format_key(&mut self, name: &str) {
        if self.natbib && self.empty(name) {
            let key = self.field("key");
            self.output(key);
        }
    }

    fn format_title(&mut self) -> Piece {
        self.take("title")
            .map(|title| roman(&bib::text(title, true)))
    }

    fn format_btitle(&mut self) -> Piece {
        self.emphasize("title")
    }

    fn format_date(&mut self) -> Piece {
        let month = self.take("month").map(|m| bib::text(m, false));
        let year = self.take("year").map(|y| bib::text(y, false));
        if !self.natbib {
            return match (month, year) {
                (None, None) => None,
                (Some(month), Some(year)) => Some(roman(&format!("{month} {year}"))),
                (month, year) => month.or(year).map(|date| roman(&date)),
            };
        }
        // natbib's `format.date` keeps the space after a month with no
        // year, and appends `extra.label`, which prints nothing
        let mut date = Vec::new();
        if let Some(month) = month {
            date = roman(&month);
            date.push(Inline::Space);
        }
        if let Some(year) = year {
            date.extend(roman(&year));
        }
        Some(date).filter(|date| !date.is_empty() || self.extra_label)
    }

    fn format_bvolume(&mut self) -> Piece {
        let volume = bib::text(self.take("volume")?, false);
        let mut out = roman(&format!("volume {volume}"));
        if let Some(series) = self.emphasize("series") {
            out.push(Inline::Space);
            out.extend(roman("of"));
            out.push(Inline::Space);
            out.extend(series);
        }
        Some(out)
    }

    fn format_number_series(&mut self) -> Piece {
        if !self.empty("volume") {
            return None;
        }
        let Some(number) = self.take("number") else {
            return self.field("series");
        };
        let word = match self.out.mid_sentence() {
            true => "number",
            false => "Number",
        };
        let mut out = format!("{word} {}", bib::text(number, false));
        if let Some(series) = self.take("series") {
            out.push_str(&format!(" in {}", bib::text(series, false)));
        }
        Some(roman(&out))
    }

    fn format_edition(&mut self) -> Piece {
        let edition = self.take("edition")?;
        let edition = match self.out.mid_sentence() {
            true => bib::lower(edition),
            false => bib::text(edition, true),
        };
        Some(roman(&format!("{edition} edition")))
    }

    fn format_pages_text(&mut self) -> Option<String> {
        let pages = self.take("pages")?;
        Some(match multi_page_check(pages) {
            true => format!("pages {}", bib::text(&n_dashify(pages), false)),
            false => format!("page {}", bib::text(pages, false)),
        })
    }

    fn format_pages(&mut self) -> Piece {
        self.format_pages_text().map(|pages| roman(&pages))
    }

    fn format_eid_text(&mut self) -> Option<String> {
        Some(format!("art. {}", bib::text(self.take("eid")?, false)))
    }

    /// `format.vol.num.pages`, or with `eid` the natbib
    /// `format.vol.num.eid`.
    fn format_vol_num(&mut self, eid: bool) -> Piece {
        let mut out = self.take("volume").unwrap_or("").to_string();
        if let Some(number) = self.take("number") {
            out.push_str(&format!("({number})"));
        }
        let last = if eid { "eid" } else { "pages" };
        if !self.empty(last) {
            if out.is_empty() {
                return match eid {
                    true => self.format_eid_text().map(|eid| roman(&eid)),
                    false => self.format_pages(),
                };
            }
            out.push(':');
            match eid {
                true => out.push_str(self.take("eid").unwrap_or("")),
                false => out.push_str(&n_dashify(self.take("pages").unwrap_or(""))),
            }
        }
        Some(out)
            .filter(|out| !out.is_empty())
            .map(|out| roman(&bib::text(&out, false)))
    }

    fn format_chapter_pages(&mut self) -> Piece {
        let Some(chapter) = self.take("chapter") else {
            return self.format_pages();
        };
        let kind = self.take("type").map_or("chapter".into(), bib::lower);
        let mut out = format!("{kind} {}", bib::text(chapter, false));
        if let Some(pages) = self.format_pages_text() {
            out.push_str(&format!(", {pages}"));
        }
        Some(roman(&out))
    }

    fn format_in_ed_booktitle(&mut self) -> Piece {
        if self.empty("booktitle") {
            return None;
        }
        let mut out = roman("In");
        if let Some(editors) = self.format_editors_text() {
            out.push(Inline::Space);
            out.extend(roman(&format!("{editors},")));
        }
        out.push(Inline::Space);
        out.extend(self.emphasize("booktitle")?);
        Some(out)
    }

    fn format_thesis_type(&mut self, default: &str) -> Piece {
        let kind = match self.take("type") {
            Some(kind) => bib::text(kind, true),
            None => bib::text(default, false),
        };
        Some(roman(&kind))
    }

    fn format_tr_number(&mut self) -> Piece {
        let kind = self.take("type").unwrap_or("Technical Report");
        Some(roman(&match self.take("number") {
            Some(number) => bib::text(&format!("{kind} {number}"), false),
            None => bib::text(kind, true),
        }))
    }

    /// `format.isbn`, `format.issn`, `format.doi` and `format.url` in the
    /// natbib styles, each with its `new.block` and `output`.
    fn identifiers(&mut self, names: &[&'static str]) {
        if !self.natbib {
            return;
        }
        for &name in names {
            let Some(value) = self.take(name) else {
                continue;
            };
            // `\url` and `\doi` set the address as typed, with no
            // dashes or curled quotes
            let (label, value, style) = match name {
                "isbn" => ("ISBN", bib::text(value, false), Style::default()),
                "issn" => ("ISSN", bib::text(value, false), Style::default()),
                "doi" => ("doi:", collapse(value), Style::default()),
                _ => ("URL", collapse(value), MONO),
            };
            let mut piece = roman(label);
            piece.push(Inline::Space);
            words(&mut piece, &value, style);
            self.new_block();
            self.output(Some(piece));
        }
    }

    fn note(&mut self) {
        self.new_block();
        let note = self.field("note");
        self.output(note);
    }

    // --- the entry functions

    fn article(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block();
        let journal = self.emphasize("journal");
        self.output(journal);
        let eid = self.natbib && !self.empty("eid");
        let volume = self.format_vol_num(eid);
        self.output(volume);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["issn", "doi", "url"]);
        self.note();
    }

    /// The names of a `book` or `inbook`: the authors, or the editors.
    fn author_or_editors(&mut self) {
        if self.empty("author") {
            let editors = self.format_editors();
            self.output(editors);
            self.format_key("editor");
        } else {
            let authors = self.format_authors();
            self.output(authors);
        }
    }

    fn book(&mut self) {
        self.author_or_editors();
        self.new_block();
        let title = self.format_btitle();
        self.output(title);
        let volume = self.format_bvolume();
        self.output(volume);
        self.new_block();
        let series = self.format_number_series();
        self.output(series);
        self.new_sentence();
        self.publisher_address_edition();
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn publisher_address_edition(&mut self) {
        let publisher = self.field("publisher");
        self.output(publisher);
        let address = self.field("address");
        self.output(address);
        let edition = self.format_edition();
        self.output(edition);
    }

    fn booklet(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block_checkb("howpublished", "address");
        let howpublished = self.field("howpublished");
        self.output(howpublished);
        let address = self.field("address");
        self.output(address);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn inbook(&mut self) {
        self.author_or_editors();
        self.new_block();
        let title = self.format_btitle();
        self.output(title);
        let volume = self.format_bvolume();
        self.output(volume);
        let chapter = self.format_chapter_pages();
        self.output(chapter);
        self.new_block();
        let series = self.format_number_series();
        self.output(series);
        self.new_sentence();
        self.publisher_address_edition();
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn incollection(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block();
        let booktitle = self.format_in_ed_booktitle();
        self.output(booktitle);
        let volume = self.format_bvolume();
        self.output(volume);
        let series = self.format_number_series();
        self.output(series);
        let chapter = self.format_chapter_pages();
        self.output(chapter);
        self.new_sentence();
        self.publisher_address_edition();
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn inproceedings(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block();
        let booktitle = self.format_in_ed_booktitle();
        self.output(booktitle);
        let volume = self.format_bvolume();
        self.output(volume);
        let series = self.format_number_series();
        self.output(series);
        let pages = self.format_pages();
        self.output(pages);
        if self.empty("address") {
            self.new_sentence_checkb("organization", "publisher");
            self.organization_publisher();
            let date = self.format_date();
            self.output(date);
        } else {
            let address = self.field("address");
            self.output(address);
            let date = self.format_date();
            self.output(date);
            self.new_sentence();
            self.organization_publisher();
        }
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn organization_publisher(&mut self) {
        let organization = self.field("organization");
        self.output(organization);
        let publisher = self.field("publisher");
        self.output(publisher);
    }

    fn manual(&mut self) {
        if self.empty("author") {
            if !self.empty("organization") {
                let organization = self.field("organization");
                self.output(organization);
                let address = self.field("address");
                self.output(address);
            }
        } else {
            let authors = self.format_authors();
            self.output(authors);
        }
        self.new_block();
        let title = self.format_btitle();
        self.output(title);
        if self.empty("author") {
            if self.empty("organization") {
                if !self.empty("address") {
                    self.new_block();
                }
                let address = self.field("address");
                self.output(address);
            }
        } else {
            self.new_block_checkb("organization", "address");
            let organization = self.field("organization");
            self.output(organization);
            let address = self.field("address");
            self.output(address);
        }
        let edition = self.format_edition();
        self.output(edition);
        let date = self.format_date();
        self.output(date);
        self.note();
    }

    fn manual_natbib(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_btitle();
        self.output(title);
        self.new_block_checkb("organization", "address");
        let organization = self.field("organization");
        self.output(organization);
        let address = self.field("address");
        self.output(address);
        let edition = self.format_edition();
        self.output(edition);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["url"]);
        self.note();
    }

    /// `mastersthesis`, or with `btitle` `phdthesis`.
    fn thesis(&mut self, kind: &str, btitle: bool) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = match btitle {
            true => self.format_btitle(),
            false => self.format_title(),
        };
        self.output(title);
        self.new_block();
        let kind = self.format_thesis_type(kind);
        self.output(kind);
        let school = self.field("school");
        self.output(school);
        let address = self.field("address");
        self.output(address);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["url"]);
        self.note();
    }

    fn misc(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block_checkb("title", "howpublished");
        let title = self.format_title();
        self.output(title);
        if !self.empty("howpublished") {
            self.new_block();
        }
        let howpublished = self.field("howpublished");
        self.output(howpublished);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["issn", "url"]);
        self.note();
    }

    fn proceedings(&mut self) {
        if self.empty("editor") {
            let organization = self.field("organization");
            self.output(organization);
        } else {
            let editors = self.format_editors();
            self.output(editors);
        }
        self.new_block();
        self.btitle_volume_series();
        if self.empty("address") {
            if self.empty("editor") {
                if !self.empty("publisher") {
                    self.new_sentence();
                }
            } else {
                self.new_sentence_checkb("organization", "publisher");
                let organization = self.field("organization");
                self.output(organization);
            }
            let publisher = self.field("publisher");
            self.output(publisher);
            let date = self.format_date();
            self.output(date);
        } else {
            let address = self.field("address");
            self.output(address);
            let date = self.format_date();
            self.output(date);
            self.new_sentence();
            if !self.empty("editor") {
                let organization = self.field("organization");
                self.output(organization);
            }
            let publisher = self.field("publisher");
            self.output(publisher);
        }
        self.note();
    }

    fn btitle_volume_series(&mut self) {
        let title = self.format_btitle();
        self.output(title);
        let volume = self.format_bvolume();
        self.output(volume);
        let series = self.format_number_series();
        self.output(series);
    }

    fn proceedings_natbib(&mut self) {
        let editors = self.format_editors();
        self.output(editors);
        self.format_key("editor");
        self.new_block();
        self.btitle_volume_series();
        let address = self.field("address");
        self.output(address);
        let date = self.format_date();
        self.output(date);
        self.new_sentence();
        self.organization_publisher();
        self.identifiers(&["isbn", "doi", "url"]);
        self.note();
    }

    fn techreport(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block();
        let number = self.format_tr_number();
        self.output(number);
        let institution = self.field("institution");
        self.output(institution);
        let address = self.field("address");
        self.output(address);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["url"]);
        self.note();
    }

    fn unpublished(&mut self) {
        let authors = self.format_authors();
        self.output(authors);
        self.format_key("author");
        self.new_block();
        let title = self.format_title();
        self.output(title);
        self.new_block();
        let note = self.field("note");
        self.output(note);
        let date = self.format_date();
        self.output(date);
        self.identifiers(&["url"]);
    }
}

/// `multi.page.check`: whether `pages` names more than one page.
fn multi_page_check(pages: &str) -> bool {
    pages.contains(['-', ',', '+'])
}

/// `n.dashify`: a single `-` as `--`, and longer runs as typed.
fn n_dashify(pages: &str) -> String {
    let mut out = String::new();
    let mut chars = pages.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '-' {
            out.push(c);
            continue;
        }
        if chars.peek() != Some(&'-') {
            out.push_str("--");
            continue;
        }
        out.push('-');
        while chars.peek() == Some(&'-') {
            out.push(chars.next().unwrap_or('-'));
        }
    }
    out
}

fn collapse(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where the next piece of an entry goes, as `output.state` in the
/// `.bst` files.
#[derive(Default, PartialEq)]
enum State {
    #[default]
    BeforeAll,
    MidSentence,
    AfterSentence,
    AfterBlock,
}

/// An entry set a piece at a time, as the `.bst` files' `output`,
/// `new.block` and `new.sentence` set it.
#[derive(Default)]
struct Output {
    inlines: Vec<Inline>,
    state: State,
}

impl Output {
    /// Add `piece` after a comma, or after a period at the end of a
    /// sentence or a block. `None` adds nothing. A piece that prints
    /// nothing still adds the comma or the period.
    fn output(&mut self, piece: Piece) {
        let Some(piece) = piece else {
            return;
        };
        match self.state {
            State::BeforeAll => {}
            State::MidSentence => {
                self.inlines
                    .push(Inline::Text(",".into(), Style::default(), 0..0));
                self.inlines.push(Inline::Space);
            }
            State::AfterSentence | State::AfterBlock => {
                end_sentence(&mut self.inlines);
                self.inlines.push(Inline::Space);
            }
        }
        self.inlines.extend(piece);
        self.state = State::MidSentence;
    }

    fn new_block(&mut self) {
        if self.state != State::BeforeAll {
            self.state = State::AfterBlock;
        }
    }

    fn new_sentence(&mut self) {
        if self.state == State::MidSentence {
            self.state = State::AfterSentence;
        }
    }

    fn mid_sentence(&self) -> bool {
        self.state == State::MidSentence
    }

    fn finish(mut self) -> Vec<Inline> {
        if self.state != State::BeforeAll {
            end_sentence(&mut self.inlines);
        }
        self.inlines
    }
}

fn roman(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    words(&mut out, text, Style::default());
    out
}

fn italic(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    words(&mut out, text, ITALIC);
    out
}

/// Words with a space between each, in one style.
fn words(out: &mut Vec<Inline>, text: &str, style: Style) {
    for (i, word) in text.split(' ').filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Text(word.to_string(), style, 0..0));
    }
}

/// `add.period$`: a period unless the text ends with one, or with `?`
/// or `!`.
fn end_sentence(section: &mut Vec<Inline>) {
    match section.last_mut() {
        Some(Inline::Text(text, ..)) if text.ends_with(['.', '?', '!']) => {}
        Some(Inline::Text(text, ..)) => text.push('.'),
        _ => section.push(Inline::Text(".".into(), Style::default(), 0..0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(name: &Name) -> [String; 4] {
        [&name.first, &name.von, &name.last, &name.jr].map(|part| part.join(" "))
    }

    #[test]
    fn names_split_into_first_von_last_and_jr() {
        let split = |raw| names(raw).iter().map(parts).collect::<Vec<_>>();
        assert_eq!(
            split("Jean de La Fontaine and de Gaulle, Charles and King, Jr., Martin"),
            [
                ["Jean", "de", "La Fontaine", ""],
                ["Charles", "de", "Gaulle", ""],
                ["Martin", "", "King", "Jr."],
            ]
            .map(|p| p.map(String::from))
        );
        assert_eq!(
            split("Van der Waals, J and de Gaulle and {Barnes and Noble} and Ann~Smith"),
            [
                ["J", "Van der", "Waals", ""],
                ["", "de", "Gaulle", ""],
                ["", "", "{Barnes and Noble}", ""],
                ["Ann", "", "Smith", ""],
            ]
            .map(|p| p.map(String::from))
        );
        // a special character takes the case of its first letter, and a
        // letter outside ASCII has no case
        assert_eq!(
            split("Ann {\\'e}tienne Zed and {\\O}rsted Ole and Émile Zola"),
            [
                ["Ann", "{\\'e}tienne", "Zed", ""],
                ["{\\O}rsted", "", "Ole", ""],
                ["", "Émile", "Zola", ""],
            ]
            .map(|p| p.map(String::from))
        );
        assert!(names("Ann Smith and others")[1].is_others());
    }

    #[test]
    fn purify_keeps_letters_digits_and_spaces() {
        assert_eq!(purify("A-b~c d.e(1)"), "A b c de1");
        assert_eq!(
            purify("{\\\"O}zil {\\ss}x {\\AA}ngstr{\\\"o}m {\\v{C}}"),
            "Ozil ssx Angstrom C"
        );
        assert_eq!(purify("\\emph{X} {\\OE}uvre Émile"), "emphX OEuvre Émile");
        assert_eq!(sortify("The {DNA}"), "the dna");
    }

    #[test]
    fn sort_keys_follow_the_bst_functions() {
        assert_eq!(sort_format_title("The A Story"), "story");
        assert_eq!(
            sort_format_names("von Neumann, John and Ann Smith and others", None),
            "von neumann  john   smith  ann   et al"
        );
        assert_eq!(
            sort_format_names("A B and C D and E F", Some("1990")),
            "b  a   zz1990   d  c   f  e"
        );
        assert_eq!(
            sort_format_names("A B and others", Some("1990")),
            "b  a   zzzzz"
        );
    }

    #[test]
    fn pages_dashes_and_counts() {
        assert_eq!(n_dashify("1-5"), "1--5");
        assert_eq!(n_dashify("1--5, 7---9"), "1--5, 7---9");
        assert!(multi_page_check("3,5") && multi_page_check("5+") && multi_page_check("1-2"));
        assert!(!multi_page_check("e123"));
    }

    #[test]
    fn a_natbib_label_is_names_or_key_or_organization() {
        let entry = |text: &str| bib::parse(text).unwrap().remove(0);
        assert_eq!(
            label(&entry("@book{k, editor={A B and C D}, year=1}")),
            "B and D(1"
        );
        assert_eq!(label(&entry("@misc{k, key={Zed}, year=1}")), "Zed(");
        assert_eq!(label(&entry("@misc{key1, year=1}")), "key(1");
        assert_eq!(
            label(&entry("@manual{k, organization={The {\\\"U}ber Group}}")),
            "{\\\"U}be("
        );
    }
}
