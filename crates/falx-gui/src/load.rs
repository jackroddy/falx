//! Laying out a document's source, and reading a file's text.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use falx::fonts::Fonts;
use falx::image::Image;
use falx::lang::Error;
use falx::layout::Page;
use falx::{cite, doc, layout};

/// A document laid out, with the images it embeds.
pub struct Loaded {
    pub pages: Vec<Page>,
    pub fonts: Fonts,
    pub images: HashMap<String, Image>,
}

/// The images read by earlier loads, so an image file that has not
/// changed keeps its `Image` and the pixels that `Image` has decoded.
#[derive(Default)]
pub struct ImageCache {
    files: HashMap<PathBuf, Cached>,
}

struct Cached {
    modified: SystemTime,
    len: u64,
    image: Image,
}

impl ImageCache {
    /// The image in `path`, read again only if its modification time or
    /// size differ from the cached one.
    fn read(&mut self, path: PathBuf) -> Result<Image, String> {
        let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
        let (modified, len) = (meta.modified().map_err(|e| e.to_string())?, meta.len());
        if let Some(cached) = self.files.get(&path)
            && cached.modified == modified
            && cached.len == len
        {
            return Ok(cached.image.clone());
        }
        let image = fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(Image::new)?;
        let cached = Cached {
            modified,
            len,
            image: image.clone(),
        };
        self.files.insert(path, cached);
        Ok(image)
    }
}

/// Why a document did not load.
pub struct Failure {
    /// The message ready to show, `line:column: message` when it belongs
    /// to a place in the source.
    pub shown: String,
    pub message: String,
    /// The byte offset of the problem in the source.
    pub offset: usize,
}

impl Failure {
    fn at(error: Error, source: &str) -> Failure {
        Failure {
            shown: error.display(source),
            offset: error.span.start,
            message: error.message,
        }
    }
}

/// Read the file's text.
pub fn read(file: &Path) -> Result<String, Failure> {
    fs::read_to_string(file).map_err(|e| {
        let message = format!("reading {}: {e}", file.display());
        Failure {
            shown: message.clone(),
            message,
            offset: 0,
        }
    })
}

/// Build and lay out `source`, reading the images and `.bib` files it names from `dir`.
/// An image file that `cache` holds unchanged is not read again.
pub fn load(source: &str, dir: &Path, cache: &mut ImageCache) -> Result<Loaded, Failure> {
    let at = |e: Error| Failure::at(e, source);
    let mut document = doc::build(source, &today()).map_err(at)?;
    let mut images = HashMap::new();
    for image in document.images() {
        if images.contains_key(&image.path) {
            continue;
        }
        match cache.read(dir.join(&image.path)) {
            Ok(loaded) => images.insert(image.path.clone(), loaded),
            Err(message) => {
                let error = Error::new(format!("{}: {message}", image.path), image.span.clone());
                return Err(at(error));
            }
        };
    }
    let mut bibs = HashMap::new();
    for file in document.bibliographies() {
        let path = dir.join(format!("{}.bib", file.name));
        match fs::read_to_string(&path) {
            Ok(text) => bibs.insert(file.name.clone(), text),
            Err(e) => {
                let error = Error::new(format!("{}.bib: {e}", file.name), file.span.clone());
                return Err(at(error));
            }
        };
    }
    // a file the document no longer names leaves the cache
    cache
        .files
        .retain(|path, _| images.keys().any(|name| dir.join(name) == *path));
    cite::resolve(&mut document, &bibs).map_err(at)?;
    let fonts = Fonts::embedded();
    let pages = layout::layout(&document, &fonts, &images).map_err(at)?;
    Ok(Loaded {
        pages,
        fonts,
        images,
    })
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Today in UTC as LaTeX's `\today` prints it in the US form, such as
/// `November 24, 2026`.
fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (year, month, day) = civil_from_days((seconds / 86400) as i64);
    format!("{} {day}, {year}", MONTHS[month as usize - 1])
}

// the proleptic Gregorian date of a day count from 1970-01-01, by the
// era arithmetic of Howard Hinnant's `civil_from_days`
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day_of_era = z.rem_euclid(146097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn dates_from_day_counts() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11016), (2000, 2, 29));
        assert_eq!(civil_from_days(20781), (2026, 11, 24));
    }

    #[test]
    fn a_missing_file_is_an_error_message() {
        let error = read(Path::new("no/such/file.falx")).err().unwrap();
        assert!(error.shown.starts_with("reading no/such/file.falx"));
    }

    #[test]
    fn an_error_names_its_offset_and_place() {
        let source = "\\documentclass{article}\n\\begin{document}\n\\nope\n\\end{document}\n";
        let error = load(source, Path::new(""), &mut ImageCache::default())
            .err()
            .unwrap();
        assert_eq!(error.offset, source.find("\\nope").unwrap());
        assert!(error.shown.starts_with("3:1: "));
        assert!(!error.message.starts_with("3:1"));
    }

    #[test]
    fn an_unchanged_image_file_keeps_its_image() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let source = read(&examples.join("figures.falx")).ok().unwrap();
        let mut cache = ImageCache::default();
        let first = load(&source, &examples, &mut cache).ok().unwrap();
        let second = load(&source, &examples, &mut cache).ok().unwrap();
        assert!(!first.images.is_empty());
        for (name, image) in &first.images {
            assert!(Arc::ptr_eq(&image.data, &second.images[name].data));
        }
    }

    #[test]
    fn a_changed_image_file_is_read_again() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut cache = ImageCache::default();
        let path = examples.join("panel-a.png");
        let first = cache.read(path.clone()).unwrap();
        cache.files.get_mut(&path).unwrap().len += 1;
        let second = cache.read(path).unwrap();
        assert!(!Arc::ptr_eq(&first.data, &second.data));
    }

    #[test]
    fn the_example_paper_loads() {
        let paper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/paper.falx");
        let source = read(&paper).ok().unwrap();
        let loaded = load(&source, paper.parent().unwrap(), &mut ImageCache::default())
            .ok()
            .unwrap();
        assert!(!loaded.pages.is_empty());
    }
}
