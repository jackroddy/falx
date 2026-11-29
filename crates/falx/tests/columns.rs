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

// in one column the text block is 345pt wide from x = 133.5, so after
// `\twocolumn` each column is 167.5pt and the right one starts at 311
const ONE_LEFT: f32 = 133.5;
const SPLIT_RIGHT: f32 = 311.0;

#[test]
fn twocolumn_starts_a_page_in_two_columns_with_the_preface_across() {
    let body = format!(
        "w-a\n\n\\twocolumn[\\noindent w-preface {}]\n\n{}",
        paragraphs(1),
        paragraphs(8).replace("w0 ", "w-first ")
    );
    let pages = typeset("", &body);
    assert_eq!(find(&pages, "w-a").0, 0);
    let (page, x, preface) = find(&pages, "w-preface");
    assert_eq!((page, x), (1, ONE_LEFT));
    // the preface runs across the whole 345pt text block
    let widest = pages[1]
        .marks
        .iter()
        .filter(|m| m.y < preface + 1.0)
        .map(|m| m.x)
        .fold(0.0, f32::max);
    assert!(widest > SPLIT_RIGHT, "{widest}");
    let (page, x, y) = find(&pages, "w-first");
    assert_eq!((page, x), (1, ONE_LEFT + 15.0));
    assert!(y > preface + 20.0);
    let right = pages[1]
        .marks
        .iter()
        .any(|m| m.x >= SPLIT_RIGHT && m.y < y + 12.0);
    assert!(right, "no text in the right column beside the first line");
}

#[test]
fn onecolumn_starts_a_page_in_one_column() {
    let body = format!("w-a\n\n\\onecolumn\n\n\\noindent w-b {}", paragraphs(1));
    let pages = typeset("twocolumn", &body);
    assert_eq!(find(&pages, "w-a").0, 0);
    let (page, x, y) = find(&pages, "w-b");
    assert_eq!((page, x), (1, 72.0));
    // the first line runs past the left column into the right one
    let end = pages[1]
        .marks
        .iter()
        .filter(|m| (m.y - y).abs() < 1e-3)
        .map(|m| m.x)
        .fold(0.0, f32::max);
    assert!(end > RIGHT, "{end}");
}

#[test]
fn floats_that_wait_go_out_before_the_column_count_changes() {
    let body = "w-a\n\n\\begin{figure}[t]\\includegraphics[width=\\linewidth]{a.png}\\end{figure}\n\n\
                \\onecolumn\n\nw-b";
    let pages = typeset("twocolumn", body);
    // the figure waits for the right column of the first page
    let found = images(&pages);
    assert_eq!((found[0].0, found[0].1), (0, RIGHT));
    assert_eq!(find(&pages, "w-b").0, 1);

    let mut body = String::from("w-a\n\n");
    for _ in 0..5 {
        body.push_str(
            "\\begin{figure}[t]\\includegraphics[width=\\linewidth]{a.png}\\end{figure}\n",
        );
    }
    body.push_str("\\onecolumn\n\nw-b");
    let pages = typeset("twocolumn", &body);
    // three fill the right column, and the rest get a page of their own
    let pages_of: Vec<usize> = images(&pages).iter().map(|f| f.0).collect();
    assert_eq!(pages_of, [0, 0, 0, 1, 1]);
    assert_eq!(find(&pages, "w-b").0, 2);
}

#[test]
fn a_switch_at_the_top_of_a_page_adds_no_page() {
    let pages = typeset("", "\\twocolumn\n\nw-a\n\n\\clearpage\n\\onecolumn\n\nw-b");
    assert_eq!(find(&pages, "w-a").0, 0);
    assert_eq!(find(&pages, "w-b").0, 1);
    assert_eq!(pages.len(), 2);
}

fn multicols(columns: u8, body: &str) -> Vec<Page> {
    let body = format!("\\begin{{multicols}}{{{columns}}}\n{body}\n\\end{{multicols}}\n\nw-after");
    typeset("", &body)
}

/// The bottom baseline of the text on `page` left of `x` and right of it.
fn bottoms(page: &Page, x: f32) -> (f32, f32) {
    let mut found = (0.0f32, 0.0f32);
    for mark in &page.marks {
        if matches!(&mark.kind, Kind::Glyphs { text, .. } if text.starts_with('w') && text != "w-after")
        {
            if mark.x < x {
                found.0 = found.0.max(mark.y);
            } else {
                found.1 = found.1.max(mark.y);
            }
        }
    }
    found
}

#[test]
fn multicols_balances_its_columns() {
    let pages = multicols(2, &paragraphs(2));
    assert_eq!(pages.len(), 1);
    let (left, right) = bottoms(&pages[0], SPLIT_RIGHT);
    assert!(right > 0.0, "no text in the right column");
    assert!((left - right).abs() <= 12.0, "{left} {right}");
    let (_, x, after) = find(&pages, "w-after");
    assert_eq!(x, ONE_LEFT + 15.0);
    assert!(after > left.max(right) + 12.0);
}

#[test]
fn multicols_fills_a_page_and_goes_on_to_the_next() {
    let pages = multicols(3, &paragraphs(14));
    assert_eq!(pages.len(), 2);
    // a column of three is (345 - 20) / 3 wide, 118.33pt from the next
    let second = ONE_LEFT + 118.33;
    let third = ONE_LEFT + 2.0 * 118.33;
    let in_column = |page: &Page, x: f32| {
        page.marks
            .iter()
            .any(|m| matches!(m.kind, Kind::Glyphs { .. }) && (m.x - x).abs() < 1.0)
    };
    for page in &pages {
        assert!(in_column(page, second) && in_column(page, third));
    }
    let (_, _, after) = find(&pages, "w-after");
    assert_eq!(find(&pages, "w-after").0, 1);
    let (left, _) = bottoms(&pages[1], second - 1.0);
    assert!(after > left);
}

#[test]
fn a_starred_figure_in_multicols_goes_after_the_columns_at_full_width() {
    let body = format!(
        "{}\n\n\\begin{{figure*}}[h]\\includegraphics[width=0.5\\textwidth]{{a.png}}\\end{{figure*}}",
        paragraphs(1)
    );
    let pages = multicols(2, &body);
    let found = images(&pages);
    assert_eq!(found.len(), 1);
    let (page, _, y, width) = found[0];
    assert_eq!(page, 0);
    assert!((width - 0.5 * 345.0).abs() < 1e-3, "{width}");
    let (left, right) = bottoms(&pages[0], SPLIT_RIGHT);
    assert!(y > left.max(right));
}
