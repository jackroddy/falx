//! Colours as xcolor reads them: a name, a mix such as `red!30!blue`,
//! or the numbers of `\definecolor`.

use std::collections::HashMap;

/// An sRGB colour. The default is black.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Colour {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

/// The colours a page is drawn in where the document sets none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub paper: Colour,
    pub ink: Colour,
}

impl Default for Palette {
    fn default() -> Palette {
        Palette {
            paper: Colour::WHITE,
            ink: Colour::BLACK,
        }
    }
}

/// The colours xcolor defines without options, as red, green and blue
/// between 0 and 1.
const BASE: &[(&str, [f32; 3])] = &[
    ("black", [0.0, 0.0, 0.0]),
    ("white", [1.0, 1.0, 1.0]),
    ("red", [1.0, 0.0, 0.0]),
    ("green", [0.0, 1.0, 0.0]),
    ("blue", [0.0, 0.0, 1.0]),
    ("cyan", [0.0, 1.0, 1.0]),
    ("magenta", [1.0, 0.0, 1.0]),
    ("yellow", [1.0, 1.0, 0.0]),
    ("gray", [0.5, 0.5, 0.5]),
    ("darkgray", [0.25, 0.25, 0.25]),
    ("lightgray", [0.75, 0.75, 0.75]),
    ("brown", [0.75, 0.5, 0.25]),
    ("lime", [0.75, 1.0, 0.0]),
    ("olive", [0.5, 0.5, 0.0]),
    ("orange", [1.0, 0.5, 0.0]),
    ("pink", [1.0, 0.75, 0.75]),
    ("purple", [0.75, 0.0, 0.25]),
    ("teal", [0.0, 0.5, 0.5]),
    ("violet", [0.5, 0.0, 0.5]),
];

impl Colour {
    pub const BLACK: Colour = Colour::new(0, 0, 0);
    pub const WHITE: Colour = Colour::new(255, 255, 255);

    pub const fn new(red: u8, green: u8, blue: u8) -> Colour {
        Colour { red, green, blue }
    }

    fn from_unit(rgb: [f32; 3]) -> Colour {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Colour::new(byte(rgb[0]), byte(rgb[1]), byte(rgb[2]))
    }

    /// The xcolor name of this colour, when it is one of the base set.
    pub fn name(self) -> Option<&'static str> {
        BASE.iter()
            .find(|(_, rgb)| Colour::from_unit(*rgb) == self)
            .map(|(name, _)| *name)
    }

    /// The colour as six uppercase hex digits, as `\definecolor{..}{HTML}{..}`
    /// takes it.
    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.red, self.green, self.blue)
    }

    /// The colour `expression` names: a colour, or a mix `name!percent`
    /// or `name!percent!other`, which takes `percent` of `name` and the
    /// rest of `other`, or of white when there is no `other`. A mix may
    /// go on: `red!30!blue!50`. `defined` holds the colours the document
    /// has defined, which take the place of a base colour of the same
    /// name.
    pub fn parse(expression: &str, defined: &HashMap<String, Colour>) -> Result<Colour, String> {
        let lookup = |name: &str| {
            let name = name.trim();
            if let Some(colour) = defined.get(name) {
                return Ok(*colour);
            }
            BASE.iter()
                .find(|(base, _)| *base == name)
                .map(|(_, rgb)| Colour::from_unit(*rgb))
                .ok_or_else(|| {
                    format!("falx does not know the colour `{name}`; `\\definecolor` defines it")
                })
        };
        let mut parts = expression.split('!');
        let mut colour = lookup(parts.next().unwrap_or(""))?;
        while let Some(percent) = parts.next() {
            let percent: f32 = percent
                .trim()
                .parse()
                .ok()
                .filter(|p| (0.0..=100.0).contains(p))
                .ok_or_else(|| format!("`{percent}` is not a percentage from 0 to 100"))?;
            let other = match parts.next() {
                Some(name) => lookup(name)?,
                None => Colour::WHITE,
            };
            colour = colour.mixed(percent / 100.0, other);
        }
        Ok(colour)
    }

    /// The colour a `\definecolor` makes from `model` and `spec`: `HTML`
    /// with six hex digits, `rgb` with three numbers from 0 to 1, or
    /// `RGB` with three numbers from 0 to 255.
    pub fn define(model: &str, spec: &str) -> Result<Colour, String> {
        let numbers = |max: f32| -> Result<[f32; 3], String> {
            let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
            let [r, g, b] = parts[..] else {
                return Err(format!("`{spec}` is not three numbers"));
            };
            let mut rgb = [0.0; 3];
            for (slot, part) in rgb.iter_mut().zip([r, g, b]) {
                *slot = part
                    .parse::<f32>()
                    .ok()
                    .filter(|v| (0.0..=max).contains(v))
                    .ok_or_else(|| format!("`{part}` is not a number from 0 to {max}"))?
                    / max;
            }
            Ok(rgb)
        };
        match model {
            "HTML" => {
                let digits = spec.trim();
                let valid = digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit());
                if !valid {
                    return Err(format!("`{digits}` is not six hex digits"));
                }
                let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or(0);
                Ok(Colour::new(byte(0), byte(2), byte(4)))
            }
            "rgb" => numbers(1.0).map(Colour::from_unit),
            "RGB" => numbers(255.0).map(Colour::from_unit),
            _ => Err(format!(
                "falx reads the colour models `HTML`, `rgb` and `RGB`, not `{model}`"
            )),
        }
    }

    // `fraction` of this colour and the rest of `other`
    fn mixed(self, fraction: f32, other: Colour) -> Colour {
        let mix = |a: u8, b: u8| (a as f32 * fraction + b as f32 * (1.0 - fraction)).round() as u8;
        Colour::new(
            mix(self.red, other.red),
            mix(self.green, other.green),
            mix(self.blue, other.blue),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(expression: &str) -> Result<Colour, String> {
        Colour::parse(expression, &HashMap::new())
    }

    #[test]
    fn base_names_have_xcolors_values() {
        assert_eq!(parse("red"), Ok(Colour::new(255, 0, 0)));
        assert_eq!(parse("gray"), Ok(Colour::new(128, 128, 128)));
        assert_eq!(parse("brown"), Ok(Colour::new(191, 128, 64)));
        assert_eq!(parse("purple"), Ok(Colour::new(191, 0, 64)));
        assert_eq!(parse("black"), Ok(Colour::BLACK));
        assert_eq!(BASE.len(), 19);
    }

    #[test]
    fn every_base_colour_has_its_own_name() {
        for (name, _) in BASE {
            assert_eq!(parse(name).unwrap().name(), Some(*name));
        }
        assert_eq!(Colour::new(1, 2, 3).name(), None);
    }

    #[test]
    fn mixes_blend_with_white_or_the_next_colour() {
        assert_eq!(parse("red!50"), Ok(Colour::new(255, 128, 128)));
        assert_eq!(parse("red!100"), parse("red"));
        assert_eq!(parse("red!0"), Ok(Colour::WHITE));
        assert_eq!(parse("red!30!blue"), Ok(Colour::new(77, 0, 179)));
        assert_eq!(parse("red!50!blue!50!black"), Ok(Colour::new(64, 0, 64)));
    }

    #[test]
    fn a_defined_colour_takes_precedence_and_can_be_mixed() {
        let defined = HashMap::from([
            ("brand".to_string(), Colour::new(10, 20, 30)),
            ("red".to_string(), Colour::new(200, 0, 0)),
        ]);
        assert_eq!(
            Colour::parse("brand", &defined),
            Ok(Colour::new(10, 20, 30))
        );
        assert_eq!(Colour::parse("red", &defined), Ok(Colour::new(200, 0, 0)));
        assert_eq!(
            Colour::parse("brand!50!black", &defined),
            Ok(Colour::new(5, 10, 15))
        );
    }

    #[test]
    fn bad_names_and_percentages_say_so() {
        assert!(parse("mauve").unwrap_err().contains("`mauve`"));
        assert!(parse("red!x").unwrap_err().contains("percentage"));
        assert!(parse("red!101").unwrap_err().contains("percentage"));
        assert!(parse("red!50!mauve").unwrap_err().contains("`mauve`"));
    }

    #[test]
    fn models_define_colours() {
        assert_eq!(
            Colour::define("HTML", "FF8000"),
            Ok(Colour::new(255, 128, 0))
        );
        assert_eq!(
            Colour::define("HTML", "ff8000"),
            Ok(Colour::new(255, 128, 0))
        );
        assert_eq!(
            Colour::define("rgb", "1, 0.5, 0"),
            Ok(Colour::new(255, 128, 0))
        );
        assert_eq!(
            Colour::define("RGB", "255,128,0"),
            Ok(Colour::new(255, 128, 0))
        );
        assert!(Colour::define("HTML", "FF80").is_err());
        assert!(Colour::define("HTML", "GG8000").is_err());
        assert!(Colour::define("rgb", "1,2,0").is_err());
        assert!(Colour::define("rgb", "1,0").is_err());
        assert!(
            Colour::define("cmyk", "0,0,0,0")
                .unwrap_err()
                .contains("cmyk")
        );
    }

    #[test]
    fn hex_is_what_html_reads() {
        let colour = Colour::new(255, 128, 0);
        assert_eq!(colour.hex(), "FF8000");
        assert_eq!(Colour::define("HTML", &colour.hex()), Ok(colour));
    }
}
