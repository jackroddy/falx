//! Drawing pages: to a PDF for the file, or to pixels for the viewer.

mod pdf;
mod raster;

pub use pdf::pdf;
pub use raster::{Raster, raster};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::colour::{Colour, Palette};
    use crate::fonts::Fonts;
    use crate::image::Image;
    use crate::layout::{self, Kind, Page};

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

    /// A page holding one figure of the first page of `falx-page.pdf`.
    fn pdf_figure() -> (Vec<Page>, Fonts, HashMap<String, Image>) {
        let source = "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
                      \\begin{figure}\\includegraphics[width=4cm]{p.pdf}\\end{figure}\n\
                      \\end{document}\n";
        let document = crate::doc::build(source, "today").unwrap();
        let fonts = Fonts::embedded();
        let data = include_bytes!("../../../../examples/falx-page.pdf").to_vec();
        let images = HashMap::from([("p.pdf".to_string(), Image::new(data).unwrap())]);
        let pages = layout::layout(&document, &fonts, &images).unwrap();
        (pages, fonts, images)
    }

    #[test]
    fn a_pdf_figure_is_a_form_on_its_page() {
        let (pages, fonts, images) = pdf_figure();
        let bytes = pdf(&pages, &fonts, &images).unwrap();
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
        let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
        let resources = doc.get_dict_in_dict(page, b"Resources").unwrap();
        let xobjects = doc.get_dict_in_dict(resources, b"XObject").unwrap();
        let form = xobjects.iter().any(|(_, object)| {
            let id = object.as_reference().unwrap();
            let stream = doc.get_object(id).unwrap().as_stream().unwrap();
            stream.dict.get(b"Subtype").is_ok_and(|t| name(t) == "Form")
        });
        assert!(form, "{xobjects:?}");
    }

    #[test]
    fn a_raster_draws_a_pdf_figure_as_a_grey_box() {
        let (pages, fonts, images) = pdf_figure();
        let r = raster(&pages[0], &fonts, &images, Palette::default(), 1.0);
        let grey = r
            .rgba
            .chunks(4)
            .filter(|p| p == &[0xd0, 0xd0, 0xd0, 255])
            .count();

        // 4cm wide at the page's 612 by 792, a pixel to the point
        let (width, height) = (4.0 * 72.0 / 2.54, 4.0 * 72.0 / 2.54 * 792.0 / 612.0);
        assert!(grey as f32 > 0.9 * width * height, "{grey}");
    }

    #[test]
    fn a_missing_image_is_an_error() {
        let (pages, fonts, _) = paper();
        let error = pdf(&pages, &fonts, &HashMap::new()).unwrap_err();
        assert!(error.contains("gradient.png"), "{error}");
    }

    /// A page with red text, text in the ink, and a blue fraction.
    fn coloured_page() -> (Vec<Page>, Fonts) {
        let source = "\\documentclass{article}\n\\usepackage{xcolor}\n\\begin{document}\n\
                      \\textcolor{red}{Red words} inked words \
                      \\textcolor{blue}{$\\frac{a}{b}$}\n\\end{document}\n";
        let document = crate::doc::build(source, "today").unwrap();
        let fonts = Fonts::embedded();
        let pages = layout::layout(&document, &fonts, &HashMap::new()).unwrap();
        (pages, fonts)
    }

    #[test]
    fn marks_carry_the_colour_of_their_text_and_math() {
        let (pages, _) = coloured_page();
        let colour_of = |want: fn(&Kind) -> bool, colour: Option<Colour>| {
            pages[0]
                .marks
                .iter()
                .any(|m| want(&m.kind) && m.colour == colour)
        };
        let glyphs = |k: &Kind| matches!(k, Kind::Glyphs { .. });
        let rule = |k: &Kind| matches!(k, Kind::Rule { .. });
        assert!(colour_of(glyphs, Some(Colour::new(255, 0, 0))));
        assert!(colour_of(glyphs, None));
        assert!(!colour_of(glyphs, Some(Colour::BLACK)));
        assert!(colour_of(glyphs, Some(Colour::new(0, 0, 255))));
        assert!(
            colour_of(rule, Some(Colour::new(0, 0, 255))),
            "the fraction bar"
        );
    }

    #[test]
    fn a_raster_fills_the_paper_and_draws_the_ink_of_its_palette() {
        let (pages, fonts) = coloured_page();
        let palette = Palette {
            paper: Colour::new(30, 30, 46),
            ink: Colour::new(205, 214, 244),
        };
        let r = raster(&pages[0], &fonts, &HashMap::new(), palette, 4.0);
        let count = |want: &[u8]| r.rgba.chunks(4).filter(|p| *p == want).count();
        assert_eq!(&r.rgba[..4], [30, 30, 46, 255]);
        assert!(count(&[30, 30, 46, 255]) > r.rgba.len() / 8);
        assert!(count(&[205, 214, 244, 255]) > 20);
        assert!(count(&[255, 0, 0, 255]) > 20);
        assert_eq!(count(&[255, 255, 255, 255]), 0);
    }

    #[test]
    fn a_raster_draws_each_mark_in_its_colour() {
        let (pages, fonts) = coloured_page();
        let r = raster(&pages[0], &fonts, &HashMap::new(), Palette::default(), 4.0);
        let count = |want: fn(&[u8]) -> bool| r.rgba.chunks(4).filter(|p| want(p)).count();
        assert!(count(|p| p[0] > 200 && p[1] < 60 && p[2] < 60) > 20);
        assert!(count(|p| p[2] > 200 && p[0] < 60 && p[1] < 60) > 20);
        assert!(count(|p| p[0] < 60 && p[1] < 60 && p[2] < 60) > 20);
    }

    #[test]
    fn a_pdf_fills_each_mark_in_its_colour() {
        let (pages, fonts) = coloured_page();
        let bytes = pdf(&pages, &fonts, &HashMap::new()).unwrap();
        let doc = lopdf::Document::load_mem(&bytes).unwrap();
        let page = *doc.get_pages().get(&1).unwrap();
        let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();
        for fill in ["1 0 0 rg", "0 0 1 rg", "0 0 0 rg"] {
            assert!(content.contains(fill), "no `{fill}` in\n{content}");
        }
    }

    #[test]
    fn a_raster_has_the_page_size_in_pixels_and_ink() {
        let (pages, fonts, images) = paper();
        let r = raster(&pages[0], &fonts, &images, Palette::default(), 1.5);
        assert_eq!(r.width, (pages[0].width * 1.5).ceil() as u32);
        assert_eq!(r.height, (pages[0].height * 1.5).ceil() as u32);
        assert_eq!(r.rgba.len(), (r.width * r.height * 4) as usize);
        assert!(r.rgba.chunks(4).any(|p| p[0] < 128));
        assert!(r.rgba.chunks(4).any(|p| p == [255, 255, 255, 255]));
        assert!(!r.encode_png().unwrap().is_empty());
    }
}
