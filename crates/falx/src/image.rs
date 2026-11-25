//! Images a figure embeds: the file's bytes, its format, and its size.

use std::sync::{Arc, OnceLock};

use tiny_skia::Pixmap;
use zune_jpeg::zune_core::bytestream::ZCursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

/// An image file a figure can embed.
#[derive(Clone, Debug)]
pub struct Image {
    pub format: Format,
    pub data: Arc<[u8]>,
    /// The width in points.
    pub width: f32,
    /// The height in points.
    pub height: f32,

    /// The decoded pixels, filled on first use and shared by clones.
    //
    // decoding a large PNG takes tens of milliseconds, and a viewer draws
    // the same figure again on every redraw; a PDF never needs the pixels
    pixels: Arc<OnceLock<Option<Pixmap>>>,
}

impl Image {
    /// The image in `data`, sized at its stated resolution, or 72 dpi
    /// when it states none, as graphicx sizes it.
    pub fn new(data: impl Into<Arc<[u8]>>) -> Result<Image, String> {
        let data = data.into();
        let (format, (width, height)) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            (Format::Png, png_size(&data).ok_or("a damaged PNG file")?)
        } else if data.starts_with(&[0xff, 0xd8]) {
            (Format::Jpeg, jpeg_size(&data).ok_or("a damaged JPEG file")?)
        } else {
            return Err("falx embeds PNG and JPEG images".into());
        };
        Ok(Image {
            format,
            data,
            width,
            height,
            pixels: Arc::default(),
        })
    }

    /// The decoded pixels, or `None` for data that does not decode.
    pub(crate) fn pixels(&self) -> Option<&Pixmap> {
        self.pixels.get_or_init(|| decode(self)).as_ref()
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

// a PNG's size from IHDR, scaled by pHYs when its unit is the metre
//
//   8 bytes  signature
//   then chunks: 4 length, 4 type, data, 4 crc
//   IHDR data: 4 width, 4 height, ...
//   pHYs data: 4 x pixels per unit, 4 y pixels per unit, 1 unit
fn png_size(data: &[u8]) -> Option<(f32, f32)> {
    let be = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    let mut at = 8;
    let mut pixels = None;
    let mut dpi = (72.0, 72.0);
    while at + 8 <= data.len() {
        let len = be(at)? as usize;
        let kind = data.get(at + 4..at + 8)?;
        let body = at + 8;
        match kind {
            b"IHDR" => pixels = Some((be(body)? as f32, be(body + 4)? as f32)),
            b"pHYs" if data.get(body + 8) == Some(&1) => {
                let per_inch = |p: u32| p as f32 * 0.0254;
                dpi = (per_inch(be(body)?), per_inch(be(body + 4)?));
            }
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
        at = body + len + 4;
    }
    let (w, h) = pixels?;
    Some((w * 72.0 / dpi.0, h * 72.0 / dpi.1))
}

// a JPEG's size from its first start-of-frame marker
fn jpeg_size(data: &[u8]) -> Option<(f32, f32)> {
    let mut at = 2;
    while at + 4 <= data.len() {
        if data[at] != 0xff {
            return None;
        }
        let marker = data[at + 1];
        let len = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        // SOF0 to SOF15, except DHT (c4), JPG (c8) and DAC (cc)
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let height = u16::from_be_bytes([*data.get(at + 5)?, *data.get(at + 6)?]);
            let width = u16::from_be_bytes([*data.get(at + 7)?, *data.get(at + 8)?]);
            return Some((width as f32, height as f32));
        }
        at += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_size_at_72_dpi() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/gradient.png"
        ))
        .unwrap();
        let image = Image::new(data).unwrap();
        assert_eq!(image.format, Format::Png);
        assert_eq!((image.width, image.height), (320.0, 160.0));
    }

    #[test]
    fn other_formats_are_errors() {
        assert!(Image::new(b"GIF89a".to_vec()).is_err());
    }
}
