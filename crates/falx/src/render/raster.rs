use std::collections::HashMap;

use tiny_skia::{
    Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Transform,
};
use ttf_parser::OutlineBuilder;
use zune_jpeg::zune_core::bytestream::ZCursor;

use crate::fonts::Fonts;
use crate::image::{Format, Image};
use crate::layout::{Mark, Page};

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

/// The page drawn on white, `scale` pixels to the point. A mark whose
/// image is not in `images` or cannot be decoded is left out.
pub fn raster(page: &Page, fonts: &Fonts, images: &HashMap<String, Image>, scale: f32) -> Raster {
    let width = (page.width * scale).ceil().max(1.0) as u32;
    let height = (page.height * scale).ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(width, height).expect("a pixmap of nonzero size");
    pixmap.fill(Color::WHITE);
    let mut black = Paint::default();
    black.set_color(Color::BLACK);
    black.anti_alias = true;

    for mark in &page.marks {
        match mark {
            Mark::Glyphs { x, y, glyphs, .. } => {
                for g in glyphs {
                    let face = fonts.typeface(g.face).face();
                    let mut outline = Outline(PathBuilder::new());
                    if face
                        .outline_glyph(ttf_parser::GlyphId(g.id), &mut outline)
                        .is_none()
                    {
                        continue;
                    }
                    let Some(path) = outline.0.finish() else {
                        continue;
                    };
                    // font units to pixels, with the font's y up
                    let s = g.size / face.units_per_em() as f32 * scale;
                    let place =
                        Transform::from_row(s, 0.0, 0.0, -s, (x + g.x) * scale, (y + g.y) * scale);
                    pixmap.fill_path(&path, &black, FillRule::Winding, place, None);
                }
            }
            Mark::Rule {
                x,
                y,
                width,
                height,
            } => {
                let rect = Rect::from_xywh(x * scale, y * scale, width * scale, height * scale);
                if let Some(rect) = rect {
                    pixmap.fill_rect(rect, &black, Transform::identity(), None);
                }
            }
            Mark::Image {
                x,
                y,
                width,
                height,
                path,
            } => {
                let Some(pixels) = images.get(path).and_then(decode) else {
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

fn decode(image: &Image) -> Option<Pixmap> {
    match image.format {
        Format::Png => Pixmap::decode_png(&image.data).ok(),
        Format::Jpeg => {
            let options = zune_jpeg::zune_core::options::DecoderOptions::default()
                .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
            let mut decoder =
                zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(&image.data[..]), options);
            let rgba = decoder.decode().ok()?;
            let info = decoder.info()?;
            let size = tiny_skia::IntSize::from_wh(info.width as u32, info.height as u32)?;
            Pixmap::from_vec(rgba, size)
        }
    }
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
