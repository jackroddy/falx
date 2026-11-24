//! Text shaped into glyphs, in the embedded fonts.

use std::ops::Range;

use rustybuzz::UnicodeBuffer;

use crate::fonts::{Face, Fonts};

/// One glyph, placed in points from the start of its run's baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub face: Face,
    /// The glyph's index in the font of `face`.
    pub id: u16,
    /// Points to the em.
    pub size: f32,
    pub x: f32,
    /// Down from the baseline is positive.
    pub y: f32,
    /// How far the pen moves on after this glyph.
    pub advance: f32,
    /// The bytes of the owner's `text` this glyph sets, which a PDF needs
    /// to copy the text back out. Glyphs of one cluster, such as a
    /// ligature and its marks, share a range. A glyph with no character
    /// of its own has an empty range.
    pub text: Range<usize>,
}

/// A string shaped in one face at one size.
#[derive(Debug, Clone, PartialEq)]
pub struct Shaped {
    /// The distance from the start of the run to the end of its last
    /// glyph's advance.
    pub width: f32,
    /// The face's ascent above the baseline.
    pub ascent: f32,
    /// The face's descent below the baseline, positive.
    pub descent: f32,
    pub glyphs: Vec<Glyph>,
    pub text: String,
}

/// `text` shaped in `face` at `size` points to the em, with the font's
/// standard ligatures and kerning.
pub fn shape(fonts: &Fonts, face: Face, size: f32, text: &str) -> Shaped {
    let font = fonts.typeface(face).face();
    let scale = size / font.units_per_em() as f32;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(font, &[], buffer);
    let mut clusters: Vec<usize> = shaped
        .glyph_infos()
        .iter()
        .map(|info| info.cluster as usize)
        .collect();
    clusters.sort_unstable();
    clusters.dedup();

    let mut width = 0.0;
    let mut glyphs = Vec::with_capacity(clusters.len());
    for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let advance = pos.x_advance as f32 * scale;
        let start = info.cluster as usize;
        let end = clusters
            .iter()
            .find(|&&c| c > start)
            .map_or(text.len(), |&c| c);
        glyphs.push(Glyph {
            face,
            id: info.glyph_id as u16,
            size,
            x: width + pos.x_offset as f32 * scale,
            y: -pos.y_offset as f32 * scale,
            advance,
            text: start..end,
        });
        width += advance;
    }
    Shaped {
        width,
        ascent: font.ascender() as f32 * scale,
        descent: -font.descender() as f32 * scale,
        glyphs,
        text: text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unkerned(face: Face, size: f32, text: &str) -> f32 {
        let fonts = Fonts::embedded();
        let font = fonts.typeface(face).face();
        let scale = size / font.units_per_em() as f32;
        text.chars()
            .map(|c| {
                let id = font.glyph_index(c).unwrap_or_default();
                font.glyph_hor_advance(id).unwrap_or(0) as f32 * scale
            })
            .sum()
    }

    fn shaped(face: Face, text: &str) -> Shaped {
        shape(&Fonts::embedded(), face, 100.0, text)
    }

    #[test]
    fn a_kerned_pair_is_narrower_than_its_advances() {
        let width = shaped(Face::Regular, "AV").width;
        assert!(width < unkerned(Face::Regular, 100.0, "AV") - 1.0);
    }

    #[test]
    fn glyphs_advance_from_the_start_and_sum_to_the_width() {
        let s = shaped(Face::Regular, "hello");
        assert_eq!(s.glyphs.len(), 5);
        assert_eq!(s.glyphs[0].x, 0.0);
        for w in s.glyphs.windows(2) {
            assert!((w[1].x - w[0].x - w[0].advance).abs() < 1e-3);
        }
        let last = s.glyphs.last().unwrap();
        assert!((s.width - (last.x + last.advance)).abs() < 1e-3);
        assert!(s.glyphs.iter().all(|g| g.y == 0.0 && g.size == 100.0));
    }

    #[test]
    fn width_scales_with_size() {
        let fonts = Fonts::embedded();
        let a = shape(&fonts, Face::Regular, 10.0, "Typeset");
        let b = shape(&fonts, Face::Regular, 20.0, "Typeset");
        assert!((b.width - 2.0 * a.width).abs() < 1e-2);
    }

    #[test]
    fn a_ligature_is_one_glyph_covering_its_characters() {
        let s = shaped(Face::Regular, "office");
        assert!(s.glyphs.len() < 6, "ffi did not ligate: {:?}", s.glyphs);
        let ligature = s.glyphs.iter().find(|g| g.text.len() > 1).unwrap();
        assert!(s.text[ligature.text.clone()].starts_with("ff"));
    }

    #[test]
    fn each_glyph_names_the_text_it_sets() {
        let s = shaped(Face::Regular, "a b");
        let text: Vec<&str> = s.glyphs.iter().map(|g| &s.text[g.text.clone()]).collect();
        assert_eq!(text, ["a", " ", "b"]);
    }

    #[test]
    fn faces_differ_and_glyphs_report_their_face() {
        let regular = shaped(Face::Regular, "Wide");
        let mono = shaped(Face::Mono, "Wide");
        assert_ne!(regular.width, mono.width);
        assert!(mono.glyphs.iter().all(|g| g.face == Face::Mono));
        assert!(regular.ascent > 0.0 && regular.descent > 0.0);
    }

    #[test]
    fn empty_text_is_empty() {
        let s = shaped(Face::Regular, "");
        assert!(s.glyphs.is_empty() && s.width == 0.0);
    }
}
