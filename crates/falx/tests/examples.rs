use std::fs;
use std::path::Path;

#[test]
fn every_example_builds() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut count = 0;
    for entry in fs::read_dir(&dir).expect("the examples directory") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_some_and(|e| e == "falx") {
            let source = fs::read_to_string(&path).expect("a readable example");
            if let Err(e) = falx::doc::build(&source, "today") {
                panic!("{}: {}", path.display(), e.display(&source));
            }
            count += 1;
        }
    }
    assert!(count > 0);
}
