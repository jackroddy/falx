//! falx is almost latex. Checks a document written in a LaTeX inspired
//! syntax and renders it to PDF or PNG.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, anyhow, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};

use falx::colour::Palette;
use falx::doc::Document;
use falx::fonts::Fonts;
use falx::image::Image;
use falx::lang::Error;
use falx::latex;
use falx::layout::Page;
use falx::{cite, doc, layout, render};

#[derive(Parser)]
#[command(
    name = "falx",
    about = "falx is almost latex: typesets documents in a LaTeX inspired syntax"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build and lay out a document, and report its errors without rendering
    Check(CheckArgs),
    /// Render a document to a PDF, or to a PNG for each page
    Render(RenderArgs),
    /// Write a document as a LaTeX file, for `pdflatex` or Overleaf
    Latex(LatexArgs),
}

#[derive(Args)]
struct LatexArgs {
    /// The document to convert
    #[arg(value_name = "file")]
    file: PathBuf,

    /// Where the LaTeX goes [default: the file with the extension tex]
    #[arg(long, value_name = "path")]
    out: Option<PathBuf>,
}

#[derive(Args)]
struct CheckArgs {
    /// The document to check
    #[arg(value_name = "file")]
    file: PathBuf,
}

#[derive(Args)]
struct RenderArgs {
    /// The document to render
    #[arg(value_name = "file")]
    file: PathBuf,

    /// Where the output goes [default: the file with the format's extension]
    #[arg(long, value_name = "path")]
    out: Option<PathBuf>,

    /// The format to write [default: from the extension of --out, else pdf]
    #[arg(long, value_enum, value_name = "format")]
    format: Option<Format>,

    /// (png) pixels to each point
    #[arg(long, value_name = "n", default_value_t = 2.0)]
    scale: f32,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Format {
    Pdf,
    Png,
}

/// A problem with a document, which prints as `path:line:column: message`.
struct Located(String);

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            match e.downcast_ref::<Located>() {
                Some(Located(message)) => eprintln!("{message}"),
                None => eprintln!("falx: {e:#}"),
            }
            ExitCode::FAILURE
        }
    }
}

impl std::fmt::Debug for Located {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for Located {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Located {}

fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Command::Check(args) => {
            typeset(&args.file)?;
            Ok(())
        }
        Command::Render(args) => render_file(args),
        Command::Latex(args) => latex_file(args),
    }
}

/// A document laid out, with the images it embeds.
struct Typeset {
    pages: Vec<Page>,
    fonts: Fonts,
    images: HashMap<String, Image>,
}

fn typeset(file: &Path) -> anyhow::Result<Typeset> {
    let source = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let at = |e: Error| Located(format!("{}:{}", file.display(), e.display(&source)));
    let mut document = doc::build(&source, &today()).map_err(at)?;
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
                return Err(at(error).into());
            }
        };
    }
    cite_from_files(&mut document, dir).map_err(at)?;
    let fonts = Fonts::embedded();
    let (pages, warnings) = layout::layout_with_warnings(&document, &fonts, &images).map_err(at)?;
    for warning in warnings {
        let warning = Error::new(warning.message, warning.span);
        eprintln!(
            "{}:{}",
            file.display(),
            warning.display(&source).replacen(": ", ": warning: ", 1)
        );
    }
    Ok(Typeset {
        pages,
        fonts,
        images,
    })
}

/// Resolve the citations of `document` from the `.bib` files it names,
/// read from `dir`.
fn cite_from_files(document: &mut Document, dir: &Path) -> Result<(), Error> {
    let mut bibs = HashMap::new();
    for file in document.bibliographies() {
        let path = dir.join(format!("{}.bib", file.name));
        match fs::read_to_string(&path) {
            Ok(text) => bibs.insert(file.name.clone(), text),
            Err(e) => {
                return Err(Error::new(
                    format!("{}.bib: {e}", file.name),
                    file.span.clone(),
                ));
            }
        };
    }
    cite::resolve(document, &bibs)
}

fn latex_file(args: LatexArgs) -> anyhow::Result<()> {
    let file = &args.file;
    let source = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let at = |e: Error| Located(format!("{}:{}", file.display(), e.display(&source)));
    let mut document = doc::build(&source, &today()).map_err(at)?;
    // the writer declares the Greek letters of the cited entries
    cite_from_files(&mut document, file.parent().unwrap_or(Path::new(""))).map_err(at)?;
    let out = args.out.unwrap_or_else(|| file.with_extension("tex"));
    let tex = latex::write(&document);
    fs::write(&out, tex).with_context(|| format!("writing {}", out.display()))
}

fn render_file(args: RenderArgs) -> anyhow::Result<()> {
    let format = match (args.format, &args.out) {
        (Some(format), _) => format,
        (None, Some(out)) => match out.extension().and_then(|e| e.to_str()) {
            Some("png") => Format::Png,
            _ => Format::Pdf,
        },
        (None, None) => Format::Pdf,
    };
    let out = args.out.unwrap_or_else(|| {
        args.file
            .with_extension(if format == Format::Png { "png" } else { "pdf" })
    });
    let Typeset {
        pages,
        fonts,
        images,
    } = typeset(&args.file)?;
    match format {
        Format::Pdf => {
            let bytes = render::pdf(&pages, &fonts, &images).map_err(|e| anyhow!(e))?;
            fs::write(&out, bytes).with_context(|| format!("writing {}", out.display()))?;
        }
        Format::Png => {
            if !(args.scale > 0.0 && args.scale.is_finite()) {
                bail!("--scale must be positive");
            }
            let stem = out.file_stem().unwrap_or_default().to_string_lossy();
            for (k, page) in pages.iter().enumerate() {
                let path = out.with_file_name(format!("{stem}-{}.png", k + 1));
                let bytes = render::raster(page, &fonts, &images, Palette::default(), args.scale)
                    .encode_png()
                    .map_err(|e| anyhow!(e))?;
                fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
            }
        }
    }
    Ok(())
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
}
