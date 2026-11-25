//! Tests that drive the loader and the raster threads as the window does.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::page_unchanged;
use crate::load::{ImageCache, Loaded, load, read};
use crate::loader::{Job, Loader};
use crate::rasters::{Rasters, Slot};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

#[test]
fn an_edit_that_only_shifts_spans_leaves_every_page_unchanged() {
    let dir = examples();
    let source = read(&dir.join("paper.falx")).ok().unwrap();
    let mut cache = ImageCache::default();
    let old = load(&source, &dir, &mut cache).ok().unwrap();
    // a comment above the text moves every span and draws nothing
    let shifted = source.replacen("\\begin{document}", "% note\n\\begin{document}", 1);
    let new = load(&shifted, &dir, &mut cache).ok().unwrap();
    assert!(!old.pages.is_empty());
    for k in 0..old.pages.len() {
        assert!(page_unchanged(&old, &new, k), "page {k}");
    }
    assert!(!page_unchanged(&old, &new, old.pages.len()));
}

#[test]
fn a_page_whose_text_changed_is_not_unchanged() {
    let dir = examples();
    let source = read(&dir.join("paper.falx")).ok().unwrap();
    let mut cache = ImageCache::default();
    let old = load(&source, &dir, &mut cache).ok().unwrap();
    let edited = source.replacen("\\begin{document}\n", "\\begin{document}\nzzz ", 1);
    let new = load(&edited, &dir, &mut cache).ok().unwrap();
    assert!(!page_unchanged(&old, &new, 0));
}

#[test]
fn a_page_with_a_replaced_image_file_is_not_unchanged() {
    let dir = examples();
    let source = read(&dir.join("figures.falx")).ok().unwrap();
    let old = load(&source, &dir, &mut ImageCache::default())
        .ok()
        .unwrap();
    // a new cache reads every file again, as a changed file would be
    let new = load(&source, &dir, &mut ImageCache::default())
        .ok()
        .unwrap();
    let with_image = (0..old.pages.len())
        .find(|&k| {
            old.pages[k]
                .marks
                .iter()
                .any(|m| matches!(m.kind, falx::layout::Kind::Image { .. }))
        })
        .unwrap();
    assert!(!page_unchanged(&old, &new, with_image));
}

/// Edits a long paper as an editor would and prints what each edit costs.
/// Run with `cargo test --release -p falx-gui simulate_edits -- --ignored
/// --nocapture`, giving the paper in `FALX_GUI_SIMULATE`.
#[test]
#[ignore]
fn simulate_edits() {
    let path = PathBuf::from(std::env::var("FALX_GUI_SIMULATE").expect("a paper to edit"));
    let dir = path.parent().unwrap().to_path_buf();
    let text = read(&path).ok().unwrap();
    let body = text.find("\\begin{document}").unwrap();
    let breaks: Vec<usize> = text
        .match_indices("\n\n")
        .map(|(i, _)| i + 2)
        .filter(|&i| i > body + 200 && text[i..].starts_with(|c: char| c.is_ascii_uppercase()))
        .collect();

    let ctx = egui::Context::default();
    let loader = Loader::start(ctx.clone());
    let mut rasters = Rasters::start(ctx, 3);
    let mut shown: Option<Arc<Loaded>> = None;
    let mut drawn: HashSet<usize> = HashSet::new();
    let (mut loads, mut drawings, mut rastered) = (Vec::new(), Vec::new(), Vec::new());
    let places = 10;
    let typed = 4;
    let mut id = 0;
    for place in 0..places {
        let at = breaks[(place + 1) * breaks.len() / (places + 2)];
        for j in 0..typed {
            let mut source = text.clone();
            source.insert_str(at, &"x".repeat(j + 1));
            id += 1;
            let start = Instant::now();
            loader.submit(Job {
                id,
                source,
                dir: dir.clone(),
            });
            let done = loop {
                if let Some(done) = loader.finished().pop() {
                    break done;
                }
                thread::sleep(Duration::from_micros(200));
            };
            let load_time = start.elapsed();
            let Ok(loaded) = done.outcome else {
                panic!("{}", done.source)
            };
            let new = Arc::new(loaded);
            if let Some(old) = &shown {
                drawn.retain(|&k| page_unchanged(old, &new, k));
            }
            rasters.begin();
            shown = Some(new.clone());
            let page = new
                .pages
                .iter()
                .position(|p| p.marks.iter().any(|m| m.source.start >= at))
                .unwrap_or(0);
            let near = page.saturating_sub(1)..(page + 2).min(new.pages.len());
            let start = Instant::now();
            let mut asked = 0;
            for k in near {
                if !drawn.contains(&k) {
                    rasters.ask(&new, Slot::Page(k), 2.0);
                    asked += 1;
                }
            }
            let mut got = 0;
            while got < asked {
                for d in rasters.finished() {
                    let (Slot::Page(k) | Slot::Thumb(k)) = d.slot;
                    drawn.insert(k);
                    got += 1;
                }
                thread::sleep(Duration::from_micros(200));
            }
            let raster_time = start.elapsed();
            println!(
                "place {place} edit {j} page {page}: load {:.0} ms, {asked} pages drawn in {:.0} ms",
                load_time.as_secs_f64() * 1e3,
                raster_time.as_secs_f64() * 1e3
            );
            loads.push(load_time.as_secs_f64() * 1e3);
            drawings.push(raster_time.as_secs_f64() * 1e3);
            rastered.push(asked as f64);
        }
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    println!(
        "mean load {:.0} ms, mean pages drawn {:.2}, mean raster {:.0} ms",
        mean(&loads),
        mean(&rastered),
        mean(&drawings)
    );
}
