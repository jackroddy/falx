//! The settings in `falx/config.toml`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use falx::colour::{Colour, Palette};
use serde::Deserialize;

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    palette: Section,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    paper: Option<String>,
    ink: Option<String>,
    background: Option<String>,
}

/// The settings of the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The colours of each page.
    pub palette: Palette,
    /// The colour of the pane behind the pages.
    pub background: Colour,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            palette: Palette::default(),
            background: Colour::new(0x60, 0x60, 0x60),
        }
    }
}

/// The settings `falx/config.toml` sets, or the default ones when there
/// is no file. A file that cannot be read is reported on stderr and
/// gives the default settings.
pub fn settings() -> Settings {
    let Some(path) = path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ) else {
        return Settings::default();
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            eprintln!("falx-gui: {}: {e}", path.display());
            return Settings::default();
        }
    };
    parse(&text).unwrap_or_else(|e| {
        eprintln!("falx-gui: {}: {e}", path.display());
        Settings::default()
    })
}

/// The path of `config.toml`: in a `falx` folder of `config`,
/// `$XDG_CONFIG_HOME`, or without one, of `.config` in `home`.
pub fn path(config: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let dir = match config.filter(|c| !c.is_empty()) {
        Some(config) => PathBuf::from(config),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(dir.join("falx").join("config.toml"))
}

/// The settings the text of a `falx/config.toml` sets. A colour it
/// leaves out keeps its default.
pub fn parse(text: &str) -> Result<Settings, String> {
    let file: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
    let mut settings = Settings::default();
    if let Some(paper) = &file.palette.paper {
        settings.palette.paper = colour("paper", paper)?;
    }
    if let Some(ink) = &file.palette.ink {
        settings.palette.ink = colour("ink", ink)?;
    }
    if let Some(background) = &file.palette.background {
        settings.background = colour("background", background)?;
    }
    Ok(settings)
}

fn colour(key: &str, value: &str) -> Result<Colour, String> {
    value
        .strip_prefix('#')
        .and_then(|digits| Colour::define("HTML", digits).ok())
        .ok_or_else(|| format!("`{key}` is `{value}`, not a colour such as `#1e1e2e`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_palette_sets_every_colour() {
        let text = "[palette]\npaper = \"#1e1e2e\"\nink = \"#CDD6F4\"\nbackground = \"#101010\"\n";
        assert_eq!(
            parse(text),
            Ok(Settings {
                palette: Palette {
                    paper: Colour::new(0x1e, 0x1e, 0x2e),
                    ink: Colour::new(0xcd, 0xd6, 0xf4),
                },
                background: Colour::new(0x10, 0x10, 0x10),
            })
        );
    }

    #[test]
    fn a_colour_left_out_keeps_its_default() {
        let settings = parse("[palette]\nink = \"#cdd6f4\"\n").unwrap();
        assert_eq!(settings.palette.paper, Colour::WHITE);
        assert_eq!(settings.palette.ink, Colour::new(0xcd, 0xd6, 0xf4));
        assert_eq!(settings.background, Settings::default().background);
        assert_eq!(parse("[palette]\n"), Ok(Settings::default()));
    }

    #[test]
    fn a_file_without_a_palette_gives_the_default() {
        assert_eq!(parse(""), Ok(Settings::default()));
        assert_eq!(parse("[other]\nkey = 1\n"), Ok(Settings::default()));
    }

    #[test]
    fn mistakes_say_what_is_wrong() {
        assert!(parse("[palette").is_err());
        assert!(parse("[palette]\npaper = 3\n").is_err());
        assert!(parse("[palette]\npapr = \"#000000\"\n").is_err());
        for bad in ["1e1e2e", "#1e1e2", "#1e1e2g", "black"] {
            let message = parse(&format!("[palette]\npaper = \"{bad}\"\n")).unwrap_err();
            assert!(message.contains(&format!("`{bad}`")), "{message}");
        }
    }

    #[test]
    fn the_file_is_in_the_config_folder() {
        let os = |s: &'static str| Some(OsStr::new(s));
        assert_eq!(
            path(os("/c"), os("/h")),
            Some(PathBuf::from("/c/falx/config.toml"))
        );
        assert_eq!(
            path(os(""), os("/h")),
            Some(PathBuf::from("/h/.config/falx/config.toml"))
        );
        assert_eq!(
            path(None, os("/h")),
            Some(PathBuf::from("/h/.config/falx/config.toml"))
        );
        assert_eq!(path(None, None), None);
    }
}
