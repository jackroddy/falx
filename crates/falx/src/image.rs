//! Images a figure embeds: the file's bytes, its format, and its size.

use std::sync::{Arc, OnceLock};

use krilla::pdf::Pdf;
use tiny_skia::Pixmap;
use zune_jpeg::zune_core::bytestream::ZCursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    /// The first page of a PDF file.
    Pdf,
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
    /// when it states none, as graphicx sizes it. A PDF is the first
    /// page's crop box, turned by the page's `/Rotate`.
    pub fn new(data: impl Into<Arc<[u8]>>) -> Result<Image, String> {
        let data = data.into();
        let (format, (width, height)) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            (Format::Png, png_size(&data).ok_or("a damaged PNG file")?)
        } else if data.starts_with(&[0xff, 0xd8]) {
            (Format::Jpeg, jpeg_size(&data).ok_or("a damaged JPEG file")?)
        } else if data.starts_with(b"%PDF-") {
            (Format::Pdf, pdf_size(&data)?)
        } else {
            return Err("falx embeds PNG, JPEG and PDF images".into());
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
        Format::Pdf => None,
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

fn pdf_size(data: &Arc<[u8]>) -> Result<(f32, f32), String> {
    let pdf = Pdf::new(Arc::new(data.clone())).map_err(|_| "a damaged PDF file")?;
    let page = pdf.pages().first().ok_or("a PDF file with no pages")?;

    // the crop box clipped to the media box, with width and height
    // swapped for a quarter turn: the box krilla scales the embedded
    // page into, and the crop box is the one pdfTeX places by default
    Ok(page.render_dimensions())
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

    /// A one-page PDF whose page dictionary holds `page`, with a
    /// cross-reference table at the offsets the objects land on.
    fn pdf_with_page(page: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R {page} >>"),
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_size_from_the_media_box() {
        let image = Image::new(pdf_with_page("/MediaBox [0 0 200 100]")).unwrap();
        assert_eq!(image.format, Format::Pdf);
        assert_eq!((image.width, image.height), (200.0, 100.0));
    }

    #[test]
    fn pdf_size_from_the_crop_box_turned_by_rotate() {
        let crop = "/MediaBox [0 0 200 100] /CropBox [10 10 110 60]";
        let image = Image::new(pdf_with_page(crop)).unwrap();
        assert_eq!((image.width, image.height), (100.0, 50.0));
        let turned = Image::new(pdf_with_page(&format!("{crop} /Rotate 90"))).unwrap();
        assert_eq!((turned.width, turned.height), (50.0, 100.0));
    }

    #[test]
    fn pdf_example_is_letter_paper() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/falx-page.pdf"
        ))
        .unwrap();
        let image = Image::new(data).unwrap();
        assert_eq!((image.width, image.height), (612.0, 792.0));
    }

    #[test]
    fn a_damaged_pdf_is_an_error() {
        let error = Image::new(b"%PDF-1.7\nnot a pdf at all".to_vec()).unwrap_err();
        assert_eq!(error, "a damaged PDF file");
    }

    #[test]
    fn other_formats_are_errors() {
        assert!(Image::new(b"GIF89a".to_vec()).is_err());
    }
}
