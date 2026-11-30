use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image as PdfImage;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule};
use krilla::pdf::{Pdf, PdfDocument};
use krilla::surface::Surface;
use krilla::text::{Font as PdfFont, GlyphId, KrillaGlyph};

use crate::colour::Colour;
use crate::fonts::{Face, Fonts};
use crate::image::{Format, Image};
use crate::layout::{Kind, Mark, Page};
use crate::text::Glyph;

/// The pages as a PDF, one PDF page to each. Text is set in the
/// embedded fonts, as subsets, so it can be selected and copied.
///
/// # Errors
///
/// If a page has no size, a font cannot be embedded, an image is missing
/// from `images` or cannot be decoded, or the PDF cannot be written.
pub fn pdf(
    pages: &[Page],
    fonts: &Fonts,
    images: &HashMap<String, Image>,
) -> Result<Vec<u8>, String> {
    let mut document = Document::new();
    let mut drawing = Drawing {
        fonts,
        images,
        pdf_fonts: HashMap::new(),
        pdf_images: HashMap::new(),
        unicode: HashMap::new(),
    };
    for page in pages {
        let settings =
            PageSettings::from_wh(page.width, page.height).ok_or("a page has no size")?;
        let mut pdf_page = document.start_page_with(settings);
        let mut surface = pdf_page.surface();
        for mark in &page.marks {
            drawing.mark(&mut surface, mark)?;
        }
        surface.finish();
        pdf_page.finish();
    }
    document.finish().map_err(|e| format!("{e:?}"))
}

struct Drawing<'a> {
    fonts: &'a Fonts,
    images: &'a HashMap<String, Image>,
    pdf_fonts: HashMap<Face, PdfFont>,
    pdf_images: HashMap<&'a str, Embed>,

    /// The character each glyph of a face sets, from its cmap, for the
    /// glyphs of formulas, which carry no text of their own.
    unicode: HashMap<Face, HashMap<u16, char>>,
}

impl<'a> Drawing<'a> {
    fn mark(&mut self, surface: &mut Surface, mark: &'a Mark) -> Result<(), String> {
        let (x, y) = (&mark.x, &mark.y);
        surface.set_fill(Some(fill(mark.colour.unwrap_or(Colour::BLACK))));
        surface.set_stroke(None);
        match &mark.kind {
            Kind::Glyphs { glyphs, text } => {
                let mut start = 0;
                while start < glyphs.len() {
                    let (face, size) = (glyphs[start].face, glyphs[start].size);
                    let len = glyphs[start..]
                        .iter()
                        .take_while(|g| g.face == face && g.size == size)
                        .count();
                    let run = &glyphs[start..start + len];
                    self.run(surface, run, text, Point::from_xy(*x, *y), face, size)?;
                    start += len;
                }
            }
            Kind::Rule { width, height } => {
                if let Some(rect) = Rect::from_xywh(*x, *y, *width, *height) {
                    let mut builder = PathBuilder::new();
                    builder.push_rect(rect);
                    if let Some(path) = builder.finish() {
                        surface.draw_path(&path);
                    }
                }
            }
            Kind::Image {
                width,
                height,
                path,
            } => {
                let embed = self.image(path)?;
                let size = Size::from_wh(*width, *height).ok_or("an image has no size")?;
                surface.push_transform(&Transform::from_translate(*x, *y));
                match embed {
                    Embed::Image(image) => surface.draw_image(image, size),
                    Embed::Page(document) => surface.draw_pdf_page(&document, size, 0),
                }
                surface.pop();
            }
        }
        Ok(())
    }

    /// Draw `glyphs`, all in `face` at `size`, each at the place the
    /// layout gave it relative to `origin`.
    fn run(
        &mut self,
        surface: &mut Surface,
        glyphs: &[Glyph],
        text: &str,
        origin: Point,
        face: Face,
        size: f32,
    ) -> Result<(), String> {
        let pdf_font = self.font(face)?;
        let mut chars = String::new();
        let mut placed = Vec::with_capacity(glyphs.len());
        let mut previous: Option<(&Range<usize>, Range<usize>)> = None;
        for (k, g) in glyphs.iter().enumerate() {
            // glyphs of one cluster share its text, so a ligature
            // copies out once
            let range = match previous {
                Some((source, ref range)) if *source == g.text && !g.text.is_empty() => {
                    range.clone()
                }
                _ => {
                    let from = chars.len();
                    if g.text.is_empty() {
                        if let Some(c) = self.char_of(face, g.id) {
                            chars.push(c);
                        }
                    } else {
                        chars.push_str(&text[g.text.clone()]);
                    }
                    from..chars.len()
                }
            };
            previous = Some((&g.text, range.clone()));

            // the advance reaches the next glyph's place, so every
            // glyph lands where the layout put it
            let advance = match glyphs.get(k + 1) {
                Some(next) => next.x - g.x,
                None => g.advance,
            };
            placed.push(KrillaGlyph::new(
                GlyphId::new(g.id as u32),
                advance / size,
                0.0,
                -g.y / size,
                0.0,
                range,
                None,
            ));
        }
        let start = Point::from_xy(origin.x + glyphs[0].x, origin.y);
        surface.draw_glyphs(start, &placed, pdf_font, &chars, size, false);
        Ok(())
    }

    fn font(&mut self, face: Face) -> Result<PdfFont, String> {
        if let Some(font) = self.pdf_fonts.get(&face) {
            return Ok(font.clone());
        }
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> =
            Arc::new(self.fonts.typeface(face).bytes().clone());
        let font = PdfFont::new(bytes.into(), 0).ok_or(format!("cannot embed {face:?}"))?;
        self.pdf_fonts.insert(face, font.clone());
        Ok(font)
    }

    fn image(&mut self, path: &'a str) -> Result<Embed, String> {
        if let Some(image) = self.pdf_images.get(path) {
            return Ok(image.clone());
        }
        let source = self
            .images
            .get(path)
            .ok_or(format!("no image for `{path}`"))?;
        let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(source.data.clone());
        let embed = match source.format {
            Format::Png => PdfImage::from_png(data.into(), true).map(Embed::Image),
            Format::Jpeg => PdfImage::from_jpeg(data.into(), true).map(Embed::Image),
            Format::Pdf => Pdf::new(Arc::new(source.data.clone()))
                .map(|pdf| Embed::Page(PdfDocument::new(Arc::new(pdf))))
                .map_err(|_| "a damaged PDF file".to_string()),
        }
        .map_err(|e| format!("cannot embed `{path}`: {e}"))?;
        self.pdf_images.insert(path, embed.clone());
        Ok(embed)
    }

    /// The character glyph `id` of `face` sets, when its cmap maps one
    /// to it.
    fn char_of(&mut self, face: Face, id: u16) -> Option<char> {
        let fonts = self.fonts;
        let map = self.unicode.entry(face).or_insert_with(|| {
            let mut map = HashMap::new();
            let Some(cmap) = fonts.typeface(face).face().tables().cmap else {
                return map;
            };
            for subtable in cmap.subtables.into_iter().filter(|s| s.is_unicode()) {
                subtable.codepoints(|c| {
                    if let (Some(g), Some(c)) = (subtable.glyph_index(c), char::from_u32(c)) {
                        map.entry(g.0).or_insert(c);
                    }
                });
            }
            map
        });
        map.get(&id).copied()
    }
}

/// An image as krilla draws it: pixels, or a page of another PDF.
#[derive(Clone)]
enum Embed {
    Image(PdfImage),
    Page(PdfDocument),
}

fn fill(colour: Colour) -> Fill {
    Fill {
        paint: rgb::Color::new(colour.red, colour.green, colour.blue).into(),
        opacity: NormalizedF32::ONE,
        rule: FillRule::NonZero,
    }
}
