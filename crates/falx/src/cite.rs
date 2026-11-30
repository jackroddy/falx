//! Citations: which entries a document cites, the numbers they get, the
//! text of each citation, and the entries as the bibliography lists them.

use std::collections::HashMap;

use crate::bib::{self, Entry};
use crate::doc::{
    BibFile, BibStyle, Bibitem, Block, Citation, CiteKind, Document, Inline, Style, for_each_cite,
};
use crate::lang::{self, Error};

/// Resolve every citation in `document`: give each the text it sets,
/// and fill the `\bibliography` with the entries cited.
///
/// `bibs` holds the text of each `.bib` file that `Document::bibliographies`
/// lists, by the name as written. A key that no file defines is an error
/// at the citation. A character that text does not accept is an error
/// in a field of a cited entry that a style can print. That error is at
/// the `\bibliography` and names the line and column in the `.bib` file.
/// Entries are numbered in order of first citation for `unsrt` and
/// `unsrtnat`. `plain` and `plainnat` sort them by the first author's
/// last name, then the year, then the title.
pub fn resolve(document: &mut Document, bibs: &HashMap<String, String>) -> Result<(), Error> {
    let (style, files) = document
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Bibliography { style, files, .. } => Some((*style, files.clone())),
            _ => None,
        })
        .unwrap_or((BibStyle::Plain, Vec::new()));
    let read = read_entries(&files, bibs)?;
    let mut entries: HashMap<&str, &Entry> = HashMap::new();
    let mut sources: HashMap<&str, &BibFile> = HashMap::new();
    for (file, entry) in &read {
        // BibTeX keeps the first of two entries with one key
        entries.entry(entry.key.as_str()).or_insert(entry);
        sources.entry(entry.key.as_str()).or_insert(file);
    }

    let mut cited: Vec<&Entry> = Vec::new();
    let mut failure = None;
    for_each_cite(&mut document.blocks, &mut |c| {
        for key in &c.keys {
            match entries.get(key.as_str()) {
                Some(entry) => {
                    if !cited.iter().any(|e| e.key == *key) {
                        cited.push(entry);
                    }
                }
                None if failure.is_none() => {
                    let message = if files.is_empty() {
                        "a citation needs a `\\bibliography` to name its entries".to_string()
                    } else {
                        format!("no entry `{key}` in the bibliography files")
                    };
                    failure = Some(Error::new(message, c.span.clone()));
                }
                None => {}
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    for entry in &cited {
        let file = sources[entry.key.as_str()];
        check_crossref(entry, file, &bibs[&file.name])?;
        check_printed(entry, file, &bibs[&file.name])?;
    }
    if style.sorted() {
        cited.sort_by_cached_key(|entry| sort_key(entry));
    }

    let numbers: HashMap<&str, usize> = cited
        .iter()
        .enumerate()
        .map(|(i, entry)| (entry.key.as_str(), i + 1))
        .collect();
    for_each_cite(&mut document.blocks, &mut |c| {
        let numbers: Vec<usize> = c.keys.iter().map(|key| numbers[key.as_str()]).collect();
        c.authors = match c.kind {
            CiteKind::Text => c
                .keys
                .iter()
                .map(|k| author_names(entries[k.as_str()]))
                .collect(),
            _ => Vec::new(),
        };
        c.text = cite_text(c, &numbers);
    });
    for block in &mut document.blocks {
        if let Block::Bibliography { items, .. } = block {
            *items = cited
                .iter()
                .enumerate()
                .map(|(i, entry)| Bibitem {
                    key: entry.key.clone(),
                    number: i + 1,
                    inlines: bibitem(entry),
                    greek: greek(entry),
                    url: entry.field("url").is_some() || entry.field("doi").is_some(),
                })
                .collect();
        }
    }
    Ok(())
}

fn read_entries<'f>(
    files: &'f [BibFile],
    bibs: &HashMap<String, String>,
) -> Result<Vec<(&'f BibFile, Entry)>, Error> {
    let mut entries = Vec::new();
    for file in files {
        let Some(text) = bibs.get(&file.name) else {
            return Err(Error::new(
                format!("no text for `{}.bib`", file.name),
                file.span.clone(),
            ));
        };
        match bib::parse(text) {
            Ok(parsed) => entries.extend(parsed.into_iter().map(|entry| (file, entry))),
            Err(e) => {
                return Err(Error::new(
                    format!("{}.bib:{}", file.name, e.display(text)),
                    file.span.clone(),
                ));
            }
        }
    }
    Ok(entries)
}

/// The fields that any of the four styles can print. Their characters
/// are checked and their Greek letters declared for every style, so
/// the LaTeX writer's output compiles whatever bibtex prints.
const PRINTED: &[&str] = &[
    "author",
    "editor",
    "title",
    "booktitle",
    "journal",
    "publisher",
    "school",
    "institution",
    "organization",
    "address",
    "edition",
    "volume",
    "number",
    "pages",
    "eid",
    "year",
    "month",
    "note",
    "howpublished",
    "series",
    "chapter",
    "type",
    "key",
    "url",
    "doi",
    "isbn",
    "issn",
];

/// Refuse a `crossref` field in `entry`. `text` is the file the entry
/// is from.
fn check_crossref(entry: &Entry, file: &BibFile, text: &str) -> Result<(), Error> {
    let Some(field) = entry.fields.iter().find(|f| f.name == "crossref") else {
        return Ok(());
    };
    // the styles print an entry with a crossref in another form, so
    // printing it as if it stood alone would differ without a word
    let at = field.offset(0);
    let error = lang::Error::new(
        format!(
            "falx does not read `crossref` yet, which the cited entry `{}` uses",
            entry.key
        ),
        at..at,
    );
    Err(Error::new(
        format!("{}.bib:{}", file.name, error.display(text)),
        file.span.clone(),
    ))
}

/// Check each typed character of the [`PRINTED`] fields of `entry`.
/// `text` is the file the entry is from.
fn check_printed(entry: &Entry, file: &BibFile, text: &str) -> Result<(), Error> {
    for field in &entry.fields {
        if !PRINTED.contains(&field.name.as_str()) {
            continue;
        }
        if let Some((i, c)) = field
            .value
            .char_indices()
            .find(|&(_, c)| !lang::sets_in_text(c))
        {
            let error = lang::untypeable(c, field.offset(i));
            return Err(Error::new(
                format!("{}.bib:{}", file.name, error.display(text)),
                file.span.clone(),
            ));
        }
    }
    Ok(())
}

/// The Greek letters typed in the [`PRINTED`] fields of `entry`,
/// sorted, each once.
fn greek(entry: &Entry) -> Vec<char> {
    let mut letters: Vec<char> = entry
        .fields
        .iter()
        .filter(|field| PRINTED.contains(&field.name.as_str()))
        .flat_map(|field| field.value.chars())
        .filter(|c| crate::math::upgreek(*c).is_some())
        .collect();
    letters.sort_unstable();
    letters.dedup();
    letters
}

fn cite_text(c: &Citation, numbers: &[usize]) -> String {
    let note = |note: &Option<String>| note.as_deref().map(note_text);
    let numbers: Vec<String> = numbers.iter().map(usize::to_string).collect();
    if c.kind == CiteKind::Paren {
        let mut inside = String::new();
        if let Some(before) = note(&c.before) {
            inside = format!("{before} ");
        }
        inside.push_str(&numbers.join(", "));
        if let Some(after) = note(&c.after) {
            inside = format!("{inside}, {after}");
        }
        return format!("[{inside}]");
    }
    let last = numbers.len() - 1;
    let parts: Vec<String> = c
        .authors
        .iter()
        .zip(&numbers)
        .enumerate()
        .map(|(i, (authors, number))| {
            let before = note(&c.before).filter(|_| i == 0);
            let after = note(&c.after).filter(|_| i == last);
            format!(
                "{authors} [{}{number}{}]",
                before.map(|b| format!("{b} ")).unwrap_or_default(),
                after.map(|a| format!(", {a}")).unwrap_or_default()
            )
        })
        .collect();
    parts.join(", ")
}

// a tie keeps the note's words together, and `--` is a dash
fn note_text(note: &str) -> String {
    note.replace("--", "\u{2013}").replace('~', "\u{a0}")
}

/// How `\citet` names the authors: `Smith`, `Smith and Jones` or `Smith et al.`.
fn author_names(entry: &Entry) -> String {
    let raw = entry.field("author").or_else(|| entry.field("editor"));
    let (names, others) = split_names(raw.unwrap_or(""));
    match &names[..] {
        [] => {
            let fallback = entry.field("organization").or(entry.field("title"));
            fallback.map_or(entry.key.clone(), |v| bib::text(v, false))
        }
        [one] if !others => one.last.clone(),
        [one, two] if !others => format!("{} and {}", one.last, two.last),
        [first, ..] => format!("{} et al.", first.last),
    }
}

/// A name from a field of names, as text.
struct Name {
    first: String,
    last: String,
}

impl Name {
    /// The name as the reference list sets it: "Ann Smith".
    fn full(&self) -> String {
        match self.first.is_empty() {
            true => self.last.clone(),
            false => format!("{} {}", self.first, self.last),
        }
    }
}

/// The names of a field of names, split at each `and` outside braces,
/// and whether the list ends with `and others`. A name is "Last, First"
/// or "First Last", where the last name is the last word.
fn split_names(raw: &str) -> (Vec<Name>, bool) {
    let mut names: Vec<Vec<&str>> = vec![Vec::new()];
    for word in outside_braces(raw, char::is_whitespace) {
        match word.eq_ignore_ascii_case("and") {
            true => names.push(Vec::new()),
            false => names.last_mut().expect("a name").push(word),
        }
    }
    names.retain(|name| !name.is_empty());
    let others = names.last().is_some_and(|name| *name == ["others"]);
    if others {
        names.pop();
    }
    let names = names
        .iter()
        .map(|words| {
            let name = words.join(" ");
            let parts = outside_braces(&name, |c| c == ',');
            let (first, last) = match &parts[..] {
                [last, .., first] => (first.to_string(), last.to_string()),
                _ => match words.split_last() {
                    Some((last, first)) => (first.join(" "), last.to_string()),
                    None => (String::new(), String::new()),
                },
            };
            Name {
                first: bib::text(&first, false),
                last: bib::text(&last, false),
            }
        })
        .collect();
    (names, others)
}

/// The pieces of `text` between the characters that `at` names
/// outside braces, trimmed, with empty pieces left out.
fn outside_braces(text: &str, at: impl Fn(char) -> bool) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            c if depth == 0 && at(c) => {
                pieces.push(text[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    pieces.push(text[start..].trim());
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

/// The order of a sorted reference list: the first author's last name,
/// the year, then the title, each in lower case.
fn sort_key(entry: &Entry) -> (String, String, String) {
    let names = entry.field("author").or(entry.field("editor"));
    let (names, _) = split_names(names.unwrap_or(""));
    let last = names.first().map_or("", |name| name.last.as_str());
    let field = |name| bib::text(entry.field(name).unwrap_or(""), false).to_lowercase();
    (last.to_lowercase(), field("year"), field("title"))
}

const ITALIC: Style = Style {
    bold: false,
    italic: true,
    mono: false,
    colour: None,
};

const MONO: Style = Style {
    bold: false,
    italic: false,
    mono: true,
    colour: None,
};

/// The entry as the reference list sets it: the authors, the title,
/// where and when it appeared, the url and the note, each ending with
/// a period.
fn bibitem(entry: &Entry) -> Vec<Inline> {
    let field = |name| {
        entry
            .field(name)
            .map(|value| bib::text(value, false))
            .filter(|value| !value.is_empty())
    };
    let kind = entry.kind.as_str();
    let whole = matches!(
        kind,
        "book" | "inbook" | "booklet" | "manual" | "proceedings" | "phdthesis"
    );

    let plain = |text: Option<String>| text.map(|text| words(&text, Style::default()));
    let mut venue = match kind {
        "article" => vec![field("journal").map(|journal| words(&journal, ITALIC))],
        "inproceedings" | "conference" | "incollection" => {
            vec![field("booktitle").map(|booktitle| {
                let mut piece = words("In", Style::default());
                piece.push(Inline::Space);
                piece.extend(words(&booktitle, ITALIC));
                piece
            })]
        }
        "phdthesis" | "mastersthesis" => {
            let default = match kind {
                "phdthesis" => "PhD thesis",
                _ => "Master\u{2019}s thesis",
            };
            vec![
                plain(field("type").or(Some(default.into()))),
                plain(field("school")),
            ]
        }
        "techreport" => {
            let mut report = field("type").unwrap_or("Technical report".into());
            if let Some(number) = field("number") {
                report = format!("{report} {number}");
            }
            vec![plain(Some(report)), plain(field("institution"))]
        }
        _ => vec![plain(field("howpublished"))],
    };
    let number = field("number").filter(|_| kind != "techreport");
    let volume = match (field("volume"), number) {
        (Some(volume), Some(number)) => Some(format!("{volume}({number})")),
        (Some(volume), None) => Some(volume),
        (None, Some(number)) => Some(format!("number {number}")),
        (None, None) => None,
    };
    let date = match (field("month"), field("year")) {
        (Some(month), Some(year)) => Some(format!("{month} {year}")),
        (month, year) => month.or(year),
    };
    venue.extend([
        plain(field("publisher").or(field("organization"))),
        plain(volume),
        plain(entry.field("pages").map(pages)),
        plain(date),
    ]);

    let title = entry.field("title").map(|title| match whole {
        true => words(&bib::text(title, false), ITALIC),
        false => words(&bib::text(title, true), Style::default()),
    });
    let sections = [
        Some(names(entry)).filter(|names| !names.is_empty()),
        title,
        Some(join(venue.into_iter().flatten())),
        // a url is set as typed, with no dashes or curled quotes
        entry.field("url").map(|url| words(url, MONO)),
        field("note").map(|note| words(&note, Style::default())),
    ];
    let mut out = Vec::new();
    for mut section in sections.into_iter().flatten() {
        if section.is_empty() {
            continue;
        }
        end_sentence(&mut section);
        if !out.is_empty() {
            out.push(Inline::Space);
        }
        out.extend(section);
    }
    out
}

/// The authors, or the editors followed by "editor" or "editors".
fn names(entry: &Entry) -> Vec<Inline> {
    if let Some(authors) = entry.field("author") {
        return words(&name_list(authors), Style::default());
    }
    let Some(editors) = entry.field("editor") else {
        return Vec::new();
    };
    let label = match split_names(editors) {
        (names, false) if names.len() == 1 => "editor",
        _ => "editors",
    };
    words(
        &format!("{}, {label}", name_list(editors)),
        Style::default(),
    )
}

/// The names of a field as the reference list sets them: "A, B, and C".
fn name_list(raw: &str) -> String {
    let (names, others) = split_names(raw);
    let mut names: Vec<String> = names.iter().map(Name::full).collect();
    match (names.len(), others) {
        (0, _) => String::new(),
        (1, false) => names.remove(0),
        (1, true) => format!("{} et al.", names[0]),
        (_, true) => format!("{}, et al.", names.join(", ")),
        (2, false) => format!("{} and {}", names[0], names[1]),
        (n, false) => format!("{}, and {}", names[..n - 1].join(", "), names[n - 1]),
    }
}

/// "pages 3–7" or "page 3".
fn pages(raw: &str) -> String {
    let pages = bib::text(&raw.replace("--", "-").replace('-', "--"), false);
    match pages.contains(['\u{2013}', ',', '+']) {
        true => format!("pages {pages}"),
        false => format!("page {pages}"),
    }
}

/// Words with a space between each, in one style.
fn words(text: &str, style: Style) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Text(word.to_string(), style, 0..0));
    }
    out
}

/// The pieces with a comma and a space between each.
fn join(pieces: impl Iterator<Item = Vec<Inline>>) -> Vec<Inline> {
    let mut out = Vec::new();
    for piece in pieces {
        if !out.is_empty() {
            out.push(Inline::Text(",".into(), Style::default(), 0..0));
            out.push(Inline::Space);
        }
        out.extend(piece);
    }
    out
}

/// A period after `section`, unless it ends with one, or with `?` or `!`.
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
    use crate::doc::{self, Inline};

    const BIB: &str = "\
@article{smith1981, title={Identification of {common} molecular subsequences},
  author={Smith, Temple F and Waterman, Michael S and others},
  journal={Journal of molecular biology}, volume={147}, number={1},
  pages={195--197}, year={1981}}
@article{altschul1990, title={Basic local alignment search tool},
  author={Altschul, Stephen F and Gish, Warren and Miller, Webb},
  journal={J. Mol. Biol.}, volume={215}, pages={403--410}, year={1990}}
@inproceedings{olson2018, title={{ULTRA}: A model}, author={Olson, Daniel and Wheeler, Travis},
  booktitle={Proceedings of ACM}, pages={37--46}, year={2018}}
@book{durbin1998, title={Biological sequence analysis},
  author={Durbin, Richard}, publisher={Cambridge}, year={1998}}
@misc{eddy2017, author={Sean R. Eddy}, title={Thread count}, howpublished={Blog},
  year={2017}, url={http://example.org/a}, note={Accessed: 2026}}
";

    fn bibs() -> HashMap<String, String> {
        HashMap::from([("refs".to_string(), BIB.to_string())])
    }

    fn resolved(style: &str, body: &str) -> Document {
        let source = format!(
            "\\documentclass{{article}}\n\\usepackage{{natbib}}\n\\begin{{document}}\n{body}\n\
             \\bibliographystyle{{{style}}}\n\\bibliography{{refs}}\n\\end{{document}}\n"
        );
        let mut document =
            doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
        resolve(&mut document, &bibs()).unwrap_or_else(|e| panic!("{}", e.display(&source)));
        document
    }

    fn citations(document: &Document) -> Vec<String> {
        let mut found = Vec::new();
        let mut blocks = document.blocks.clone();
        for_each_cite(&mut blocks, &mut |c| found.push(c.text.clone()));
        found
    }

    fn items(document: &Document) -> Vec<(String, usize)> {
        document
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Bibliography { items, .. } => Some(items),
                _ => None,
            })
            .expect("a bibliography")
            .iter()
            .map(|i| (i.key.clone(), i.number))
            .collect()
    }

    #[test]
    fn unsrt_numbers_in_order_of_first_citation() {
        let d = resolved(
            "unsrt",
            "\\cite{smith1981} \\citep{olson2018,smith1981} \\cite{altschul1990}",
        );
        assert_eq!(citations(&d), ["[1]", "[2, 1]", "[3]"]);
        assert_eq!(
            items(&d),
            [
                ("smith1981".to_string(), 1),
                ("olson2018".to_string(), 2),
                ("altschul1990".to_string(), 3)
            ]
        );
    }

    #[test]
    fn plain_numbers_by_author_year_and_title() {
        let d = resolved(
            "plain",
            "\\cite{smith1981} \\cite{olson2018} \\cite{altschul1990} \\cite{durbin1998}",
        );
        assert_eq!(citations(&d), ["[4]", "[3]", "[1]", "[2]"]);
        let keys: Vec<_> = items(&d).into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            keys,
            ["altschul1990", "durbin1998", "olson2018", "smith1981"]
        );
    }

    #[test]
    fn only_cited_entries_appear() {
        let d = resolved("plain", "\\cite{olson2018}");
        assert_eq!(items(&d), [("olson2018".to_string(), 1)]);
    }

    #[test]
    fn citet_names_the_authors() {
        let d = resolved(
            "plain",
            "\\citet{durbin1998} \\citet{olson2018} \\citet{altschul1990} \\citet{smith1981} \
             \\citet{eddy2017}",
        );
        let numbers = citations(&d);
        assert_eq!(numbers[0], "Durbin [2]");
        assert_eq!(numbers[1], "Olson and Wheeler [4]");
        assert_eq!(numbers[2], "Altschul et al. [1]");
        assert_eq!(numbers[3], "Smith et al. [5]");
        assert_eq!(numbers[4], "Eddy [3]");
    }

    #[test]
    fn notes_go_around_the_numbers() {
        let d = resolved(
            "plainnat",
            "\\citep[p.~3]{smith1981} \\citep[see][]{smith1981} \\citep[see][pp.~3--4]{smith1981} \
             \\citet[p.~3]{smith1981,olson2018}",
        );
        assert_eq!(
            citations(&d),
            [
                "[2, p.\u{a0}3]",
                "[see 2]",
                "[see 2, pp.\u{a0}3\u{2013}4]",
                "Smith et al. [2], Olson and Wheeler [1, p.\u{a0}3]"
            ]
        );
    }

    fn rendered(document: &Document, key: &str) -> String {
        let Block::Bibliography { items, .. } = document.blocks.last().unwrap() else {
            panic!()
        };
        let item = items.iter().find(|i| i.key == key).unwrap();
        item.inlines
            .iter()
            .map(|i| match i {
                Inline::Text(t, ..) => t.clone(),
                _ => " ".into(),
            })
            .collect()
    }

    #[test]
    fn each_type_sets_names_title_venue_date_url_and_note() {
        let bib = "\
@article{art, author={Smith, Ann and Bo Jones and Cy Lee}, title={On {DNA} Repair},
  journal={J. Mol. Biol.}, volume={215}, number={3}, pages={403-410}, year={1990},
  note={In press}}
@book{boo, editor={Ann Smith and others}, title={Sequence Analysis}, publisher={CUP},
  year={1998}}
@inproceedings{inp, author={Ann Smith and Bo Jones}, title={Fast Search},
  booktitle={Proc. ACM}, pages={37--46}, month={June}, year={2018}}
@incollection{inc, author={Ann Smith}, title={A Chapter}, booktitle={Big Book},
  publisher={P}, pages={7}, year={2005}}
@phdthesis{phd, author={Ann Smith}, title={My Thesis}, school={MIT}, year={2010}}
@mastersthesis{mas, author={Ann Smith}, title={Other Thesis}, school={MIT}, year={2008}}
@techreport{tec, author={Ann Smith}, title={A Report}, institution={NIST}, number={12},
  year={2001}}
@misc{mis, author={Ann Smith}, title={A Blog Post}, howpublished={Blog}, year={2017},
  url={http://x.org/a--b_c}}";
        let d = cite_from("unsrt", bib, "art,boo,inp,inc,phd,mas,tec,mis").unwrap();
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        let got: Vec<String> = items.iter().map(|i| rendered(&d, &i.key)).collect();
        assert_eq!(
            got,
            [
                "Ann Smith, Bo Jones, and Cy Lee. On DNA repair. J. Mol. Biol., 215(3), \
                 pages 403\u{2013}410, 1990. In press.",
                "Ann Smith et al., editors. Sequence Analysis. CUP, 1998.",
                "Ann Smith and Bo Jones. Fast search. In Proc. ACM, pages 37\u{2013}46, June 2018.",
                "Ann Smith. A chapter. In Big Book, P, page 7, 2005.",
                "Ann Smith. My Thesis. PhD thesis, MIT, 2010.",
                "Ann Smith. Other thesis. Master\u{2019}s thesis, MIT, 2008.",
                "Ann Smith. A report. Technical report 12, NIST, 2001.",
                "Ann Smith. A blog post. Blog, 2017. http://x.org/a--b_c.",
            ]
        );
    }

    #[test]
    fn italic_marks_the_venue_and_a_whole_work() {
        let bib = "@article{a, title={T}, journal={J}}\n@book{b, title={B}, publisher={P}}";
        let d = cite_from("unsrt", bib, "a,b").unwrap();
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        let italic: Vec<Vec<&str>> = items
            .iter()
            .map(|item| {
                item.inlines
                    .iter()
                    .filter_map(|i| match i {
                        Inline::Text(t, style, _) if style.italic => Some(t.as_str()),
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        assert_eq!(italic, [vec!["J."], vec!["B."]]);
    }

    #[test]
    fn the_sorted_styles_order_by_last_name_year_and_title() {
        let bib = "\
@misc{late, author={Ann Smith}, title={B}, year={2001}}
@misc{early, author={Smith, Cy and Bo Abel}, title={Z}, year={1990}}
@misc{title, author={Ann Smith}, title={A}, year={2001}}
@misc{abel, author={Bo Abel}, title={Y}, year={2020}}";
        let keys = "late,early,title,abel";
        let order = |style| {
            let d = cite_from(style, bib, keys).unwrap();
            items(&d)
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        for style in ["plain", "plainnat"] {
            assert_eq!(order(style), ["abel", "early", "title", "late"], "{style}");
        }
        for style in ["unsrt", "unsrtnat"] {
            assert_eq!(order(style), ["late", "early", "title", "abel"], "{style}");
        }
    }

    #[test]
    fn names_split_at_and_into_first_and_last() {
        let (names, others) =
            split_names("Smith, Ann B. and Vincent van Gogh and {Barnes and Noble} and others");
        let got: Vec<(&str, &str)> = names
            .iter()
            .map(|n| (n.first.as_str(), n.last.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("Ann B.", "Smith"),
                ("Vincent van", "Gogh"),
                ("", "Barnes and Noble")
            ]
        );
        assert!(others);
        assert_eq!(
            name_list("Ann Smith and Bo Jones and others"),
            "Ann Smith, Bo Jones, et al."
        );
    }

    fn failure(body: &str, bibs: &HashMap<String, String>) -> String {
        let source =
            format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n");
        let mut document = doc::build(&source, "today").unwrap();
        resolve(&mut document, bibs)
            .expect_err("an error")
            .display(&source)
    }

    #[test]
    fn an_unknown_key_is_an_error_at_the_citation() {
        let source = "\\documentclass{article}\n\\begin{document}\nSee \\cite{smith1981,nope}.\n\
                      \\bibliographystyle{plain}\\bibliography{refs}\n\\end{document}\n";
        let mut document = doc::build(source, "today").unwrap();
        let error = resolve(&mut document, &bibs()).expect_err("an error");
        assert_eq!(
            error.display(source),
            "3:5: no entry `nope` in the bibliography files"
        );
    }

    #[test]
    fn a_citation_without_a_bibliography_is_an_error() {
        assert_eq!(
            failure("\\cite{a}", &HashMap::new()),
            "3:1: a citation needs a `\\bibliography` to name its entries"
        );
    }

    #[test]
    fn a_bib_file_problem_is_an_error_at_the_bibliography() {
        let source = "\\documentclass{article}\n\\begin{document}\n\\bibliography{refs,more}\n\
                      \\end{document}\n";
        let mut document = doc::build(source, "today").unwrap();
        let broken = HashMap::from([("refs".to_string(), "@misc{a,\n title {x}}".to_string())]);
        let error = resolve(&mut document, &broken).expect_err("an error");
        assert_eq!(
            error.display(source),
            "3:1: refs.bib:2:8: expected `=` after the field name"
        );
        let missing = HashMap::from([("refs".to_string(), String::new())]);
        let error = resolve(&mut document, &missing).expect_err("an error");
        assert_eq!(error.display(source), "3:1: no text for `more.bib`");
    }

    #[test]
    fn a_cited_entry_with_a_crossref_is_an_error_at_the_field() {
        let bib = "@inproceedings{a,\n  title = {T},\n  crossref = {conf}}\n\
                   @proceedings{conf, title = {C}, year = 2020}\n";
        assert_eq!(
            cite_from("plain", bib, "a").unwrap_err(),
            "4:1: refs.bib:3:15: falx does not read `crossref` yet, which the cited entry `a` uses"
        );
        // only a cited entry is refused
        let bib = format!("{bib}@misc{{b, title = {{B}}}}\n");
        assert!(cite_from("plain", &bib, "b").is_ok());
    }

    fn cite_from(style: &str, bib: &str, keys: &str) -> Result<Document, String> {
        let source = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\cite{{{keys}}}\
             \\bibliographystyle{{{style}}}\n\
             \\bibliography{{refs}}\n\\end{{document}}\n"
        );
        let mut document = doc::build(&source, "today").unwrap();
        let bibs = HashMap::from([("refs".to_string(), bib.to_string())]);
        match resolve(&mut document, &bibs) {
            Ok(()) => Ok(document),
            Err(e) => Err(e.display(&source)),
        }
    }

    #[test]
    fn a_printable_field_of_a_cited_entry_follows_the_text_rule() {
        let bib = "@article{a,\n  title = {Over \u{436}},\n  year = 2000}\n\
                   @misc{b, url = {http://x.org/\u{436}}}";
        assert_eq!(
            cite_from("plain", bib, "a").unwrap_err(),
            "4:1: refs.bib:2:17: falx does not accept a typed `\u{436}` in text"
        );
        assert_eq!(
            cite_from("plain", bib, "b").unwrap_err(),
            "4:1: refs.bib:4:30: falx does not accept a typed `\u{436}` in text"
        );
        let macro_bib = "@string{s = {x \u{436}}}\n@book{a, title = {A } # s}";
        assert_eq!(
            cite_from("plain", macro_bib, "a").unwrap_err(),
            "4:1: refs.bib:1:16: falx does not accept a typed `\u{436}` in text"
        );
    }

    #[test]
    fn uncited_entries_and_unprintable_fields_are_not_checked() {
        let bib = "@article{a, title = {A}, abstract = {\u{436}}, year = 2000}\n\
                   @article{b, title = {\u{436}}}";
        assert!(cite_from("plain", bib, "a").is_ok());
    }

    #[test]
    fn a_greek_letter_in_a_cited_title_is_set_and_listed() {
        let bib = "@article{a, title = {On \u{3b1}-helices}, journal = {\u{3a9}}, \
                   url = {\u{3b2}}, year = 2000}";
        let d = cite_from("plain", bib, "a").unwrap();
        assert_eq!(
            rendered(&d, "a"),
            "On \u{3b1}-helices. \u{3a9}, 2000. \u{3b2}."
        );
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        assert_eq!(items[0].greek, ['\u{3a9}', '\u{3b1}', '\u{3b2}']);
    }
}
