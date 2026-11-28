use std::fs;
use std::path::Path;

use falx::latex::{self, Profile};

#[test]
fn a_second_trip_through_the_writer_gives_the_same_latex() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut examples: Vec<_> = fs::read_dir(&dir)
        .expect("the examples directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "falx"))
        .collect();
    examples.sort();
    assert!(!examples.is_empty());
    for path in examples {
        let source = fs::read_to_string(&path).expect("a readable example");
        let document = falx::doc::build(&source, "today")
            .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.display(&source)));
        let once = latex::write(&document, Profile::packages());
        let again = falx::doc::build(&once, "today")
            .unwrap_or_else(|e| panic!("{}: {}\n{once}", path.display(), e.display(&once)));
        let twice = latex::write(&again, Profile::packages());
        assert_eq!(once, twice, "{}", path.display());
    }
}
