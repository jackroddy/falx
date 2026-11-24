use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn falx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_falx"))
}

fn paper() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/paper.falx")
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_BIN_EXE_falx"))
        .parent()
        .unwrap()
        .join("falx-cli-tests");
    fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn render_writes_a_pdf() {
    let out = scratch("paper.pdf");
    let _ = fs::remove_file(&out);
    let status = falx()
        .arg("render")
        .arg(paper())
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(fs::read(&out).unwrap().starts_with(b"%PDF-"));
}

#[test]
fn render_writes_a_png_for_each_page() {
    let out = scratch("paper.png");
    let first = scratch("paper-1.png");
    let _ = fs::remove_file(&first);
    let status = falx()
        .arg("render")
        .arg(paper())
        .arg("--out")
        .arg(&out)
        .args(["--scale", "1"])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(fs::read(&first).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn check_is_silent_on_a_good_file() {
    let output = falx().arg("check").arg(paper()).output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
fn a_bad_file_exits_1_with_a_line_and_column() {
    let file = scratch("bad.falx");
    fs::write(
        &file,
        "\\documentclass{article}\n\\begin{document}\n\\bogus\n\\end{document}\n",
    )
    .unwrap();
    let output = falx().arg("check").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with(&format!("{}:3:1: ", file.display())),
        "{stderr}"
    );
}

#[test]
fn a_missing_image_is_an_error_at_its_span() {
    let file = scratch("noimage.falx");
    fs::write(
        &file,
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\\begin{figure}\n\\includegraphics{nope.png}\n\\end{figure}\n\\end{document}\n",
    )
    .unwrap();
    let output = falx().arg("check").arg(&file).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(":5:1: nope.png"), "{stderr}");
}
