use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn every_example_compiles_with_pdflatex() {
    if env::var_os("FALX_PDFLATEX").is_none_or(|v| v != "1") {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root");
    let mut examples: Vec<_> = fs::read_dir(root.join("examples"))
        .expect("the examples directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "falx"))
        .collect();
    examples.sort();
    assert!(!examples.is_empty());
    let output = Command::new(root.join("scripts/pdflatex"))
        .args(&examples)
        .output()
        .expect("scripts/pdflatex runs");
    let report = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{report}{errors}");
}
