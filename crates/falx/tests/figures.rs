use std::collections::HashMap;

use falx::doc;
use falx::fonts::Fonts;
use falx::image::Image;
use falx::layout::{self, Kind, Mark, Page, Warning};

/// Letter paper at 10pt: the text block is 345pt wide.
const TEXT: f32 = 345.0;

fn typeset(body: &str) -> (Vec<Page>, Vec<Warning>) {
    let source = format!(
        "\\documentclass{{article}}\n\\usepackage{{graphicx,subcaption}}\n\
         \\begin{{document}}\n{body}\n\\end{{document}}\n"
    );
    let document =
        doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
    // panel-a.png is 240 by 160
    let png = include_bytes!("../../../examples/panel-a.png").to_vec();
    let images = HashMap::from([("a.png".to_string(), Image::new(png).unwrap())]);
    layout::layout_with_warnings(&document, &Fonts::embedded(), &images)
        .unwrap_or_else(|e| panic!("{}", e.display(&source)))
}

fn images(pages: &[Page]) -> Vec<(&Mark, f32, f32)> {
    pages
        .iter()
        .flat_map(|p| &p.marks)
        .filter_map(|m| match m.kind {
            Kind::Image { width, height, .. } => Some((m, width, height)),
            _ => None,
        })
        .collect()
}

fn words(pages: &[Page]) -> Vec<String> {
    pages
        .iter()
        .flat_map(|p| &p.marks)
        .filter_map(|m| match &m.kind {
            Kind::Glyphs { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_image_wider_than_the_line_overflows_and_warns() {
    let (pages, warnings) =
        typeset("\\begin{figure}\\includegraphics[width=400pt]{a.png}\\end{figure}");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.contains("runs past"), "{warnings:?}");
    let found = images(&pages);
    let (mark, width, _) = found[0];
    // it starts at the left margin and runs out to the right
    assert!(mark.x + width > (612.0 + TEXT) / 2.0);
    assert!((mark.x - (612.0 - TEXT) / 2.0).abs() < 0.01);
}

#[test]
fn an_image_that_fits_does_not_warn() {
    let (_, warnings) =
        typeset("\\begin{figure}\\includegraphics[width=\\linewidth]{a.png}\\end{figure}");
    assert!(warnings.is_empty());
}

#[test]
fn subfigures_stand_side_by_side_on_their_bottoms() {
    let (pages, warnings) = typeset(
        "\\begin{figure}\\centering\n\
         \\begin{subfigure}[b]{0.45\\linewidth}\\includegraphics[width=\\linewidth]{a.png}\\caption{One.}\\end{subfigure}\n\
         \\hfill\n\
         \\begin{subfigure}[b]{0.45\\linewidth}\\includegraphics[width=0.5\\linewidth]{a.png}\\caption{Two.}\\end{subfigure}\n\
         \\caption{Both.}\\end{figure}",
    );
    assert!(warnings.is_empty());
    let found = images(&pages);
    let [(first, w1, h1), (second, w2, h2)] = found[..] else {
        panic!()
    };
    // `\linewidth` in a panel is the panel's width
    assert!((w1 - 0.45 * TEXT).abs() < 0.01);
    assert!((w2 - 0.225 * TEXT).abs() < 0.01);
    let left = (612.0 - TEXT) / 2.0;
    assert!((first.x - left).abs() < 0.01);
    // the \hfill puts the second panel against the right edge
    assert!((second.x - (left + 0.55 * TEXT)).abs() < 0.01);
    // the panels end level, so the shorter image sits lower
    assert!((first.y + h1 - (second.y + h2)).abs() < 0.01);
    assert!(second.y > first.y);
    let words = words(&pages);
    for label in ["(a)", "(b)", "Figure 1:"] {
        assert!(words.contains(&label.to_string()), "{words:?}");
    }
}

#[test]
fn a_blank_line_starts_a_new_row_and_a_wide_row_wraps() {
    let (pages, _) = typeset(
        "\\begin{figure}\\includegraphics[width=0.4\\linewidth]{a.png}\n\n\
         \\includegraphics[width=0.4\\linewidth]{a.png}\\end{figure}",
    );
    let found = images(&pages);
    assert!(found[1].0.y > found[0].0.y);
    let (pages, _) = typeset(
        "\\begin{figure}\\includegraphics[width=0.6\\linewidth]{a.png}\n\
         \\includegraphics[width=0.6\\linewidth]{a.png}\\end{figure}",
    );
    let found = images(&pages);
    assert!(found[1].0.y > found[0].0.y);
}

#[test]
fn a_minipage_holds_a_table_beside_an_image() {
    let (pages, _) = typeset(
        "\\begin{figure}\\centering\\begin{minipage}[t]{0.4\\linewidth}\
         \\begin{tabular}{l}cell\\end{tabular}\\end{minipage}\\quad\
         \\begin{minipage}[t]{0.4\\linewidth}\\includegraphics[width=\\linewidth]{a.png}\\end{minipage}\
         \\end{figure}",
    );
    let found = images(&pages);
    let cell = pages[0]
        .marks
        .iter()
        .find(|m| matches!(&m.kind, Kind::Glyphs { text, .. } if text == "cell"))
        .expect("the table cell");
    // the table is on the left, level with the top of the image
    assert!(cell.x < found[0].0.x);
    assert!(cell.y - found[0].0.y < 12.0);
}

#[test]
fn hspace_in_text_moves_the_next_word() {
    let (plain, _) = typeset("a b");
    let (spaced, _) = typeset("a\\hspace{10mm}b");
    let x_of_b = |pages: &[Page]| {
        pages[0]
            .marks
            .iter()
            .find(|m| matches!(&m.kind, Kind::Glyphs { text, .. } if text == "b"))
            .map(|m| m.x)
            .expect("the word b")
    };
    assert!(x_of_b(&spaced) - x_of_b(&plain) > 20.0);
}
