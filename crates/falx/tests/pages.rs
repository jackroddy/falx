use std::collections::HashMap;

use falx::doc;
use falx::fonts::Fonts;
use falx::layout::{self, Kind, Page};

fn typeset(body: &str) -> Vec<Page> {
    let source =
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n");
    let document =
        doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
    layout::layout(&document, &Fonts::embedded(), &HashMap::new())
        .unwrap_or_else(|e| panic!("{}", e.display(&source)))
}

/// For each page, the baselines of the marks that set one of `words`.
fn baselines(pages: &[Page], words: &[&str]) -> Vec<Vec<f32>> {
    pages
        .iter()
        .map(|page| {
            let mut ys: Vec<f32> = page
                .marks
                .iter()
                .filter(|m| matches!(&m.kind, Kind::Glyphs { text, .. } if words.contains(&text.as_str())))
                .map(|m| m.y)
                .collect();
            ys.sort_by(f32::total_cmp);
            ys.dedup();
            ys
        })
        .collect()
}

#[test]
fn no_page_holds_one_line_of_a_paragraph() {
    let paragraph = format!("First {}Last.", "word ".repeat(80));
    for fillers in 30..60 {
        let body = format!("{}\n\n{paragraph}", vec!["Filler."; fillers].join("\n\n"));
        let pages = typeset(&body);
        let lines = baselines(&pages, &["First", "word", "Last."]);
        assert!(lines.iter().filter(|ys| !ys.is_empty()).count() >= 1);
        for ys in &lines {
            assert_ne!(ys.len(), 1, "{fillers} fillers leave one line on a page");
        }
    }
}

#[test]
fn a_page_of_one_paragraph_still_breaks() {
    let pages = typeset(&"word ".repeat(2000));
    assert!(pages.len() >= 2);
    for ys in baselines(&pages, &["word"]) {
        assert!(ys.len() >= 2);
    }
}

/// The page and the baseline of the mark that sets exactly `text`.
fn find(pages: &[Page], text: &str) -> (usize, f32) {
    for (i, page) in pages.iter().enumerate() {
        for mark in &page.marks {
            if matches!(&mark.kind, Kind::Glyphs { text: t, .. } if t == text) {
                return (i, mark.y);
            }
        }
    }
    panic!("no mark sets {text}");
}

fn figure(placement: &str, caption: &str) -> String {
    format!("\\begin{{figure}}{placement}\\caption{{{caption}}}\\end{{figure}}")
}

#[test]
fn a_float_goes_where_its_placement_says() {
    for (placement, page) in [
        ("", 0),
        ("[h]", 0),
        ("[b]", 0),
        ("[!b]", 0),
        ("[t]", 1),
        ("[p]", 1),
        ("[tb]", 0),
    ] {
        let body = format!("Before.\n\n{}\n\nAfter.", figure(placement, "Here."));
        let pages = typeset(&body);
        let (at, y) = find(&pages, "Here.");
        assert_eq!(at, page, "{placement}");
        if at == 0 {
            // `h` sets the float between the paragraphs, and `b` below both
            let (_, after) = find(&pages, "After.");
            assert_eq!(y > after, placement.contains('b'), "{placement}");
        }
    }
}

#[test]
fn a_bottom_float_sits_at_the_foot_of_the_page() {
    let pages = typeset(&format!("Before.\n\n{}\n\nAfter.", figure("[b]", "Foot.")));
    let (_, y) = find(&pages, "Foot.");
    let (_, after) = find(&pages, "After.");
    assert!(y > after + 400.0, "{y} {after}");
}

#[test]
fn a_float_that_fits_does_not_pass_one_that_waits() {
    let body = format!(
        "Before.\n\n{}\n\n{}\n\nAfter.",
        figure("[t]", "Waits."),
        figure("[h]", "Fits.")
    );
    let pages = typeset(&body);
    let (waits, y_waits) = find(&pages, "Waits.");
    let (fits, y_fits) = find(&pages, "Fits.");
    assert_eq!((waits, fits), (1, 1));
    assert!(y_waits < y_fits);
}
