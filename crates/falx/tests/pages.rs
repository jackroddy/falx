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
