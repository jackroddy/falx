use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use falx::latex;

#[test]
fn the_latex_of_every_example_compiles_with_pdflatex() {
    if env::var_os("FALX_PDFLATEX").is_none_or(|v| v != "1") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pdflatex");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).expect("the output directory");
    let mut written = Vec::new();
    for entry in fs::read_dir(root.join("examples")).expect("the examples directory") {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().expect("a name");
        if path.extension().is_none_or(|e| e != "falx") {
            fs::copy(&path, out.join(name)).expect("a copy of an example's file");
            continue;
        }
        let source = fs::read_to_string(&path).expect("a readable example");
        let mut document = falx::doc::build(&source, "today")
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        let mut bibs = HashMap::new();
        for file in document.bibliographies() {
            let text = fs::read_to_string(root.join(format!("examples/{}.bib", file.name)))
                .expect("a readable .bib file");
            bibs.insert(file.name.clone(), text);
        }
        falx::cite::resolve(&mut document, &bibs)
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        let tex = out.join(name).with_extension("tex");
        fs::write(&tex, latex::write(&document)).expect("a written .tex");
        written.push(tex);
    }
    written.sort();
    assert!(!written.is_empty());
    let output = Command::new(root.join("scripts/pdflatex"))
        .args(&written)
        .output()
        .expect("scripts/pdflatex runs");
    let report = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{report}{errors}");
}
