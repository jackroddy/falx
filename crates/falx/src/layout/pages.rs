//! Cutting the vertical list into pages.

use crate::layout::{COLUMN_GAP, Entry, Float, Mark, Page};

/// Where the text block sits on the paper.
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub top: f32,
    pub text_height: f32,
    /// The distance from the top of the text block to the first
    /// baseline, at least.
    pub top_skip: f32,
    /// The number of columns on the first page, 1 or 2.
    pub columns: u8,
    pub text_width: f32,
}

// LaTeX's \lineskip, the gap between lines too tall for the
// baselineskip, and \intextsep and \textfloatsep for 10pt
pub const LINE_SKIP: f32 = 1.0;
const IN_TEXT_SEP: f32 = 12.0;
const TEXT_FLOAT_SEP: f32 = 20.0;

/// The floats that wait for the next column, and the spanning floats
/// that wait for the next page, each in order.
#[derive(Default)]
struct Waiting {
    column: Vec<Float>,
    wide: Vec<Float>,
}

/// Cut `entries` into pages. Each page fills its columns from left to
/// right, below the spanning floats at its top. A spanning float goes
/// at the top of the page where it stands if nothing is set there yet,
/// and at the top of the next page otherwise. `Entry::Columns` ends the
/// page, and the floats that wait go on pages of their own before the
/// column count changes.
pub fn cut(entries: Vec<Entry>, frame: Frame) -> Vec<Page> {
    let mut pages = Vec::new();
    let mut waiting = Waiting::default();
    let mut columns = frame.columns;
    let mut i = 0;
    while i < entries.len() || !waiting.column.is_empty() || !waiting.wide.is_empty() {
        if waiting.column.is_empty()
            && waiting.wide.is_empty()
            && let Some(Entry::Columns(n)) = entries.get(i)
        {
            columns = *n;
            i += 1;
            continue;
        }
        let mut page = Page {
            width: frame.width,
            height: frame.height,
            marks: Vec::new(),
        };
        let mut wide = std::mem::take(&mut waiting.wide);
        while waiting.column.is_empty()
            && let Some(Entry::Wide(float)) = entries.get(i)
        {
            wide.push(float.clone());
            i += 1;
        }
        let mut top = 0.0;
        let mut wide = wide.into_iter();
        for float in wide.by_ref() {
            if top > 0.0 && top + float.height > frame.text_height {
                waiting.wide.push(float);
                break;
            }
            place(&mut page, &frame, &float.marks, 0.0, top);
            top += float.height + TEXT_FLOAT_SEP;
        }
        waiting.wide.extend(wide);
        let step = (frame.text_width + COLUMN_GAP) / f32::from(columns);
        for column in 0..columns {
            let x = f32::from(column) * step;
            let ended;
            (i, ended) = fill(&entries, i, &frame, x, top, &mut waiting, &mut page);
            if ended {
                break;
            }
        }
        pages.push(page);
    }
    pages
}

fn place(page: &mut Page, frame: &Frame, marks: &[Mark], x: f32, y: f32) {
    page.marks.extend(
        marks
            .iter()
            .cloned()
            .map(|m| m.shifted(frame.left + x, frame.top + y)),
    );
}

/// Fill the column at `x`, below `top`, from entry `i`, and return the
/// first entry it did not take, and whether it ended the page. A column
/// breaks before the first line that does not fit, or earlier when
/// `Keep` ties that line to the ones before it. A float goes where it is if its placement allows `h` and
/// it fits there, then at the foot of the column if it allows `b` and
/// fits, and otherwise at the top of the next column. A float that
/// allows `t` or `p` goes where it is while the column holds no text. A
/// float with no placement is `ht`.
fn fill(
    entries: &[Entry],
    i: usize,
    frame: &Frame,
    x: f32,
    mut top: f32,
    waiting: &mut Waiting,
    page: &mut Page,
) -> (usize, bool) {
    // the floats left over from the column before go first
    let mut pending = Vec::new();
    let mut left_over = std::mem::take(&mut waiting.column).into_iter();
    for float in left_over.by_ref() {
        if top > 0.0 && top + float.height > frame.text_height {
            pending.push(float);
            break;
        }
        place(page, frame, &float.marks, x, top);
        top += float.height + TEXT_FLOAT_SEP;
    }
    pending.extend(left_over);

    // the last baseline and the depth below it
    let mut last: Option<(f32, f32)> = None;
    let mut skip = 0.0;
    let mut keep = false;
    // the floats at the foot of the column, and the height left above
    // them for text
    let mut bottom: Vec<Float> = Vec::new();
    let mut room = frame.text_height;
    // the last place a break is allowed: the entry, and how many marks,
    // pending floats, floats at the foot and spanning floats there were
    let mut allowed: Option<(usize, [usize; 4])> = None;
    let counts = |page: &Page, pending: &[Float], bottom: &[Float], wide: &[Float]| {
        [page.marks.len(), pending.len(), bottom.len(), wide.len()]
    };
    let mut j = i;
    let mut ended = false;
    let next = loop {
        let Some(entry) = entries.get(j) else {
            break j;
        };
        match entry {
            Entry::Skip(s) => {
                if last.is_some() {
                    skip += s;
                }
            }
            Entry::Keep => keep = true,
            // left for `cut`, which changes the count once no float
            // waits, and the floats that wait fill the columns left
            // on this page first
            Entry::Columns(_) => {
                ended = pending.is_empty();
                break j;
            }
            Entry::EndColumn | Entry::EndPage => {
                if last.is_some() || top > 0.0 {
                    ended = matches!(entry, Entry::EndPage);
                    break j + 1;
                }
            }
            Entry::Line(line, baseline_skip) => {
                let baseline = match last {
                    None => top + frame.top_skip.max(line.height),
                    Some((b, d)) => {
                        let gap = baseline_skip - d - line.height;
                        b + skip
                            + if gap >= 0.0 {
                                *baseline_skip
                            } else {
                                d + LINE_SKIP + line.height
                            }
                    }
                };
                if last.is_some() && !keep {
                    allowed = Some((j, counts(page, &pending, &bottom, &waiting.wide)));
                }
                keep = false;
                // floats at the top of the column count as content, so
                // a column they fill sends the line on to the next one
                if (last.is_some() || top > 0.0) && baseline > room {
                    let (at, [marks, floats, foot, wide]) =
                        allowed.unwrap_or((j, counts(page, &pending, &bottom, &waiting.wide)));
                    page.marks.truncate(marks);
                    pending.truncate(floats);
                    bottom.truncate(foot);
                    waiting.wide.truncate(wide);
                    break at;
                }
                place(page, frame, &line.marks, x, baseline);
                last = Some((baseline, line.depth));
                skip = 0.0;
            }
            Entry::Float(float, placement) => {
                let (here, top_ok, foot) = match placement {
                    Some(p) if p.here || p.top || p.bottom || p.page => {
                        (p.here, p.top || p.page, p.bottom)
                    }
                    _ => (true, true, false),
                };
                let end = last.map_or(top, |(b, d)| b + d);
                let sep = if last.is_some() { IN_TEXT_SEP } else { 0.0 };
                // a float may go before the floats that wait for the
                // next column only if none waits
                let free = pending.is_empty();
                // with no text in the column yet, here is the top
                let now = here || (top_ok && last.is_none());
                if free && now && end + sep + float.height <= room {
                    place(page, frame, &float.marks, x, end + sep);
                    // the float stands in for a line with no depth and
                    // the separation below it
                    last = Some((end + sep + float.height, 0.0));
                    skip = IN_TEXT_SEP - LINE_SKIP;
                } else if free && foot && end + float.height + TEXT_FLOAT_SEP <= room {
                    room -= float.height + TEXT_FLOAT_SEP;
                    bottom.push(float.clone());
                } else {
                    pending.push(float.clone());
                }
            }
            Entry::Wide(float) => waiting.wide.push(float.clone()),
        }
        j += 1;
    };
    let mut y = room + TEXT_FLOAT_SEP;
    for float in &bottom {
        place(page, frame, &float.marks, x, y);
        y += float.height + TEXT_FLOAT_SEP;
    }
    waiting.column = pending;
    (next, ended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Kind, Line};

    fn rule() -> Mark {
        Mark {
            x: 0.0,
            y: 0.0,
            source: 0..0,
            colour: Default::default(),
            kind: Kind::Rule {
                width: 1.0,
                height: 1.0,
            },
        }
    }

    #[test]
    fn a_page_full_of_floats_sends_text_to_the_next_page() {
        let frame = Frame {
            width: 612.0,
            height: 792.0,
            left: 0.0,
            top: 0.0,
            text_height: 550.0,
            top_skip: 10.0,
            columns: 1,
            text_width: 345.0,
        };
        let line = || {
            Entry::Line(
                Line {
                    height: 7.0,
                    depth: 3.0,
                    marks: vec![rule()],
                },
                12.0,
            )
        };
        // one line, then a float too tall to follow it, then enough
        // lines to fill the first page and spill onto the next, where
        // the float waits at the top and fills that page
        let mut entries = vec![line()];
        entries.push(Entry::Float(
            Float {
                height: 540.0,
                marks: vec![rule()],
            },
            None,
        ));
        entries.extend((0..60).map(|_| line()));
        let text_height = frame.text_height;
        let pages = cut(entries, frame);
        for page in &pages {
            for mark in &page.marks {
                assert!(mark.y <= text_height, "a mark at {} overflows", mark.y);
            }
        }
        assert!(pages.len() >= 3);
    }
}
