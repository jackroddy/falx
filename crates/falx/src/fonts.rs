//! The fonts falx embeds: five text faces and a math font.

use std::sync::{Arc, LazyLock};

use rustybuzz::Face as ShapingFace;
use self_cell::self_cell;

use crate::math::MathFont;

static REGULAR: &[u8] = include_bytes!("../assets/fonts/NewCM10-Book.otf");
static ITALIC: &[u8] = include_bytes!("../assets/fonts/NewCM10-BookItalic.otf");
static BOLD: &[u8] = include_bytes!("../assets/fonts/NewCM10-Bold.otf");
static BOLD_ITALIC: &[u8] = include_bytes!("../assets/fonts/NewCM10-BoldItalic.otf");
static MONO: &[u8] = include_bytes!("../assets/fonts/NewCMMono10-Book.otf");
static MATH: &[u8] = include_bytes!("../assets/fonts/NewCMMath-Book.otf");

static EMBEDDED: LazyLock<Fonts> = LazyLock::new(|| {
    let typeface = |data: &'static [u8]| {
        Typeface::parse(Arc::<[u8]>::from(data)).expect("the embedded font parses")
    };
    Fonts(Arc::new(Set {
        typefaces: [
            typeface(REGULAR),
            typeface(ITALIC),
            typeface(BOLD),
            typeface(BOLD_ITALIC),
            typeface(MONO),
            typeface(MATH),
        ],
        math: MathFont::parse(MATH).expect("the embedded math font has a MATH table"),
    }))
});

/// One of the embedded fonts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    Regular,
    Italic,
    Bold,
    BoldItalic,
    Mono,
    Math,
}

// the face borrows the bytes the same cell owns
self_cell!(
    /// A font file and the face parsed from it.
    pub struct Typeface {
        owner: Arc<[u8]>,
        #[covariant]
        dependent: ShapingFace,
    }
);

impl Typeface {
    /// The face in the first font of `bytes`, or `None` when they are not a font.
    pub fn parse(bytes: impl Into<Arc<[u8]>>) -> Option<Typeface> {
        Typeface::try_new(bytes.into(), |b| ShapingFace::from_slice(b, 0).ok_or(())).ok()
    }

    pub fn face(&self) -> &ShapingFace<'_> {
        self.borrow_dependent()
    }

    /// The font file.
    pub fn bytes(&self) -> &Arc<[u8]> {
        self.borrow_owner()
    }
}

/// The embedded fonts. A clone shares them.
#[derive(Clone)]
pub struct Fonts(Arc<Set>);

struct Set {
    /// Indexed by `Face as usize`.
    typefaces: [Typeface; 6],
    math: MathFont,
}

impl Fonts {
    pub fn embedded() -> Fonts {
        EMBEDDED.clone()
    }

    pub fn typeface(&self, face: Face) -> &Typeface {
        &self.0.typefaces[face as usize]
    }

    pub fn math(&self) -> &MathFont {
        &self.0.math
    }
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fonts")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_parses_and_the_math_face_has_a_math_table() {
        let fonts = Fonts::embedded();
        for face in [
            Face::Regular,
            Face::Italic,
            Face::Bold,
            Face::BoldItalic,
            Face::Mono,
            Face::Math,
        ] {
            let typeface = fonts.typeface(face);
            assert!(typeface.face().glyph_index('a').is_some(), "{face:?}");
            if face == Face::Math {
                assert!(typeface.face().tables().math.is_some());
            }
        }
    }

    #[test]
    fn a_clone_shares_the_fonts() {
        let a = Fonts::embedded();
        let b = a.clone();
        assert!(Arc::ptr_eq(&a.0, &b.0));
        assert!(Arc::ptr_eq(&a.0, &Fonts::embedded().0));
    }
}
