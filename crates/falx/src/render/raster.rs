use std::collections::HashMap;

use tiny_skia::{
    Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Transform,
};
use ttf_parser::OutlineBuilder;

use crate::colour::Palette;
use crate::fonts::{Face, Fonts};
use crate::image::{Format, Image};
use crate::layout::{Kind, Page};

/// A page drawn to pixels.
pub struct Raster {
    pub width: u32,
    pub height: u32,

    /// Four bytes to a pixel, red first, rows from the top. Every pixel is
    /// opaque, so premultiplied and straight alpha are the same.
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let pixmap = Pixmap::from_vec(
            self.rgba.clone(),
            tiny_skia::IntSize::from_wh(self.width, self.height).ok_or("an empty raster")?,
        )
        .ok_or("a raster of the wrong length")?;
        pixmap.encode_png().map_err(|e| e.to_string())
    }
}

/// The page drawn in `palette`, `scale` pixels to the point. A mark whose
/// image is not in `images` or cannot be decoded is left out, and a PDF
/// image is a grey box.
pub fn raster(
    page: &Page,
    fonts: &Fonts,
    images: &HashMap<String, Image>,
    palette: Palette,
    scale: f32,
) -> Raster {
    let width = (page.width * scale).ceil().max(1.0) as u32;
    let height = (page.height * scale).ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(width, height).expect("a pixmap of nonzero size");
    let paper = palette.paper;
    pixmap.fill(Color::from_rgba8(paper.red, paper.green, paper.blue, 255));

    let mut images_of_glyphs: HashMap<GlyphKey, Option<GlyphImage>> = HashMap::new();
    for mark in &page.marks {
        let (x, y) = (mark.x, mark.y);
        let colour = mark.colour.unwrap_or(palette.ink);
        let mut paint = Paint::default();
        paint.set_color_rgba8(colour.red, colour.green, colour.blue, 255);
        paint.anti_alias = true;
        match &mark.kind {
            Kind::Glyphs { glyphs, .. } => {
                for g in glyphs {
                    let gx = (x + g.x) * scale;
                    let gy = (y + g.y) * scale;
                    let key = GlyphKey {
                        face: g.face,
                        id: g.id,
                        size: (g.size * scale * 64.0).round() as u32,
                        fx: ((gx - gx.floor()) * STEPS).floor() as u8,
                        fy: ((gy - gy.floor()) * STEPS).floor() as u8,
                        colour: [colour.red, colour.green, colour.blue],
                    };
                    let image = images_of_glyphs
                        .entry(key)
                        .or_insert_with(|| glyph_image(fonts, &key, &paint));
                    if let Some(image) = image {
                        let (left, top) = (
                            gx.floor() as i32 + image.left,
                            gy.floor() as i32 + image.top,
                        );
                        pixmap.draw_pixmap(
                            left,
                            top,
                            image.pixmap.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
            Kind::Rule { width, height } => {
                let rect = Rect::from_xywh(x * scale, y * scale, width * scale, height * scale);
                if let Some(rect) = rect {
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
            Kind::Image {
                width,
                height,
                path,
            } => {
                let Some(image) = images.get(path) else {
                    continue;
                };
                if image.format == Format::Pdf {
                    let rect = Rect::from_xywh(x * scale, y * scale, width * scale, height * scale);
                    if let Some(rect) = rect {
                        paint.set_color_rgba8(PLACEHOLDER, PLACEHOLDER, PLACEHOLDER, 255);
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                    continue;
                }
                let Some(pixels) = image.pixels() else {
                    continue;
                };
                let place = Transform::from_row(
                    width * scale / pixels.width() as f32,
                    0.0,
                    0.0,
                    height * scale / pixels.height() as f32,
                    x * scale,
                    y * scale,
                );
                let paint = PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                };
                pixmap.draw_pixmap(0, 0, pixels.as_ref(), &paint, place, None);
            }
        }
    }
    Raster {
        width,
        height,
        rgba: pixmap.take(),
    }
}

/// The grey of the box drawn in place of a PDF image.
const PLACEHOLDER: u8 = 0xd0;

/// Steps to a pixel at which a glyph image is drawn, across and down.
const STEPS: f32 = 4.0;

/// What a glyph image depends on. `size` is the pixel size in 64ths,
/// and `fx` and `fy` place the glyph's origin within its pixel in
/// steps of `1 / STEPS`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: Face,
    id: u16,
    size: u32,
    fx: u8,
    fy: u8,
    colour: [u8; 3],
}

/// A glyph drawn once, and where its image's top-left corner sits from
/// the pixel that holds the glyph's origin.
struct GlyphImage {
    pixmap: Pixmap,
    left: i32,
    top: i32,
}

fn glyph_image(fonts: &Fonts, key: &GlyphKey, paint: &Paint) -> Option<GlyphImage> {
    let face = fonts.typeface(key.face).face();
    let mut outline = Outline(PathBuilder::new());
    face.outline_glyph(ttf_parser::GlyphId(key.id), &mut outline)?;
    let path = outline.0.finish()?;
    // font units to pixels, with the font's y up, and the origin at its
    // offset within the pixel
    let s = key.size as f32 / 64.0 / face.units_per_em() as f32;
    let (ox, oy) = (key.fx as f32 / STEPS, key.fy as f32 / STEPS);
    let place = Transform::from_row(s, 0.0, 0.0, -s, ox, oy);
    let bounds = path.clone().transform(place)?.bounds();
    // a pixel of room on each side for the antialiased edge
    let left = bounds.left().floor() as i32 - 1;
    let top = bounds.top().floor() as i32 - 1;
    let width = (bounds.right().ceil() as i32 + 1 - left).max(1) as u32;
    let height = (bounds.bottom().ceil() as i32 + 1 - top).max(1) as u32;
    let mut pixmap = Pixmap::new(width, height)?;
    let shift = place.post_translate(-left as f32, -top as f32);
    pixmap.fill_path(&path, paint, FillRule::Winding, shift, None);
    Some(GlyphImage { pixmap, left, top })
}

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}
