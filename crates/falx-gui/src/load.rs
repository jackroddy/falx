//! Reading a document from disk and laying it out.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use falx::fonts::Fonts;
use falx::image::Image;
use falx::lang::Error;
use falx::layout::Page;
use falx::{doc, layout};

/// A document laid out, with the images it embeds.
pub struct Loaded {
    pub pages: Vec<Page>,
    pub fonts: Fonts,
    pub images: HashMap<String, Image>,
}

/// Read, build and lay out the file. An error is a message ready to show,
/// `line:column: message` when it belongs to a place in the source.
pub fn load(file: &Path) -> Result<Loaded, String> {
    let source =
        fs::read_to_string(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let at = |e: Error| e.display(&source);
    let document = doc::build(&source, &today()).map_err(at)?;
    let dir = file.parent().unwrap_or(Path::new(""));
    let mut images = HashMap::new();
    for image in document.images() {
        if images.contains_key(&image.path) {
            continue;
        }
        let read = fs::read(dir.join(&image.path))
            .map_err(|e| e.to_string())
            .and_then(Image::new);
        match read {
            Ok(loaded) => images.insert(image.path.clone(), loaded),
            Err(message) => {
                let error = Error::new(format!("{}: {message}", image.path), image.span.clone());
                return Err(at(error));
            }
        };
    }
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
    use super::*;

    #[test]
    fn dates_from_day_counts() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11016), (2000, 2, 29));
        assert_eq!(civil_from_days(20781), (2026, 11, 24));
    }

    #[test]
    fn a_missing_file_is_an_error_message() {
        let error = load(Path::new("no/such/file.falx")).err().unwrap();
        assert!(error.starts_with("reading no/such/file.falx"));
    }

    #[test]
    fn the_example_paper_loads() {
        let paper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/paper.falx");
        assert!(!load(&paper).unwrap().pages.is_empty());
    }
}
