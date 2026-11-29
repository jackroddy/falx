use std::collections::HashMap;

use falx::fonts::Fonts;
use falx::layout::{self, Kind, Page};
use falx::{cite, doc};

const BIB: &str = "@article{a, title={A title}, author={Smith, Ann}, journal={Nature}, \
                   volume={3}, pages={1--2}, year={1999}}\n\
                   @book{b, title={A book}, author={Jones, Bo}, publisher={Press}, year={2001}}\n\
                   @misc{c, title={On \u{3b1}-helices}, year={2002}}";

fn typeset(body: &str) -> Vec<Page> {
    let source = format!(
        "\\documentclass{{article}}\n\\usepackage{{natbib}}\n\\begin{{document}}\n{body}\n\
         \\bibliographystyle{{plainnat}}\n\\bibliography{{refs}}\n\\end{{document}}\n"
    );
    let mut document =
        doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
    let bibs = HashMap::from([("refs".to_string(), BIB.to_string())]);
    cite::resolve(&mut document, &bibs).unwrap_or_else(|e| panic!("{}", e.display(&source)));
    layout::layout(&document, &Fonts::embedded(), &HashMap::new())
        .unwrap_or_else(|e| panic!("{}", e.display(&source)))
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
fn citations_and_the_reference_list_are_set() {
    let pages = typeset("See \\citep{b} and \\citet{a}.");
    let words = words(&pages);
    assert!(words.contains(&"[2]".to_string()), "{words:?}");
    assert!(words.contains(&"Smith".to_string()), "{words:?}");
    assert!(words.contains(&"References".to_string()));
    assert!(words.contains(&"[1]".to_string()));
    assert!(words.contains(&"Nature".to_string()));
}

#[test]
fn a_citation_in_a_table_cell_is_set() {
    let pages = typeset("\\begin{tabular}{l}\\cite{a}\\end{tabular}");
    // once in the cell and once as the entry's label
    assert_eq!(words(&pages).iter().filter(|w| *w == "[1]").count(), 2);
}

#[test]
fn a_greek_letter_in_a_cited_title_is_set() {
    let pages = typeset("See \\cite{c}.");
    let words = words(&pages);
    assert!(words.contains(&"\u{3b1}-helices.".to_string()), "{words:?}");
}
