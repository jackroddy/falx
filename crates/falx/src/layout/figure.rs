//! Figures: panels set into rows, with the subcaptions under them.

use crate::colour::Colour;
use crate::doc::{Image as Figure, Inline, Panel, PanelKind, Spacing, VAlign};
use crate::lang::Error;
use crate::layout::pages::LINE_SKIP;
use crate::layout::paragraph::Align;
use crate::layout::{
    Entry, Float, Kind, Line, Mark, Setter, Warning, Widths, baseline_skip, extent,
};

/// A panel set at its own size: marks from its top-left corner.
struct Boxed {
    marks: Vec<Mark>,
    width: f32,
    height: f32,
    align: VAlign,
}

/// A panel on a line, and the space before it. `fill` is true for an
/// `\hfill`, which takes what the line has left.
struct Placed {
    gap: f32,
    fill: bool,
    boxed: Boxed,
}

impl Setter<'_> {
    /// Set the rows of panels and the caption of a figure whose text is
    /// `width` wide.
    pub(super) fn figure(
        &mut self,
        number: &str,
        rows: &[Vec<Panel>],
        caption: Option<&[Inline]>,
        width: f32,
        size: f32,
    ) -> Result<Float, Error> {
        let mut marks = Vec::new();
        let mut y = 0.0;
        let mut first = true;
        for row in rows {
            let mut line: Vec<Placed> = Vec::new();
            let mut used = 0.0;
            for (i, panel) in row.iter().enumerate() {
                let boxed = self.set_panel(panel, width, size)?;
                // the space before the first panel of a row is a
                // leading `\hfill` or length, not an interword space
                let leading = i == 0 && panel.gap == Spacing::Space;
                let (gap, fill) = match leading {
                    true => (0.0, false),
                    false => gap_width(panel.gap, self.widths.at_line(width), size),
                };
                if !line.is_empty() && used + gap + boxed.width > width + 0.01 {
                    y += set_line(&mut line, width, size, first, y, &mut marks);
                    first = false;
                    used = 0.0;
                }
                // a line that wraps drops the space where it broke
                let (gap, fill) = if line.is_empty() && i > 0 {
                    (0.0, false)
                } else {
                    (gap, fill)
                };
                used += gap + boxed.width;
                line.push(Placed { gap, fill, boxed });
            }
            y += set_line(&mut line, width, size, first, y, &mut marks);
            first = false;
        }
        if let Some(caption) = caption {
            let (below, height) =
                self.caption(&format!("Figure {number}:"), caption, width, size)?;
            marks.extend(below.into_iter().map(|m| m.shifted(0.0, y)));
            y += height;
        }
        Ok(Float { height: y, marks })
    }

    /// Set a panel's content, and the subcaption under a subfigure's.
    /// `line` is the width of the line the panel stands in.
    fn set_panel(&mut self, panel: &Panel, line: f32, size: f32) -> Result<Boxed, Error> {
        let named = panel.width.map(|w| self.widths.at_line(line).resolve(w));
        let inner = named.unwrap_or(line);
        let align = if panel.centered {
            Align::Center
        } else {
            Align::Justify
        };
        let outer_entries = std::mem::take(&mut self.entries);
        let outer_align = std::mem::replace(&mut self.align, align);
        let set = self.blocks(&panel.content, 0.0, inner, size);
        let entries = std::mem::replace(&mut self.entries, outer_entries);
        self.align = outer_align;
        set?;
        let (mut marks, mut height) = stack(entries);
        if let (PanelKind::Subfigure(letter), Some(caption)) = (panel.kind, &panel.caption) {
            let (below, below_height) =
                self.caption(&format!("({letter})"), caption, inner, size)?;
            marks.extend(below.into_iter().map(|m| m.shifted(0.0, height)));
            height += below_height;
        }
        let width = named.unwrap_or_else(|| extent(&marks));
        Ok(Boxed {
            marks,
            width,
            height,
            align: panel.align,
        })
    }

    /// Set an image on a line of `width`, centred when `centred`. An
    /// image wider than the line overflows on the right and warns.
    pub(super) fn image_line(
        &mut self,
        figure: &Figure,
        width: f32,
        centred: bool,
    ) -> Result<Line, Error> {
        let Some(image) = self.images.get(&figure.path) else {
            return Err(Error::new(
                format!("falx cannot read the image `{}`", figure.path),
                figure.span.clone(),
            ));
        };
        let w = figure
            .width
            .map_or(image.width, |w| self.widths.at_line(width).resolve(w));
        let h = w * image.height / image.width;
        if w > width + 0.5 {
            self.warnings.push(Warning {
                message: format!("this image is {w:.1}pt wide and runs past the {width:.1}pt line"),
                span: figure.span.clone(),
            });
        }
        let x = if centred {
            (width - w).max(0.0) / 2.0
        } else {
            0.0
        };
        let mark = Mark {
            x,
            y: -h,
            source: figure.span.clone(),
            colour: Colour::BLACK,
            kind: Kind::Image {
                width: w,
                height: h,
                path: figure.path.clone(),
            },
        };
        Ok(Line {
            height: h,
            depth: 0.0,
            marks: vec![mark],
        })
    }
}

/// The width of a gap, and whether it is an `\hfill`.
fn gap_width(gap: Spacing, widths: Widths, size: f32) -> (f32, bool) {
    match gap {
        // the interword space of the roman fonts is a third of an em
        Spacing::Space => (size / 3.0, false),
        Spacing::Fill => (0.0, true),
        Spacing::Em(ems) => (ems * size, false),
        Spacing::Width(width) => (widths.resolve(width), false),
    }
}

/// Place the panels of a line, draining them, and return the height the
/// line adds below `y`, with the space above it. Panels with an
/// `\hfill` between them spread over the line; others are centred.
fn set_line(
    line: &mut Vec<Placed>,
    width: f32,
    size: f32,
    first: bool,
    y: f32,
    marks: &mut Vec<Mark>,
) -> f32 {
    if line.is_empty() {
        return 0.0;
    }
    let total: f32 = line.iter().map(|p| p.gap + p.boxed.width).sum();
    let fills = line.iter().filter(|p| p.fill).count();
    let slack = (width - total).max(0.0);
    let (mut x, fill) = if fills > 0 {
        (0.0, slack / fills as f32)
    } else {
        (slack / 2.0, 0.0)
    };
    let tallest = line.iter().map(|p| p.boxed.height).fold(0.0, f32::max);
    // LaTeX's baselineskip, or a lineskip when the line is too tall for it
    let above = if first {
        0.0
    } else {
        (baseline_skip(size) - tallest).max(LINE_SKIP)
    };
    for placed in line.drain(..) {
        let boxed = placed.boxed;
        x += placed.gap + if placed.fill { fill } else { 0.0 };
        let dy = match boxed.align {
            VAlign::Top => 0.0,
            VAlign::Center => (tallest - boxed.height) / 2.0,
            VAlign::Bottom => tallest - boxed.height,
        };
        marks.extend(
            boxed
                .marks
                .into_iter()
                .map(|m| m.shifted(x, y + above + dy)),
        );
        x += boxed.width;
    }
    above + tallest
}

/// Stack lines as a page does, from the top of the first. Returns the
/// marks and the height.
pub(super) fn stack(entries: Vec<Entry>) -> (Vec<Mark>, f32) {
    let mut marks = Vec::new();
    // the last baseline, and the depth below it
    let mut last: Option<(f32, f32)> = None;
    let mut skip = 0.0;
    for entry in entries {
        match entry {
            Entry::Skip(s) => {
                if last.is_some() {
                    skip += s;
                }
            }
            Entry::Line(line, baseline_skip) => {
                let baseline = match last {
                    None => line.height,
                    Some((b, d)) if baseline_skip - d - line.height >= 0.0 => {
                        b + skip + baseline_skip
                    }
                    Some((b, d)) => b + skip + d + LINE_SKIP + line.height,
                };
                marks.extend(line.marks.into_iter().map(|m| m.shifted(0.0, baseline)));
                last = Some((baseline, line.depth));
                skip = 0.0;
            }
            Entry::Keep
            | Entry::Float(..)
            | Entry::Wide(_)
            | Entry::EndColumn
            | Entry::EndPage
            | Entry::Columns(_)
            | Entry::Multicols(_) => {}
        }
    }
    (marks, last.map_or(0.0, |(b, d)| b + d))
}
