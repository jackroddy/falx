//! Math written in the LaTeX and amsmath subset falx reads, typeset after
//! the rules of *The TeXbook*, appendix G, with the constants and glyph
//! variants of an OpenType MATH table.
//!
//! [`layout`] parses a formula into a list of atoms and sets the list into
//! a [`MathBox`] of glyphs and rules.

use std::ops::Range;

mod font;
mod layout;
mod parse;

pub use font::MathFont;
pub use layout::{Aligned, MathBox, Rule, baseline_skip, layout, layout_rows};
#[cfg(test)]
pub(crate) use parse::command_names;
pub use parse::{command_for, environment_package, package, split_rows, typed_message, upgreek};
pub(crate) use parse::{knows, text_argument_start, typed_as_commands};

/// Why a formula is not valid, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    /// The bytes of the formula the message is about, or of the value of
    /// `constant` when it names one.
    pub span: Range<usize>,
    /// The index in the table of constants of the one whose value `span`
    /// is in, and the bytes of the formula of the use that read it.
    pub constant: Option<(usize, Range<usize>)>,
}

impl Error {
    fn new(message: impl Into<String>, span: Range<usize>) -> Error {
        Error {
            message: message.into(),
            span,
            constant: None,
        }
    }
}

/// Check that `formula` is math falx reads, with the `constants` it may
/// use.
pub fn check(formula: &str, constants: &[crate::lang::Constant]) -> Result<(), Error> {
    parse::parse(formula, constants).map(|_| ())
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (bytes {}..{})",
            self.message, self.span.start, self.span.end
        )
    }
}

impl std::error::Error for Error {}
