//! Names in a field of names, split as `format.name$` splits them.

use std::ops::Range;

use crate::bib;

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
    pub(crate) fn is_others(&self) -> bool {
        self.first.is_empty()
            && self.von.is_empty()
            && self.jr.is_empty()
            && self.last == ["others"]
    }

    /// The name as `{ff~}{vv~}{ll}{, jj}` sets it: "Martin Luther King, Jr.".
    pub(crate) fn full(&self) -> String {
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
}
