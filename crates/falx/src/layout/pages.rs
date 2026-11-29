//! Cutting the vertical list into pages.

use crate::layout::{Entry, Float, Mark, Page};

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
}

// LaTeX's \lineskip, the gap between lines too tall for the
// baselineskip, and \intextsep and \textfloatsep for 10pt
pub const LINE_SKIP: f32 = 1.0;
const IN_TEXT_SEP: f32 = 12.0;
const TEXT_FLOAT_SEP: f32 = 20.0;

/// Cut `entries` into pages. A page breaks before the first line that
/// does not fit, or earlier when `Keep` ties that line to the ones
/// before it. A float goes where it is if its placement allows `h` and
/// it fits there, then at the foot of the page if it allows `b` and
/// fits, and otherwise at the top of the next page. A float that allows
/// `t` or `p` goes where it is while the page holds no text. A float
/// with no placement is `ht`.
pub fn cut(entries: Vec<Entry>, frame: Frame) -> Vec<Page> {
    let mut pages = Vec::new();
    let mut pending: Vec<Float> = Vec::new();
    let mut i = 0;
    while i < entries.len() || !pending.is_empty() {
        let mut page = Page {
            width: frame.width,
            height: frame.height,
            marks: Vec::new(),
        };
        let place = |page: &mut Page, marks: &[Mark], y: f32| {
            page.marks.extend(
                marks
                    .iter()
                    .cloned()
                    .map(|m| m.shifted(frame.left, frame.top + y)),
            );
        };

        // the floats left over from the page before go first
        let mut top = 0.0;
        let mut waiting = std::mem::take(&mut pending).into_iter();
        for float in waiting.by_ref() {
            if top > 0.0 && top + float.height > frame.text_height {
                pending.push(float);
                break;
            }
            place(&mut page, &float.marks, top);
            top += float.height + TEXT_FLOAT_SEP;
        }
        pending.extend(waiting);

        // the last baseline and the depth below it
        let mut last: Option<(f32, f32)> = None;
        let mut skip = 0.0;
        let mut keep = false;
        // the floats at the foot of the page, and the height left above
        // them for text
        let mut bottom: Vec<Float> = Vec::new();
        let mut room = frame.text_height;
        // the last place a break is allowed: the entry, and how many
        // marks, pending floats and floats at the foot the page had there
        let mut allowed: Option<(usize, usize, usize, usize)> = None;
        let mut j = i;
        loop {
            let Some(entry) = entries.get(j) else {
                i = j;
                break;
            };
            match entry {
                Entry::Skip(s) => {
                    if last.is_some() {
                        skip += s;
                    }
                }
                Entry::Keep => keep = true,
                Entry::NewPage => {
                    if last.is_some() || top > 0.0 {
                        i = j + 1;
                        break;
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
                        allowed = Some((j, page.marks.len(), pending.len(), bottom.len()));
                    }
                    keep = false;
                    // floats at the top of the page count as content, so
                    // a page they fill sends the line on to the next one
                    if (last.is_some() || top > 0.0) && baseline > room {
                        let (at, marks, floats, foot) =
                            allowed.unwrap_or((j, page.marks.len(), pending.len(), bottom.len()));
                        page.marks.truncate(marks);
                        pending.truncate(floats);
                        bottom.truncate(foot);
                        i = at;
                        break;
                    }
                    place(&mut page, &line.marks, baseline);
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
                    // a float may go before the floats that wait for
                    // the next page only if none waits
                    let free = pending.is_empty();
                    // with no text on the page yet, here is the top
                    let now = here || (top_ok && last.is_none());
                    if free && now && end + sep + float.height <= room {
                        place(&mut page, &float.marks, end + sep);
                        // the float stands in for a line with no depth
                        // and the separation below it
                        last = Some((end + sep + float.height, 0.0));
                        skip = IN_TEXT_SEP - LINE_SKIP;
                    } else if free && foot && end + float.height + TEXT_FLOAT_SEP <= room {
                        room -= float.height + TEXT_FLOAT_SEP;
                        bottom.push(float.clone());
                    } else {
                        pending.push(float.clone());
                    }
                }
            }
            j += 1;
        }
        let mut y = room + TEXT_FLOAT_SEP;
        for float in &bottom {
            place(&mut page, &float.marks, y);
            y += float.height + TEXT_FLOAT_SEP;
        }
        pages.push(page);
    }
    pages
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
