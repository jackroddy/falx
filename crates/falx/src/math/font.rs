use std::sync::Arc;

use rustybuzz::Face;
use self_cell::self_cell;
use ttf_parser::GlyphId;
use ttf_parser::math::{Constants, GlyphAssembly, Table};

/// What a font file holds that math is set from.
struct Tables<'a> {
    face: Face<'a>,
    constants: Constants<'a>,
    table: Table<'a>,
}

self_cell!(
    /// A font with an OpenType MATH table: its glyphs, and the constants,
    /// size variants and assemblies math is set with.
    pub struct MathFont {
        owner: Arc<[u8]>,
        #[covariant]
        dependent: Tables,
    }
);

/// The way to draw a character at a given size: one glyph, or parts
/// stacked bottom to top.
#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    Glyph(GlyphId),
    /// Each part's glyph and its offset up from the first's, in font
    /// units.
    Assembly(Vec<(GlyphId, f32)>),
}

impl MathFont {
    /// The math font in `bytes`, or why they are not one.
    pub fn parse(bytes: impl Into<Arc<[u8]>>) -> Result<MathFont, &'static str> {
        MathFont::try_new(bytes.into(), |b| {
            let face = Face::from_slice(b, 0).ok_or("is not a font file")?;
            let table = face.tables().math.ok_or("has no MATH table")?;
            Ok(Tables {
                constants: table.constants.ok_or("has no MATH constants")?,
                face,
                table,
            })
        })
    }

    pub fn face(&self) -> &Face<'_> {
        &self.borrow_dependent().face
    }

    pub fn constants(&self) -> &Constants<'_> {
        &self.borrow_dependent().constants
    }

    /// The font file.
    pub fn bytes(&self) -> &Arc<[u8]> {
        self.borrow_owner()
    }

    fn table(&self) -> &Table<'_> {
        &self.borrow_dependent().table
    }

    pub fn units_per_em(&self) -> f32 {
        self.face().units_per_em() as f32
    }

    pub fn glyph(&self, c: char) -> GlyphId {
        self.face().glyph_index(c).unwrap_or_default()
    }

    /// The italic correction of `glyph`, in font units.
    pub fn italic_correction(&self, glyph: GlyphId) -> f32 {
        self.table()
            .glyph_info
            .and_then(|i| i.italic_corrections)
            .and_then(|c| c.get(glyph))
            .map_or(0.0, |v| v.value as f32)
    }

    /// The horizontal position over `glyph` that an accent's own attachment
    /// point goes to, in font units, when the font gives one.
    pub fn top_accent_attachment(&self, glyph: GlyphId) -> Option<f32> {
        self.table()
            .glyph_info
            .and_then(|i| i.top_accent_attachments)
            .and_then(|a| a.get(glyph))
            .map(|v| v.value as f32)
    }

    /// The first vertical variant of `glyph` at least `height` font units
    /// tall from top to bottom, or an assembly of parts when none is,
    /// or the largest variant when the font has no assembly.
    pub fn vertical(&self, glyph: GlyphId, height: f32) -> Variant {
        let Some(variants) = self.table().variants else {
            return Variant::Glyph(glyph);
        };
        let Some(construction) = variants.vertical_constructions.get(glyph) else {
            return Variant::Glyph(glyph);
        };
        let mut largest = glyph;
        for v in construction.variants {
            largest = v.variant_glyph;
            if v.advance_measurement as f32 >= height {
                return Variant::Glyph(v.variant_glyph);
            }
        }
        match construction.assembly {
            Some(assembly) => Variant::Assembly(assemble(
                assembly,
                variants.min_connector_overlap as f32,
                height,
            )),
            None => Variant::Glyph(largest),
        }
    }
}

/// The parts of `assembly`, with its extenders repeated as few times as
/// make it at least `height` tall, and the overlap between parts spread
/// evenly so it is as close to `height` as the connectors allow.
fn assemble(assembly: GlyphAssembly, min_overlap: f32, height: f32) -> Vec<(GlyphId, f32)> {
    let parts: Vec<_> = assembly.parts.into_iter().collect();
    let length = |repeats: usize| -> (Vec<_>, f32) {
        let chosen: Vec<_> = parts
            .iter()
            .flat_map(|p| {
                let n = if p.part_flags.extender() { repeats } else { 1 };
                std::iter::repeat_n(*p, n)
            })
            .collect();
        let advances: f32 = chosen.iter().map(|p| p.full_advance as f32).sum();
        let joints = chosen.len().saturating_sub(1) as f32;
        (chosen, advances - joints * min_overlap)
    };
    let mut repeats = 0;
    let (chosen, longest) = loop {
        let (chosen, len) = length(repeats);
        if len >= height || repeats >= 64 {
            break (chosen, len);
        }
        repeats += 1;
    };

    // each joint overlaps by at most the shorter of the two connectors
    // that meet there
    let max_overlap = chosen
        .windows(2)
        .map(|w| w[0].end_connector_length.min(w[1].start_connector_length) as f32)
        .fold(f32::INFINITY, f32::min);
    let joints = chosen.len().saturating_sub(1) as f32;
    let overlap = if joints > 0.0 {
        (min_overlap + (longest - height).max(0.0) / joints).min(max_overlap.max(min_overlap))
    } else {
        0.0
    };
    let mut at = 0.0;
    chosen
        .iter()
        .map(|p| {
            let placed = (p.glyph_id, at);
            at += p.full_advance as f32 - overlap;
            placed
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::Fonts;

    #[test]
    fn a_taller_request_takes_a_larger_variant_and_then_an_assembly() {
        let fonts = Fonts::embedded();
        let font = fonts.math();
        let paren = font.glyph('(');
        assert_eq!(font.vertical(paren, 0.0), Variant::Glyph(paren));
        let Variant::Glyph(larger) = font.vertical(paren, 1500.0) else {
            panic!("expected a variant");
        };
        assert_ne!(larger, paren);
        let Variant::Assembly(parts) = font.vertical(paren, 20_000.0) else {
            panic!("expected an assembly");
        };
        let (last, at) = *parts.last().unwrap();
        let top = at + font.face().glyph_bounding_box(last).unwrap().height() as f32;
        assert!(top >= 20_000.0 * 0.95, "the parts reach {top}");
        assert!(parts.windows(2).all(|w| w[0].1 < w[1].1));
    }
}
