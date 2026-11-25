use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use falx::fonts::Fonts;
use falx::image::Image;

fn examples() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut paths: Vec<_> = fs::read_dir(&dir)
        .expect("the examples directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "falx"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    paths
}

#[test]
fn every_example_lays_out() {
    let fonts = Fonts::embedded();
    for path in examples() {
        let source = fs::read_to_string(&path).expect("a readable example");
        let mut document = falx::doc::build(&source, "today")
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        let dir = path.parent().expect("a directory");
        let mut bibs = HashMap::new();
        for file in document.bibliographies() {
            let text = fs::read_to_string(dir.join(format!("{}.bib", file.name)))
                .expect("a readable .bib file");
            bibs.insert(file.name.clone(), text);
        }
        falx::cite::resolve(&mut document, &bibs)
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        let mut images = HashMap::new();
        for entry in fs::read_dir(dir).expect("the examples directory") {
            let file = entry.expect("a directory entry").path();
            if let Ok(image) = Image::new(fs::read(&file).expect("a readable file")) {
                let name = file
                    .file_name()
                    .expect("a name")
                    .to_string_lossy()
                    .into_owned();
                images.insert(name, image);
            }
        }
        let pages = falx::layout::layout(&document, &fonts, &images)
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        assert!(!pages.is_empty());
        assert!(pages.iter().all(|p| !p.marks.is_empty()));
    }
}
