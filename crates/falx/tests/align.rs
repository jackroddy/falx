use std::collections::HashMap;

use falx::doc;
use falx::fonts::Fonts;
use falx::layout::{self, Kind, Page};

fn typeset(body: &str) -> Vec<Page> {
    let source = format!(
        "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
    );
    let document =
        doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
    layout::layout(&document, &Fonts::embedded(), &HashMap::new())
        .unwrap_or_else(|e| panic!("{}", e.display(&source)))
}

/// The marks that set exactly `text`, from the top of the page down.
fn at(pages: &[Page], text: &str) -> Vec<(f32, f32)> {
    let mut found: Vec<(f32, f32)> = pages
        .iter()
        .flat_map(|p| &p.marks)
        .filter(|m| matches!(&m.kind, Kind::Glyphs { text: t, .. } if t == text))
        .map(|m| (m.x, m.y))
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
}

#[test]
fn row_numbers_sit_on_the_baselines_of_their_rows() {
    let pages = typeset("\\begin{align}a &= b \\\\ c &= d \\nonumber \\\\ e &= f\\end{align}");
    let one = at(&pages, "(1)");
    let two = at(&pages, "(2)");
    assert_eq!((one.len(), two.len()), (1, 1));
    assert!(at(&pages, "(3)").is_empty());
    // the third row is two rows of 12pt and a 3pt jot below the first
    assert!((two[0].1 - one[0].1 - 2.0 * 15.0).abs() < 1e-3);
    // flush right: both numbers end at the right margin
    assert!((one[0].0 - two[0].0).abs() < 1e-3);
    assert!(two[0].0 > 300.0);
}

#[test]
fn an_align_does_not_break_across_pages() {
    let rows = vec!["a &= b"; 60].join(" \\\\ ");
    let pages = typeset(&format!("Text.\n\\begin{{align*}}{rows}\\end{{align*}}"));
    let glyphs = |p: &Page| -> usize {
        p.marks
            .iter()
            .map(|m| match &m.kind {
                Kind::Glyphs { glyphs, .. } => glyphs.len(),
                _ => 0,
            })
            .sum()
    };
    // the 60 rows are one line that does not break, so all 180 glyphs of
    // the rows sit on one page
    let heavy = pages.iter().filter(|p| glyphs(p) >= 180).count();
    assert_eq!(heavy, 1);
}
