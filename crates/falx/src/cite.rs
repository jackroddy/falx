//! Citations: which entries a document cites, the numbers they get, the
//! text of each citation, and the entries as the bibliography lists them.

use std::collections::HashMap;

use crate::bib::{self, Entry};
use crate::bst;
use crate::colour::Colour;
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
/// in a field that a cited entry prints. That error is at the
/// `\bibliography` and names the line and column in the `.bib` file.
/// Entries are numbered in order of first citation for `unsrt` and
/// `unsrtnat`. `plain` sorts them by author, year and title, and
/// `plainnat` by author, year and key, each as its `.bst` file does.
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
        check_printed(entry, style, file, &bibs[&file.name])?;
    }
    bst::sort(&mut cited, style);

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
                    inlines: bibitem(entry, style),
                    greek: greek(entry, style),
                    url: prints_url(entry, style),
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

/// The fields of `entry` that [`bibitem`] and [`author_names`] print.
fn printed(entry: &Entry, style: BibStyle) -> Vec<&'static str> {
    let mut names = vec!["title", "month", "note"];
    names.push(match entry.field("author") {
        Some(_) => "author",
        None => "editor",
    });
    names.push(match entry.field("year") {
        Some(_) => "year",
        None => "date",
    });
    if people(entry).0.is_empty() {
        names.push("organization");
    }
    let kind = entry.kind.as_str();
    names.extend_from_slice(match kind {
        "article" => &["journal", "volume", "number", "pages"],
        "inproceedings" | "conference" => {
            &["booktitle", "pages", "address", "organization", "publisher"]
        }
        "incollection" => &[
            "booktitle",
            "editor",
            "volume",
            "series",
            "number",
            "chapter",
            "type",
            "pages",
            "publisher",
            "address",
            "edition",
        ],
        "book" => &["publisher", "address", "edition"],
        "inbook" => &[
            "volume",
            "series",
            "number",
            "chapter",
            "type",
            "pages",
            "publisher",
            "address",
            "edition",
        ],
        "manual" => &["organization", "address", "edition"],
        "proceedings" => &[
            "editor",
            "volume",
            "series",
            "number",
            "address",
            "organization",
            "publisher",
        ],
        "techreport" => &["type", "number", "institution", "address"],
        "phdthesis" | "mastersthesis" => &["school", "address"],
        "unpublished" => &[],
        "booklet" if entry.field("journal").is_some() => &[
            "howpublished",
            "journal",
            "volume",
            "number",
            "pages",
            "publisher",
        ],
        "booklet" => &["howpublished", "publisher"],
        _ => &["howpublished"],
    });
    names.extend_from_slice(identifiers(entry, style));
    names
}

/// The fields among `isbn`, `issn`, `doi` and `url` that the reference
/// list prints for `entry`, in the order it prints them.
fn identifiers(entry: &Entry, style: BibStyle) -> &'static [&'static str] {
    // `plain` and `unsrt` print none of them. the natbib styles set
    // an entry type they do not know as `misc`
    if !matches!(style, BibStyle::PlainNat | BibStyle::UnsrtNat) {
        return &[];
    }
    match entry.kind.as_str() {
        "article" => &["issn", "doi", "url"],
        "book" | "inbook" | "booklet" | "incollection" | "inproceedings" | "conference"
        | "proceedings" => &["isbn", "doi", "url"],
        "manual" | "mastersthesis" | "phdthesis" | "techreport" | "unpublished" => &["url"],
        _ => &["issn", "url"],
    }
}

/// Check each typed character of the fields `entry` prints. `text` is
/// the file the entry is from.
fn check_printed(entry: &Entry, style: BibStyle, file: &BibFile, text: &str) -> Result<(), Error> {
    let printed = printed(entry, style);
    for field in &entry.fields {
        if !printed.contains(&field.name.as_str()) {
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

/// The Greek letters typed in the fields `entry` prints, sorted, each once.
fn greek(entry: &Entry, style: BibStyle) -> Vec<char> {
    let printed = printed(entry, style);
    let mut letters: Vec<char> = entry
        .fields
        .iter()
        .filter(|field| printed.contains(&field.name.as_str()))
        .flat_map(|field| field.value.chars())
        .filter(|c| crate::math::upgreek(*c).is_some())
        .collect();
    letters.sort_unstable();
    letters.dedup();
    letters
}

fn prints_url(entry: &Entry, style: BibStyle) -> bool {
    identifiers(entry, style).iter().any(|&name| {
        matches!(name, "url" | "doi") && entry.field(name).is_some_and(|v| !v.trim().is_empty())
    })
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

/// An author as BibTeX splits a name: `First von Last`, `von Last, First`
/// or `von Last, Jr, First`.
struct Person {
    first: String,
    last: String,
    jr: String,
}

/// The names in an entry's `author` field, or its `editor` when it has
/// none, and whether the list ends with `and others`.
fn people(entry: &Entry) -> (Vec<Person>, bool) {
    let raw = entry.field("author").or_else(|| entry.field("editor"));
    names_in(raw.unwrap_or(""))
}

/// The names in a field of names, and whether it ends with `and others`.
fn names_in(raw: &str) -> (Vec<Person>, bool) {
    let mut names: Vec<Vec<&str>> = vec![Vec::new()];
    for word in name_words(raw) {
        if word.eq_ignore_ascii_case("and") {
            names.push(Vec::new());
        } else if let Some(name) = names.last_mut() {
            name.push(word);
        }
    }
    let mut people: Vec<Person> = names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| person(&name.join(" ")))
        .collect();
    let others = people
        .last()
        .is_some_and(|p| p.first.is_empty() && p.last == "others");
    if others {
        people.pop();
    }
    (people, others)
}

fn person(name: &str) -> Person {
    let commas = top_level(name, ',');
    if let (Some(&first_comma), Some(&last_comma)) = (commas.first(), commas.last()) {
        let jr = match first_comma == last_comma {
            true => "",
            false => &name[first_comma + 1..last_comma],
        };
        return Person {
            last: name[..first_comma].trim().to_string(),
            first: name[last_comma + 1..].trim().to_string(),
            jr: jr.trim().to_string(),
        };
    }
    let words = name_words(name);
    let mut start = words.len().saturating_sub(1);
    // a lower case word before the last name belongs to it, as in `van Gogh`
    while start > 1
        && words[start - 1]
            .chars()
            .next()
            .is_some_and(char::is_lowercase)
    {
        start -= 1;
    }
    Person {
        first: words[..start].join(" "),
        last: words[start..].join(" "),
        jr: String::new(),
    }
}

/// The words of `text` between spaces outside braces.
fn name_words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c.is_whitespace() && depth == 0 {
            if let Some(from) = start.take() {
                words.push(&text[from..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(from) = start {
        words.push(&text[from..]);
    }
    words
}

/// The byte offsets of `target` outside braces.
fn top_level(text: &str, target: char) -> Vec<usize> {
    let mut depth = 0usize;
    let mut found = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            c if c == target && depth == 0 => found.push(i),
            _ => {}
        }
    }
    found
}

/// How `\citet` names the authors: `Smith`, `Smith and Jones` or `Smith et al.`.
fn author_names(entry: &Entry) -> String {
    let raw = entry.field("author").or_else(|| entry.field("editor"));
    let raw = raw.unwrap_or("");
    if bst::names(raw).is_empty() {
        let fallback = entry.field("organization").or(entry.field("title"));
        return fallback.map_or(entry.key.clone(), |v| bib::text(v, false));
    }
    bst::format_lab_names(raw)
}

/// The names in a field of names as the bibliography lists them, as
/// `{ff~}{vv~}{ll}{, jj}` in each `.bst` falx accepts:
/// `Ann Smith, Bo Jones, and Cy Lee, Jr.`.
fn name_list(raw: &str) -> String {
    let (people, others) = names_in(raw);
    let mut names: Vec<String> = people
        .iter()
        .map(|p| {
            let mut name = bib::text(&format!("{} {}", p.first, p.last), false);
            if !p.jr.is_empty() {
                name = format!("{name}, {}", bib::text(&p.jr, false));
            }
            name
        })
        .collect();
    match (names.len(), others) {
        (0, _) => String::new(),
        (1, false) => names.remove(0),
        (1, true) => format!("{} et al.", names[0]),
        (_, true) => format!("{}, et al.", names.join(", ")),
        (2, false) => format!("{} and {}", names[0], names[1]),
        (n, false) => format!("{}, and {}", names[..n - 1].join(", "), names[n - 1]),
    }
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

/// The entry as the `.bst` file of `style` sets it, function by function.
fn bibitem(entry: &Entry, style: BibStyle) -> Vec<Inline> {
    let field = |name: &str| {
        entry
            .field(name)
            .map(|value| bib::text(value, false))
            .filter(|value| !value.is_empty())
    };
    let has = |name: &str| field(name).is_some();
    let plain = |text: Option<String>| text.map(|t| piece(&t, Style::default()));
    let italic = |text: Option<String>| text.map(|t| piece(&t, ITALIC));
    let natbib = matches!(style, BibStyle::PlainNat | BibStyle::UnsrtNat);

    let year = field("year").or_else(|| field("date").map(|d| d.chars().take(4).collect()));
    let date = match (field("month"), year) {
        (Some(month), Some(year)) => Some(format!("{month} {year}")),
        (month, year) => month.or(year),
    };
    let mut volume = field("volume").unwrap_or_default();
    if let Some(number) = field("number") {
        volume.push_str(&format!("({number})"));
    }
    if let Some(pages) = field("pages") {
        if !volume.is_empty() {
            volume.push(':');
        }
        volume.push_str(&pages);
    }
    let vol_num_pages = Some(volume).filter(|v| !v.is_empty());
    let pages = field("pages").map(|p| match p.contains('\u{2013}') {
        true => format!("pages {p}"),
        false => format!("page {p}"),
    });
    let chapter_pages = match field("chapter") {
        None => pages.clone(),
        Some(chapter) => {
            let kind = field("type").map_or("chapter".into(), |t| t.to_lowercase());
            let mut out = format!("{kind} {chapter}");
            if let Some(pages) = &pages {
                out.push_str(&format!(", {pages}"));
            }
            Some(out)
        }
    };
    // format.title sets the title in sentence case, and format.btitle
    // emphasizes it and keeps its case
    let title = plain(entry.field("title").map(|t| bib::text(t, true)));
    let btitle = italic(field("title"));
    let authors = plain(entry.field("author").map(name_list));
    let editors = plain(editors(entry));
    // TODO: article, inproceedings, booklet and the theses fall back
    // to the editors when there is no author, where their `.bst`
    // functions print no names
    let names = plain(Some(name_list(
        entry
            .field("author")
            .or_else(|| entry.field("editor"))
            .unwrap_or(""),
    )));

    let mut out = Output::default();
    let kind = entry.kind.as_str();
    match kind {
        "article" => {
            out.output(names);
            out.new_block();
            out.output(title);
            out.new_block();
            out.output(italic(field("journal")));
            out.output(plain(vol_num_pages));
            out.output(plain(date));
        }
        "book" | "inbook" => {
            out.output(if has("author") { authors } else { editors });
            out.new_block();
            out.output(btitle);
            if kind == "inbook" {
                out.output(bvolume(entry));
                out.output(plain(chapter_pages));
            }
            out.new_block();
            if kind == "inbook" {
                out.output(plain(number_series(entry, out.mid_sentence())));
            }
            out.new_sentence();
            out.output(plain(field("publisher")));
            out.output(plain(field("address")));
            out.output(plain(edition(entry, out.mid_sentence())));
            out.output(plain(date));
        }
        "incollection" => {
            out.output(authors);
            out.new_block();
            out.output(title);
            out.new_block();
            out.output(in_booktitle(entry, true));
            out.output(bvolume(entry));
            out.output(plain(number_series(entry, out.mid_sentence())));
            out.output(plain(chapter_pages));
            out.new_sentence();
            out.output(plain(field("publisher")));
            out.output(plain(field("address")));
            out.output(plain(edition(entry, out.mid_sentence())));
            out.output(plain(date));
        }
        "inproceedings" | "conference" => {
            out.output(names);
            out.new_block();
            out.output(title);
            out.new_block();
            // TODO: `inproceedings` in the `.bst` files names the
            // editors here too
            out.output(in_booktitle(entry, false));
            out.output(plain(pages));
            out.output(plain(field("address")));
            out.output(plain(date));
            out.output(plain(field("organization")));
            out.output(plain(field("publisher")));
        }
        "manual" if !natbib && !has("author") => {
            if has("organization") {
                out.output(plain(field("organization")));
                out.output(plain(field("address")));
            }
            out.new_block();
            out.output(btitle);
            if !has("organization") {
                if has("address") {
                    out.new_block();
                }
                out.output(plain(field("address")));
            }
            out.output(plain(edition(entry, out.mid_sentence())));
            out.output(plain(date));
        }
        "manual" => {
            out.output(authors);
            out.new_block();
            out.output(btitle);
            if has("organization") || has("address") {
                out.new_block();
            }
            out.output(plain(field("organization")));
            out.output(plain(field("address")));
            out.output(plain(edition(entry, out.mid_sentence())));
            out.output(plain(date));
        }
        "proceedings" => {
            if natbib || has("editor") {
                out.output(editors);
            } else {
                out.output(plain(field("organization")));
            }
            out.new_block();
            out.output(btitle);
            out.output(bvolume(entry));
            out.output(plain(number_series(entry, out.mid_sentence())));
            if natbib || has("address") {
                out.output(plain(field("address")));
                out.output(plain(date));
                out.new_sentence();
                if natbib || has("editor") {
                    out.output(plain(field("organization")));
                }
                out.output(plain(field("publisher")));
            } else {
                if has("editor") {
                    if has("organization") || has("publisher") {
                        out.new_sentence();
                    }
                    out.output(plain(field("organization")));
                } else if has("publisher") {
                    out.new_sentence();
                }
                out.output(plain(field("publisher")));
                out.output(plain(date));
            }
        }
        "techreport" => {
            out.output(authors);
            out.new_block();
            out.output(title);
            out.new_block();
            let kind = entry.field("type").filter(|_| has("type"));
            let number = field("number");
            let report = match (kind, &number) {
                (Some(kind), Some(_)) => bib::text(kind, false),
                (Some(kind), None) => bib::text(kind, true),
                (None, Some(_)) => "Technical Report".into(),
                (None, None) => "Technical report".into(),
            };
            out.output(plain(Some(match number {
                Some(number) => format!("{report} {number}"),
                None => report,
            })));
            out.output(plain(field("institution")));
            out.output(plain(field("address")));
            out.output(plain(date));
        }
        "phdthesis" | "mastersthesis" => {
            out.output(names);
            out.new_block();
            out.output(if kind == "phdthesis" { btitle } else { title });
            out.new_block();
            out.output(plain(Some(
                if kind == "phdthesis" {
                    "PhD thesis"
                } else {
                    "Master\u{2019}s thesis"
                }
                .into(),
            )));
            out.output(plain(field("school")));
            out.output(plain(field("address")));
            out.output(plain(date));
        }
        "unpublished" => {
            out.output(authors);
            out.new_block();
            out.output(title);
            out.new_block();
            out.output(plain(field("note")));
            out.output(plain(date));
        }
        "booklet" => {
            out.output(names);
            out.new_block();
            out.output(title);
            out.new_block();
            let journal = field("journal");
            let volume = journal.as_ref().and(vol_num_pages);
            out.output(plain(field("howpublished")));
            out.output(italic(journal));
            out.output(plain(volume));
            out.output(plain(field("publisher")));
            out.output(plain(date));
        }
        _ => {
            out.output(authors);
            if has("title") || has("howpublished") {
                out.new_block();
            }
            out.output(title);
            if has("howpublished") {
                out.new_block();
            }
            out.output(plain(field("howpublished")));
            out.output(plain(date));
        }
    }

    for &name in identifiers(entry, style) {
        // `\url` and `\doi` set the address as typed, with no
        // dashes or curled quotes
        let value = match name {
            "doi" | "url" => entry
                .field(name)
                .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")),
            _ => field(name),
        };
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            continue;
        };
        let (label, style) = match name {
            "isbn" => ("ISBN", Style::default()),
            "issn" => ("ISSN", Style::default()),
            "doi" => ("doi:", Style::default()),
            _ => ("URL", MONO),
        };
        let mut piece = piece(label, Style::default());
        piece.push(Inline::Space);
        words(&mut piece, &value, style);
        out.new_block();
        out.output(Some(piece));
    }
    if kind != "unpublished" {
        out.new_block();
        out.output(plain(field("note")));
    }
    out.finish()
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
    /// sentence or a block. An empty piece adds nothing.
    fn output(&mut self, piece: Option<Vec<Inline>>) {
        let Some(piece) = piece.filter(|p| !p.is_empty()) else {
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
        if !self.inlines.is_empty() {
            end_sentence(&mut self.inlines);
        }
        self.inlines
    }
}

/// The editors as `format.editors` sets them: `Ann Smith, editor`.
fn editors(entry: &Entry) -> Option<String> {
    let raw = entry.field("editor")?;
    let (people, others) = names_in(raw);
    // `num.names$` counts `others` as a name
    match people.len() + others as usize {
        0 => None,
        1 => Some(format!("{}, editor", name_list(raw))),
        _ => Some(format!("{}, editors", name_list(raw))),
    }
}

/// The book an entry is part of, as `format.in.ed.booktitle` sets it:
/// "In Ann Smith, editor, *Big Book*".
fn in_booktitle(entry: &Entry, with_editors: bool) -> Option<Vec<Inline>> {
    let title = bib::text(entry.field("booktitle")?, false);
    if title.is_empty() {
        return None;
    }
    let mut out = piece("In", Style::default());
    if let Some(editors) = editors(entry).filter(|_| with_editors) {
        out.push(Inline::Space);
        words(&mut out, &format!("{editors},"), Style::default());
    }
    out.push(Inline::Space);
    words(&mut out, &title, ITALIC);
    Some(out)
}

/// The volume as `format.bvolume` sets it: "volume 3 of *Series*".
fn bvolume(entry: &Entry) -> Option<Vec<Inline>> {
    let volume = bib::text(entry.field("volume")?, false);
    if volume.is_empty() {
        return None;
    }
    let mut out = piece(&format!("volume {volume}"), Style::default());
    let series = bib::text(entry.field("series").unwrap_or(""), false);
    if !series.is_empty() {
        out.push(Inline::Space);
        out.push(Inline::Text("of".into(), Style::default(), 0..0));
        out.push(Inline::Space);
        words(&mut out, &series, ITALIC);
    }
    Some(out)
}

/// The number and series as `format.number.series` sets them: "number 4
/// in Series", or the series alone. A volume takes their place.
fn number_series(entry: &Entry, mid_sentence: bool) -> Option<String> {
    let field =
        |name: &str| Some(bib::text(entry.field(name)?, false)).filter(|value| !value.is_empty());
    if field("volume").is_some() {
        return None;
    }
    let Some(number) = field("number") else {
        return field("series");
    };
    let word = if mid_sentence { "number" } else { "Number" };
    Some(match field("series") {
        Some(series) => format!("{word} {number} in {series}"),
        None => format!("{word} {number}"),
    })
}

/// The edition as `format.edition` sets it: "second edition".
fn edition(entry: &Entry, mid_sentence: bool) -> Option<String> {
    let raw = entry.field("edition")?;
    let mut edition = bib::text(raw, true);
    if edition.is_empty() {
        return None;
    }

    // mid-sentence `change.case$` takes "l" and lowercases the first
    // letter too, unless it is in braces or an escape
    if mid_sentence
        && raw
            .trim_start()
            .starts_with(|c: char| c.is_ascii_alphabetic())
    {
        edition = edition[..1].to_ascii_lowercase() + &edition[1..];
    }
    Some(format!("{edition} edition"))
}

/// Words with a space between each, in one style.
fn piece(text: &str, style: Style) -> Vec<Inline> {
    let mut out = Vec::new();
    words(&mut out, text, style);
    out
}

fn words(out: &mut Vec<Inline>, text: &str, style: Style) {
    for (i, word) in text.split(' ').filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Text(word.to_string(), style, 0..0));
    }
}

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
    use crate::doc;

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
    fn the_sorted_styles_order_entries_as_their_bst_files_do() {
        // each order is pdflatex's
        let bib = "\
@manual{zman, title={M}, organization={The Acme Group}}
@proceedings{bpro, title={P}, organization={Zeta}, year={2001}}
@misc{amis, author={Mo Mo}, title={X}}
@misc{kmis, key={Lee}, title={Y}}
@article{three, author={Ann Smith and Bo Jones and Cy Lee}, title={Z}, year={1990}}
@article{two, author={Ann Smith and Cy Lee}, title={A}, year={2001}}
@book{vonb, editor={de Gaulle, Charles}, title={B}, year={2001}}";
        let keys = "zman,bpro,amis,kmis,three,two,vonb";
        let order = |style| {
            let d = cite_from(style, bib, keys).unwrap();
            items(&d)
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order("plain"),
            ["zman", "vonb", "kmis", "amis", "three", "two", "bpro"]
        );
        assert_eq!(
            order("plainnat"),
            ["zman", "vonb", "kmis", "amis", "two", "three", "bpro"]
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
            "plainnat",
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
    fn entries_follow_the_plain_style() {
        let d = resolved(
            "plain",
            "\\cite{smith1981,altschul1990,olson2018,durbin1998,eddy2017}",
        );
        assert_eq!(
            rendered(&d, "smith1981"),
            "Temple F Smith, Michael S Waterman, et al. Identification of common molecular \
             subsequences. Journal of molecular biology, 147(1):195\u{2013}197, 1981."
        );
        assert_eq!(
            rendered(&d, "altschul1990"),
            "Stephen F Altschul, Warren Gish, and Webb Miller. Basic local alignment search \
             tool. J. Mol. Biol., 215:403\u{2013}410, 1990."
        );
        assert_eq!(
            rendered(&d, "olson2018"),
            "Daniel Olson and Travis Wheeler. ULTRA: A model. In Proceedings of ACM, \
             pages 37\u{2013}46, 2018."
        );
        assert_eq!(
            rendered(&d, "durbin1998"),
            "Richard Durbin. Biological sequence analysis. Cambridge, 1998."
        );
        assert_eq!(
            rendered(&d, "eddy2017"),
            "Sean R. Eddy. Thread count. Blog, 2017. Accessed: 2026."
        );
    }

    #[test]
    fn only_the_natbib_styles_print_a_misc_url() {
        let with_url = "Sean R. Eddy. Thread count. Blog, 2017. URL http://example.org/a. \
                        Accessed: 2026.";
        let without = "Sean R. Eddy. Thread count. Blog, 2017. Accessed: 2026.";
        for (style, expected) in [
            ("plain", without),
            ("unsrt", without),
            ("plainnat", with_url),
            ("unsrtnat", with_url),
        ] {
            let d = resolved(style, "\\cite{eddy2017}");
            assert_eq!(rendered(&d, "eddy2017"), expected, "{style}");
        }
    }

    #[test]
    fn the_natbib_styles_print_isbn_issn_doi_and_url() {
        let ids = "isbn={I1}, issn={I2}, doi={10.1/d}, url={http://x.org/u}, note={N}";
        let bib = format!(
            "@article{{art, author={{A B}}, title={{T}}, journal={{J}}, year={{2001}}, {ids}}}
@book{{boo, author={{A B}}, title={{T}}, publisher={{P}}, year={{2002}}, {ids}}}
@misc{{mis, author={{A B}}, title={{T}}, howpublished={{H}}, year={{2003}}, {ids}}}
@techreport{{tec, author={{A B}}, title={{T}}, institution={{S}}, year={{2004}}, {ids}}}"
        );
        let natbib = [
            (
                "art",
                "A B. T. J, 2001. ISSN I2. doi: 10.1/d. URL http://x.org/u. N.",
            ),
            (
                "boo",
                "A B. T. P, 2002. ISBN I1. doi: 10.1/d. URL http://x.org/u. N.",
            ),
            ("mis", "A B. T. H, 2003. ISSN I2. URL http://x.org/u. N."),
            (
                "tec",
                "A B. T. Technical report, S, 2004. URL http://x.org/u. N.",
            ),
        ];
        let plain = [
            ("art", "A B. T. J, 2001. N."),
            ("boo", "A B. T. P, 2002. N."),
            ("mis", "A B. T. H, 2003. N."),
            ("tec", "A B. T. Technical report, S, 2004. N."),
        ];
        for (style, expected) in [
            ("plainnat", natbib),
            ("unsrtnat", natbib),
            ("plain", plain),
            ("unsrt", plain),
        ] {
            let d = cite_from(style, &bib, "art,boo,mis,tec").unwrap();
            for (key, text) in expected {
                assert_eq!(rendered(&d, key), text, "{style} {key}");
            }
        }
    }

    #[test]
    fn a_url_and_a_doi_are_monospace_and_roman() {
        let bib = "@article{a, title={T}, doi={10.1/d}, url={http://x.org/u}}";
        let d = cite_from("plainnat", bib, "a").unwrap();
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        let mono: Vec<_> = items[0]
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Text(t, s, _) if s.mono => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(mono, ["http://x.org/u."]);
    }

    #[test]
    fn every_style_lists_given_names_in_full_with_von_and_jr() {
        let bib = "@book{king, title={A}, publisher={P}, year={1960},
  author={King, Jr., Martin Luther and von Neumann, John and Ann {de la} Mare}}";
        for style in ["plain", "unsrt", "plainnat", "unsrtnat"] {
            let source = format!(
                "\\documentclass{{article}}\n\\usepackage{{natbib}}\n\\begin{{document}}\n\
                 \\cite{{king}}\n\\bibliographystyle{{{style}}}\n\\bibliography{{refs}}\n\
                 \\end{{document}}\n"
            );
            let mut d = doc::build(&source, "today").unwrap();
            let bibs = HashMap::from([("refs".to_string(), bib.to_string())]);
            resolve(&mut d, &bibs).unwrap();
            assert_eq!(
                rendered(&d, "king"),
                "Martin Luther King, Jr., John von Neumann, and Ann de la Mare. A. P, 1960."
            );
        }
    }

    #[test]
    fn a_book_with_only_editors_names_them_as_editors() {
        let bib =
            "@book{two, title={T}, editor={Ann Smith and Bo Jones}, publisher={P}, year={2001}}
@book{one, title={T}, editor={Cy Lee}, publisher={P}, year={2003}}
@book{more, title={T}, editor={Dee Fox and others}, publisher={P}, year={2004}}
@book{both, title={T}, author={Eve Moss}, editor={Cy Lee}, publisher={P}, year={2005}}";
        let d = cite_from("plain", bib, "two,one,more,both").unwrap();
        assert_eq!(
            rendered(&d, "two"),
            "Ann Smith and Bo Jones, editors. T. P, 2001."
        );
        assert_eq!(rendered(&d, "one"), "Cy Lee, editor. T. P, 2003.");
        assert_eq!(rendered(&d, "more"), "Dee Fox et al., editors. T. P, 2004.");
        assert_eq!(rendered(&d, "both"), "Eve Moss. T. P, 2005.");
    }

    #[test]
    fn the_edition_is_lower_case_after_the_publisher() {
        let bib = "@book{a, title={T}, author={A B}, publisher={P}, edition={SECOND}, year={1998}}
@book{b, title={T}, author={A B}, address={X}, edition={{F}irst}, year={1998}}
@book{c, title={T}, author={A B}, edition={THIRD}, year={1999}}";
        let d = cite_from("plain", bib, "a,b,c").unwrap();
        assert_eq!(rendered(&d, "a"), "A B. T. P, second edition, 1998.");
        assert_eq!(rendered(&d, "b"), "A B. T. X, First edition, 1998.");
        assert_eq!(rendered(&d, "c"), "A B. T. Third edition, 1999.");
    }

    #[test]
    fn a_phd_thesis_title_keeps_its_case_and_is_italic() {
        let bib = "@phdthesis{phd, title={Deep Thoughts}, author={G H}, school={S}, year={2010}}
@mastersthesis{ms, title={Shallow Thoughts}, author={H I}, school={S}, year={2011}}";
        let d = cite_from("plain", bib, "phd,ms").unwrap();
        assert_eq!(
            rendered(&d, "phd"),
            "G H. Deep Thoughts. PhD thesis, S, 2010."
        );
        assert_eq!(
            rendered(&d, "ms"),
            "H I. Shallow thoughts. Master\u{2019}s thesis, S, 2011."
        );
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        let italic: Vec<_> = items
            .iter()
            .flat_map(|i| &i.inlines)
            .filter_map(|i| match i {
                Inline::Text(t, s, _) if s.italic => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(italic, ["Deep", "Thoughts."]);
    }

    #[test]
    fn italic_marks_the_journal_and_the_book_title() {
        let d = resolved("plain", "\\cite{smith1981,durbin1998}");
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        let italic: Vec<_> = items
            .iter()
            .flat_map(|i| &i.inlines)
            .filter_map(|i| match i {
                Inline::Text(t, s, _) if s.italic => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            italic,
            [
                "Biological",
                "sequence",
                "analysis.",
                "Journal",
                "of",
                "molecular",
                "biology"
            ]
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
    fn a_printed_field_of_a_cited_entry_follows_the_text_rule() {
        let bib = "@article{a,\n  title = {Over \u{436}},\n  year = 2000}\n\
                   @misc{b, url = {http://x.org/\u{436}}}";
        assert_eq!(
            cite_from("plain", bib, "a").unwrap_err(),
            "4:1: refs.bib:2:17: falx does not accept a typed `\u{436}` in text"
        );
        // the natbib styles print the url of a misc entry
        assert_eq!(
            cite_from("plainnat", bib, "b").unwrap_err(),
            "4:1: refs.bib:4:30: falx does not accept a typed `\u{436}` in text"
        );
        assert!(cite_from("plain", bib, "b").is_ok());
        let macro_bib = "@string{s = {x \u{436}}}\n@book{a, title = {A } # s}";
        assert_eq!(
            cite_from("plain", macro_bib, "a").unwrap_err(),
            "4:1: refs.bib:1:16: falx does not accept a typed `\u{436}` in text"
        );
    }

    #[test]
    fn the_natbib_styles_check_isbn_issn_and_doi() {
        for (field, entry) in [("isbn", "book"), ("issn", "article"), ("doi", "article")] {
            let bib = format!("@{entry}{{a, title = {{T}}, {field} = {{\u{436}\u{3b3}}}}}");
            assert!(cite_from("plain", &bib, "a").is_ok(), "{field}");
            assert!(
                cite_from("plainnat", &bib, "a")
                    .unwrap_err()
                    .ends_with("falx does not accept a typed `\u{436}` in text"),
                "{field}"
            );
            let bib = format!("@{entry}{{a, title = {{T}}, {field} = {{\u{3b3}}}}}");
            let d = cite_from("plainnat", &bib, "a").unwrap();
            let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
                panic!()
            };
            assert_eq!(items[0].greek, ['\u{3b3}'], "{field}");
            let d = cite_from("plain", &bib, "a").unwrap();
            let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
                panic!()
            };
            assert!(items[0].greek.is_empty(), "{field}");
        }
    }

    #[test]
    fn uncited_entries_and_unprinted_fields_are_not_checked() {
        let bib = "@article{a, title = {A}, url = {http://x.org/\u{436}}, \
                   abstract = {\u{436}}, year = 2000}\n\
                   @article{b, title = {\u{436}}}";
        let d = cite_from("plain", bib, "a").unwrap();
        assert_eq!(rendered(&d, "a"), "A. 2000.");
    }

    #[test]
    fn a_greek_letter_in_a_cited_title_is_set_and_listed() {
        let bib = "@article{a, title = {On \u{3b1}-helices}, journal = {\u{3a9}}, \
                   url = {\u{3b2}}, year = 2000}";
        let d = cite_from("plain", bib, "a").unwrap();
        assert_eq!(rendered(&d, "a"), "On \u{3b1}-helices. \u{3a9}, 2000.");
        let Block::Bibliography { items, .. } = d.blocks.last().unwrap() else {
            panic!()
        };
        assert_eq!(items[0].greek, ['\u{3a9}', '\u{3b1}']);
    }

    #[test]
    fn each_type_follows_its_bst_function() {
        let bib = "\
@inbook{inb, author={A B}, title={Inbook Title}, publisher={P}, year={2004}, pages={5--9}}
@inbook{inb2, editor={C D and E F}, title={Edited}, chapter={3}, volume={2}, series={Notes},
  publisher={P}, edition={Second}, year={2015}}
@inbook{inb3, author={A B}, title={T}, chapter={7}, type={Part}, number={12}, series={S},
  publisher={P}, year={2015}}
@incollection{inc, author={A B}, title={Incollection Title}, booktitle={Big Book},
  publisher={P}, year={2005}}
@incollection{inc2, author={A B}, title={T}, booktitle={Big}, editor={G H}, number={4},
  series={S}, chapter={2}, pages={7--8}, publisher={P}, address={City}, edition={third},
  year={2016}}
@manual{man, author={A B}, title={Manual Title}, organization={Org}, year={2007}}
@manual{man2, title={Manual Title}, organization={The Org}, address={Place}, year={2017}}
@proceedings{pro, editor={K L}, title={Proceedings Title}, publisher={P}, year={2011}}
@proceedings{pro2, title={Org Proc}, organization={Soc}, publisher={P}, year={2018}}
@techreport{tec, author={A B}, title={T}, institution={I}, year={2012}}
@techreport{tec2, author={A B}, title={T}, type={Research Note}, number={RN-7},
  institution={I}, year={2019}}
@techreport{tec3, author={A B}, title={T}, type={white PAPER}, institution={I}, year={2019}}
@unpublished{unp, author={A B}, title={T}, note={Draft}, year={2013}}
@misc{mis, author={A B}, title={Misc title}, year={2014}}
@online{onl, author={A B}, title={Online title}, year={2014}}";
        let keys = "inb,inb2,inb3,inc,inc2,man,man2,pro,pro2,tec,tec2,tec3,unp,mis,onl";
        let both = [
            ("inb", "A B. Inbook Title, pages 5\u{2013}9. P, 2004."),
            (
                "inb2",
                "C D and E F, editors. Edited, volume 2 of Notes, chapter 3. P, second \
                 edition, 2015.",
            ),
            ("inb3", "A B. T, part 7. Number 12 in S. P, 2015."),
            ("inc", "A B. Incollection title. In Big Book. P, 2005."),
            (
                "inc2",
                "A B. T. In G H, editor, Big, number 4 in S, chapter 2, pages 7\u{2013}8. \
                 P, City, third edition, 2016.",
            ),
            ("man", "A B. Manual Title. Org, 2007."),
            ("tec", "A B. T. Technical report, I, 2012."),
            ("tec2", "A B. T. Research Note RN-7, I, 2019."),
            ("tec3", "A B. T. white paper, I, 2019."),
            ("unp", "A B. T. Draft, 2013."),
            ("mis", "A B. Misc title, 2014."),
            ("onl", "A B. Online title, 2014."),
        ];
        let plain = [
            ("man2", "The Org, Place. Manual Title, 2017."),
            ("pro", "K L, editor. Proceedings Title. P, 2011."),
            ("pro2", "Soc. Org Proc. P, 2018."),
        ];
        let natbib = [
            ("man2", "Manual Title. The Org, Place, 2017."),
            ("pro", "K L, editor. Proceedings Title, 2011. P."),
            ("pro2", "Org Proc, 2018. Soc, P."),
        ];
        for (style, own) in [
            ("plain", plain),
            ("unsrt", plain),
            ("plainnat", natbib),
            ("unsrtnat", natbib),
        ] {
            let d = cite_from(style, bib, keys).unwrap();
            for (key, text) in both.iter().chain(&own) {
                assert_eq!(rendered(&d, key), *text, "{style} {key}");
            }
        }
    }

    #[test]
    fn a_url_and_a_doi_keep_their_dashes_and_quotes() {
        let bib = "@article{a, title={It's ``T''}, journal={J--K}, doi={10.1/a--b'c},
  url={http://x.org/a--b'c}}";
        let d = cite_from("plainnat", bib, "a").unwrap();
        assert_eq!(
            rendered(&d, "a"),
            "It\u{2019}s \u{201c}t\u{201d}. J\u{2013}K. doi: 10.1/a--b'c. \
             URL http://x.org/a--b'c."
        );
    }

    #[test]
    fn a_misc_entry_prints_no_journal() {
        let bib = "@misc{a, title={T}, journal={J}, volume={1}, publisher={P}, year={2000}}";
        let d = cite_from("plain", bib, "a").unwrap();
        assert_eq!(rendered(&d, "a"), "T, 2000.");
    }

    #[test]
    fn the_fields_a_type_prints_are_checked() {
        let bad = "\u{436}";
        for (entry, field) in [
            ("inbook", "series"),
            ("incollection", "editor"),
            ("techreport", "type"),
            ("proceedings", "organization"),
        ] {
            let bib = format!("@{entry}{{a, title = {{T}}, {field} = {{{bad}}}}}");
            assert!(cite_from("plain", &bib, "a").is_err(), "{entry} {field}");
        }
        let bib = format!("@misc{{a, title = {{T}}, publisher = {{{bad}}}}}");
        assert!(cite_from("plain", &bib, "a").is_ok());
    }
}
