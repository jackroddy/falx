//! Drawing pages: to a PDF for the file, or to pixels for the viewer.

mod pdf;
mod raster;

pub use pdf::pdf;
pub use raster::{Raster, raster};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::fonts::Fonts;
    use crate::image::Image;
    use crate::layout::{self, Page};

    fn paper() -> (Vec<Page>, Fonts, HashMap<String, Image>) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/");
        let source = std::fs::read_to_string(format!("{dir}paper.falx")).unwrap();
        let document = crate::doc::build(&source, "November 24, 2026").unwrap();
        let fonts = Fonts::embedded();
        let image = Image::new(std::fs::read(format!("{dir}gradient.png")).unwrap()).unwrap();
        let images = HashMap::from([("gradient.png".to_string(), image)]);
        let pages = layout::layout(&document, &fonts, &images).unwrap();
        (pages, fonts, images)
    }

    fn name(object: &lopdf::Object) -> String {
        String::from_utf8_lossy(object.as_name().unwrap()).into_owned()
    }

    fn load() -> (Vec<Page>, lopdf::Document) {
        let (pages, fonts, images) = paper();
        let bytes = pdf(&pages, &fonts, &images).unwrap();
        (pages, lopdf::Document::load_mem(&bytes).unwrap())
    }

    #[test]
    fn a_pdf_page_for_each_page_at_its_size() {
        let (pages, doc) = load();
        let numbers = doc.get_pages();
        assert_eq!(numbers.len(), pages.len());
        let page = doc.get_dictionary(numbers[&1]).unwrap();
        let media_box: Vec<f32> = page
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_float().unwrap())
            .collect();
        assert_eq!(media_box, [0.0, 0.0, pages[0].width, pages[0].height]);
    }

    #[test]
    fn fonts_embed_as_subsets() {
        let (_, doc) = load();
        let fonts: Vec<String> = doc
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .filter(|d| d.get(b"Type").is_ok_and(|t| name(t) == "FontDescriptor"))
            .map(|d| {
                assert!(d.has(b"FontFile2") || d.has(b"FontFile3"), "{d:?}");
                name(d.get(b"FontName").unwrap())
            })
            .collect();
        assert!(!fonts.is_empty());
        // a subset's name is six capitals and a plus before the font's
        assert!(fonts.iter().all(|f| f.as_bytes()[6] == b'+'), "{fonts:?}");
        assert!(fonts.iter().any(|f| f.contains("NewCMMath")), "{fonts:?}");
    }

    #[test]
    fn text_can_be_copied_out() {
        let (pages, doc) = load();
        let all: Vec<u32> = (1..=pages.len() as u32).collect();
        let text = doc.extract_text(&all).unwrap();
        assert!(text.contains("Introduction"), "{text}");
    }

    #[test]
    fn the_figure_is_an_image_object() {
        let (_, doc) = load();
        let image = doc.objects.values().any(|o| {
            o.as_stream()
                .is_ok_and(|s| s.dict.get(b"Subtype").is_ok_and(|t| name(t) == "Image"))
        });
        assert!(image);
    }

    #[test]
    fn a_missing_image_is_an_error() {
        let (pages, fonts, _) = paper();
        let error = pdf(&pages, &fonts, &HashMap::new()).unwrap_err();
        assert!(error.contains("gradient.png"), "{error}");
    }

    #[test]
    fn a_raster_has_the_page_size_in_pixels_and_ink() {
        let (pages, fonts, images) = paper();
        let r = raster(&pages[0], &fonts, &images, 1.5);
        assert_eq!(r.width, (pages[0].width * 1.5).ceil() as u32);
        assert_eq!(r.height, (pages[0].height * 1.5).ceil() as u32);
        assert_eq!(r.rgba.len(), (r.width * r.height * 4) as usize);
        assert!(r.rgba.chunks(4).any(|p| p[0] < 128));
        assert!(r.rgba.chunks(4).any(|p| p == [255, 255, 255, 255]));
        assert!(!r.encode_png().unwrap().is_empty());
    }
}
