//! The reference list as `plain.bst`, `unsrt.bst`, `plainnat.bst` and
//! `unsrtnat.bst` set it: the order of the entries, ported from the `.bst`
//! files function by function.

use std::ops::Range;

use crate::bib::{self, Entry};
use crate::doc::BibStyle;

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
