use std::collections::HashMap;

use falx::doc;
use falx::fonts::Fonts;
use falx::image::Image;
use falx::layout::{self, Kind, Page};

// letter paper is 612pt wide. In two columns the text block is 468pt
// wide from x = 72, and each column 229pt, the right one from x = 311
const TEXT: f32 = 468.0;
const COLUMN: f32 = 229.0;
const RIGHT: f32 = 311.0;

fn typeset(options: &str, body: &str) -> Vec<Page> {
    let source = format!(
        "\\documentclass[{options}]{{article}}\n\\usepackage{{graphicx}}\n\\title{{Title}}\n\
         \\begin{{document}}\n{body}\n\\end{{document}}\n"
    );
    let document =
        doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
    let png = include_bytes!("../../../examples/panel-a.png").to_vec();
    let images = HashMap::from([("a.png".to_string(), Image::new(png).unwrap())]);
    layout::layout(&document, &Fonts::embedded(), &images)
        .unwrap_or_else(|e| panic!("{}", e.display(&source)))
}

/// The page, x and y of the first mark that sets exactly `text`.
fn find(pages: &[Page], text: &str) -> (usize, f32, f32) {
    for (i, page) in pages.iter().enumerate() {
        for mark in &page.marks {
            if matches!(&mark.kind, Kind::Glyphs { text: t, .. } if t == text) {
                return (i, mark.x, mark.y);
            }
        }
    }
    panic!("no mark sets {text}");
}

/// The page, x, y and width of each image.
fn images(pages: &[Page]) -> Vec<(usize, f32, f32, f32)> {
    let mut found = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        for mark in &page.marks {
            if let Kind::Image { width, .. } = mark.kind {
                found.push((i, mark.x, mark.y, width));
            }
        }
    }
    found
}

fn paragraphs(n: usize) -> String {
    let word = |i: usize| format!("w{i}");
    let text: Vec<String> = (0..n * 60).map(word).collect();
    text.chunks(60)
        .map(|c| c.join(" "))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[test]
fn text_fills_the_left_column_then_the_right() {
    let pages = typeset("twocolumn", &paragraphs(30));
    let (page, x, _) = find(&pages, "w0");
    // the first line has its 15pt paragraph indent
    assert_eq!((page, x), (0, 87.0));
    let mut right = None;
    for i in 0..1800 {
        let (page, x, y) = find(&pages, &format!("w{i}"));
        if page == 0 && x >= RIGHT {
            right = Some((i, y));
            break;
        }
        assert!(x + 1.0 < 72.0 + COLUMN, "w{i} at {x} runs into the gap");
    }
    let (first, y) = right.expect("text in the right column");
    // the right column starts at the top once the left one is full
    let (_, _, top) = find(&pages, "w0");
    assert!((y - top).abs() < 1e-3, "{y} {top}");
    let (_, _, before) = find(&pages, &format!("w{}", first - 1));
    assert!(before > 500.0);
}

#[test]
fn the_title_spans_both_columns() {
    let pages = typeset("twocolumn", &format!("\\maketitle\n{}", paragraphs(1)));
    let (page, x, y) = find(&pages, "Title");
    assert_eq!(page, 0);
    // centred on the page, not in the left column
    assert!(x > 250.0, "{x}");
    let (_, _, first) = find(&pages, "w0");
    assert!(first > y);
}

#[test]
fn a_spanning_figure_goes_across_the_top_of_the_next_page() {
    let body = format!(
        "w-before\n\n\\begin{{figure*}}\\includegraphics[width=\\textwidth]{{a.png}}\\end{{figure*}}\n\n{}",
        paragraphs(20)
    );
    let pages = typeset("twocolumn", &body);
    let found = images(&pages);
    assert_eq!(found.len(), 1);
    let (page, x, y, width) = found[0];
    assert_eq!(page, 1);
    assert_eq!(x, 72.0);
    assert!((width - TEXT).abs() < 1e-3, "{width}");
    // the columns on page 2 start below the figure
    let text_top = pages[1]
        .marks
        .iter()
        .filter(|m| matches!(m.kind, Kind::Glyphs { .. }))
        .map(|m| m.y)
        .fold(f32::INFINITY, f32::min);
    assert!(text_top > y);
}

#[test]
fn a_spanning_figure_in_one_column_is_a_plain_float() {
    let body = "Before.\n\n\\begin{figure*}[h]\\includegraphics[width=0.5\\textwidth]{a.png}\\end{figure*}\n\nAfter.";
    let pages = typeset("", body);
    let found = images(&pages);
    assert_eq!(found[0].0, 0);
    assert!((found[0].3 - 0.5 * 345.0).abs() < 1e-3);
}

#[test]
fn the_three_width_names_differ_in_two_columns() {
    let figure = |name: &str| {
        format!(
            "\\begin{{figure}}[h]\\includegraphics[width=0.5\\{name}]{{a.png}}\\end{{figure}}\n\n"
        )
    };
    let body = ["linewidth", "columnwidth", "textwidth"]
        .map(figure)
        .concat();
    let found = images(&typeset("twocolumn", &body));
    let widths: Vec<f32> = found.iter().map(|f| f.3).collect();
    assert_eq!(widths, [0.5 * COLUMN, 0.5 * COLUMN, 0.5 * TEXT]);
}

#[test]
fn newpage_ends_the_column_and_clearpage_ends_the_page() {
    let body = |command: &str| format!("w-a\n\n{command}\n\nw-b\n\n{command}\n\nw-c");
    let new = typeset("twocolumn", &body("\\newpage"));
    assert_eq!(find(&new, "w-a").0, 0);
    // the paragraph indent is 15pt
    let (page, x, _) = find(&new, "w-b");
    assert_eq!((page, x), (0, RIGHT + 15.0));
    assert_eq!(find(&new, "w-c").0, 1);

    let clear = typeset("twocolumn", &body("\\clearpage"));
    assert_eq!(find(&clear, "w-b").0, 1);
    assert_eq!(find(&clear, "w-c").0, 2);
}

#[test]
fn both_page_breaks_end_the_page_in_one_column() {
    for command in ["\\newpage", "\\clearpage"] {
        let pages = typeset("", &format!("w-a\n\n{command}\n\nw-b"));
        assert_eq!(find(&pages, "w-a").0, 0);
        assert_eq!(find(&pages, "w-b").0, 1);
    }
}
