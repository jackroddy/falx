use ttf_parser::GlyphId;
use ttf_parser::math::MathValue;

use super::Error;
use super::font::{MathFont, Variant};
use super::parse::{self, Atom, Class, Noad, Nucleus, Style};
use crate::fonts::{Face, Fonts};
use crate::text::{self, Glyph};

/// A formula set into glyphs and rules, and the box around it. Glyphs and
/// rules are placed in points from the left end of the baseline, down
/// positive.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MathBox {
    pub width: f32,
    /// The height above the baseline.
    pub height: f32,
    /// The depth below the baseline, positive.
    pub depth: f32,
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
    /// The characters the glyphs set, which their `text` ranges index.
    pub text: String,
    /// The italic correction of its last glyph, which a superscript
    /// after it moves right by.
    italic: f32,
}

/// A filled rectangle, such as the bar of a fraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    /// The top-left corner.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl MathBox {
    fn kern(width: f32) -> MathBox {
        MathBox {
            width,
            ..MathBox::default()
        }
    }

    /// Draw `other` with its origin at `x`, `y` in this box. The box
    /// keeps its size.
    fn put(&mut self, other: MathBox, x: f32, y: f32) {
        let shift = self.text.len();
        self.text.push_str(&other.text);
        self.glyphs.extend(other.glyphs.into_iter().map(|g| Glyph {
            x: g.x + x,
            y: g.y + y,
            text: g.text.start + shift..g.text.end + shift,
            ..g
        }));
        self.rules.extend(other.rules.into_iter().map(|r| Rule {
            x: r.x + x,
            y: r.y + y,
            ..r
        }));
    }

    /// This box moved down by `shift`, which a negative shift moves up.
    fn lowered(mut self, shift: f32) -> MathBox {
        for g in &mut self.glyphs {
            g.y += shift;
        }
        for r in &mut self.rules {
            r.y += shift;
        }
        self.height -= shift;
        self.depth += shift;
        self
    }
}

/// `formula`, LaTeX math, set at `size` points to the em of the math font of
/// `fonts`, in display style when `display` and in text style otherwise.
pub fn layout(fonts: &Fonts, formula: &str, display: bool, size: f32) -> Result<MathBox, Error> {
    let list = parse::parse(formula)?;
    let mode = Mode {
        style: if display { Style::Display } else { Style::Text },
        cramped: false,
    };
    Ok(Setter {
        fonts,
        font: fonts.math(),
        size,
    }
    .list(&list, mode))
}

/// The top and bottom of the ink of glyph `id` in font units, up positive.
fn ink(face: &rustybuzz::Face, id: GlyphId) -> (f32, f32) {
    face.glyph_bounding_box(id)
        .map_or((0.0, 0.0), |b| (b.y_max as f32, b.y_min as f32))
}

/// A style, and whether it is cramped: a cramped style raises
/// superscripts less, as under a fraction bar or a radical.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    style: Style,
    cramped: bool,
}

impl Mode {
    fn display(self) -> bool {
        self.style == Style::Display
    }

    fn sup(self) -> Mode {
        let style = match self.style {
            Style::Display | Style::Text => Style::Script,
            Style::Script | Style::ScriptScript => Style::ScriptScript,
        };
        Mode { style, ..self }
    }

    fn sub(self) -> Mode {
        Mode {
            cramped: true,
            ..self.sup()
        }
    }

    fn num(self) -> Mode {
        let style = match self.style {
            Style::Display => Style::Text,
            Style::Text => Style::Script,
            Style::Script | Style::ScriptScript => Style::ScriptScript,
        };
        Mode { style, ..self }
    }

    fn den(self) -> Mode {
        Mode {
            cramped: true,
            ..self.num()
        }
    }

    fn cramp(self) -> Mode {
        Mode {
            cramped: true,
            ..self
        }
    }
}

struct Setter<'f> {
    fonts: &'f Fonts,
    font: &'f MathFont,
    /// Points to the em in text style.
    size: f32,
}

/// TeX's `\nulldelimiterspace`, 1.2pt at 10pt, in ems of text style: the
/// space either side of a fraction, and the width of a `.` delimiter.
const NULL_DELIMITER: f32 = 0.12;

/// The space between atoms of each pair of classes, by the class on the
/// left and then the class on the right, from *The TeXbook*, chapter 18,
/// with the classes in the order of [`Class`]. 1, 2 and 3 are thin,
/// medium and thick spaces, and a negative number is that space in
/// display and text style and none in script styles. A pair TeX never
/// meets, such as two Bin atoms in a row, is 0.
const SPACING: [[i8; 8]; 8] = [
    [0, 1, -2, -3, 0, 0, 0, -1],
    [1, 1, 0, -3, 0, 0, 0, -1],
    [-2, -2, 0, 0, -2, 0, 0, -2],
    [-3, -3, 0, 0, -3, 0, 0, -3],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 1, -2, -3, 0, 0, 0, -1],
    [-1, -1, 0, -1, -1, -1, -1, -1],
    [-1, 1, -2, -3, -1, 0, -1, -1],
];

/// The space between an atom of class `left` and one of class `right`,
/// in mu.
fn spacing(left: Class, right: Class, mode: Mode) -> f32 {
    let entry = SPACING[left as usize][right as usize];
    let script = matches!(mode.style, Style::Script | Style::ScriptScript);
    match (entry.abs(), entry < 0 && script) {
        (_, true) | (0, _) => 0.0,
        (1, _) => 3.0,
        (2, _) => 4.0,
        _ => 5.0,
    }
}

impl Setter<'_> {
    /// Points to the em in `mode`.
    fn em(&self, mode: Mode) -> f32 {
        let k = self.font.constants();
        let percent = match mode.style {
            Style::Display | Style::Text => 100,
            Style::Script => k.script_percent_scale_down(),
            Style::ScriptScript => k.script_script_percent_scale_down(),
        };
        self.size * percent as f32 / 100.0
    }

    /// `units` of the font, in points in `mode`.
    fn px(&self, mode: Mode, units: f32) -> f32 {
        units * self.em(mode) / self.font.units_per_em()
    }

    fn value(&self, mode: Mode, v: MathValue) -> f32 {
        self.px(mode, v.value as f32)
    }

    fn axis(&self, mode: Mode) -> f32 {
        self.value(mode, self.font.constants().axis_height())
    }

    /// `list` set in `mode`, its atoms spaced by their classes, as TeX's
    /// rules 5, 6 and 20 do.
    fn list(&self, list: &[Noad], mut mode: Mode) -> MathBox {
        let mut items: Vec<(Option<Class>, MathBox, Mode)> = Vec::new();
        for noad in list {
            match noad {
                Noad::Style(style) => mode.style = *style,
                Noad::Space(mu) => {
                    items.push((None, MathBox::kern(mu * self.em(mode) / 18.0), mode))
                }
                Noad::Atom(atom) => items.push((Some(atom.class), self.atom(atom, mode), mode)),
            }
        }

        // a Bin with no operand on its left, or none on its right, is
        // an Ord, as the minus in `-x` or `(-)`
        let mut prev: Option<usize> = None;
        for i in 0..items.len() {
            let Some(class) = items[i].0 else {
                continue;
            };
            let before = prev.and_then(|p| items[p].0);
            if class == Class::Bin
                && before.is_none_or(|b| {
                    matches!(
                        b,
                        Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct
                    )
                })
            {
                items[i].0 = Some(Class::Ord);
            }
            if matches!(class, Class::Rel | Class::Close | Class::Punct)
                && before == Some(Class::Bin)
            {
                items[prev.unwrap()].0 = Some(Class::Ord);
            }
            prev = Some(i);
        }
        if let Some(p) = prev
            && items[p].0 == Some(Class::Bin)
        {
            items[p].0 = Some(Class::Ord);
        }

        let mut out = MathBox::default();
        let mut before: Option<Class> = None;
        for (class, b, mode) in items {
            if let Some(class) = class {
                if let Some(left) = before {
                    out.width += spacing(left, class, mode) * self.em(mode) / 18.0;
                }
                before = Some(class);
            }
            out.height = out.height.max(b.height);
            out.depth = out.depth.max(b.depth);
            out.italic = b.italic;
            let x = out.width;
            out.width += b.width;
            out.put(b, x, 0.0);
        }
        out
    }

    fn atom(&self, atom: &Atom, mode: Mode) -> MathBox {
        let base = self.nucleus(&atom.nucleus, mode);
        if atom.sup.is_none() && atom.sub.is_none() {
            return base;
        }
        let sup = atom.sup.as_ref().map(|l| self.list(l, mode.sup()));
        let sub = atom.sub.as_ref().map(|l| self.list(l, mode.sub()));
        if atom.class == Class::Op && atom.limits && mode.display() {
            return self.limits(base, sup, sub, mode);
        }
        let large = matches!(atom.nucleus, Nucleus::LargeOp(_));
        self.scripts(base, sup, sub, large, mode)
    }

    fn nucleus(&self, nucleus: &Nucleus, mode: Mode) -> MathBox {
        match nucleus {
            Nucleus::Empty => MathBox::default(),
            Nucleus::Char(c) => self.glyph(self.font.glyph(*c), self.em(mode), Some(*c)),
            Nucleus::LargeOp(c) => self.large_op(*c, mode),
            Nucleus::Text(text, face) => self.text(text, *face, mode),
            Nucleus::Group(list) => self.list(list, mode),
            Nucleus::Frac(num, den) => self.fraction(num, den, mode),
            Nucleus::Sqrt { index, radicand } => self.radical(index.as_deref(), radicand, mode),
            Nucleus::Fenced { left, body, right } => self.fenced(*left, body, *right, mode),
            Nucleus::Accent { accent, base } => self.accent(*accent, base, mode),
        }
    }

    /// Glyph `id` of the math font at `em` points to the em, in a box from
    /// its advance and its ink above and below the baseline. `c` is the
    /// character it sets, if it sets one.
    fn glyph(&self, id: GlyphId, em: f32, c: Option<char>) -> MathBox {
        let face = self.font.face();
        let scale = em / face.units_per_em() as f32;
        let (top, bottom) = ink(face, id);
        let width = face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale;
        let text: String = c.into_iter().collect();
        MathBox {
            width,
            height: (top * scale).max(0.0),
            depth: (-bottom * scale).max(0.0),
            glyphs: vec![Glyph {
                face: Face::Math,
                id: id.0,
                size: em,
                x: 0.0,
                y: 0.0,
                advance: width,
                text: 0..text.len(),
            }],
            rules: Vec::new(),
            italic: self.font.italic_correction(id) * scale,
            text,
        }
    }

    /// `text` set upright in `face`.
    fn text(&self, text: &str, face: Face, mode: Mode) -> MathBox {
        let em = self.em(mode);
        let shaped = text::shape(self.fonts, face, em, text);
        let face = self.fonts.typeface(face).face();
        let scale = em / face.units_per_em() as f32;
        let (mut height, mut depth) = (0.0f32, 0.0f32);
        for g in &shaped.glyphs {
            let (top, bottom) = ink(face, GlyphId(g.id));
            height = height.max(top * scale);
            depth = depth.max(-bottom * scale);
        }
        MathBox {
            width: shaped.width,
            height,
            depth,
            glyphs: shaped.glyphs,
            rules: Vec::new(),
            text: shaped.text,
            italic: 0.0,
        }
    }

    /// The glyph for `c` at least `height` points from top to bottom, a
    /// larger variant or an assembly of parts, with its baseline at the
    /// bottom of an assembly.
    fn vertical(&self, c: char, height: f32, em: f32) -> MathBox {
        let units = height * self.font.units_per_em() / em;
        let parts = match self.font.vertical(self.font.glyph(c), units) {
            Variant::Glyph(g) => return self.glyph(g, em, Some(c)),
            Variant::Assembly(parts) => parts,
        };
        let scale = em / self.font.units_per_em();
        let mut out = MathBox::default();
        for (g, at) in parts {
            let (top, bottom) = self
                .font
                .face()
                .glyph_bounding_box(g)
                .map_or((0.0, 0.0), |b| (b.y_max as f32, b.y_min as f32));

            // a part's ink starts `at` up from the bottom of the
            // assembly
            let rise = (at - bottom) * scale;
            out.height = out.height.max(rise + top * scale);
            let part = self.glyph(g, em, None);
            out.width = out.width.max(part.width);
            out.put(part, 0.0, -rise);
        }
        out
    }

    /// `b` moved up or down so its middle is on the math axis, as TeX's
    /// rule 13 sets a large operator and rule 19 a delimiter.
    fn on_axis(&self, b: MathBox, mode: Mode) -> MathBox {
        let shift = (b.height - b.depth) / 2.0 - self.axis(mode);
        b.lowered(shift)
    }

    /// A large operator, grown in display style to the font's minimum
    /// height for display operators.
    fn large_op(&self, c: char, mode: Mode) -> MathBox {
        let em = self.em(mode);
        let b = if mode.display() {
            let min = self.font.constants().display_operator_min_height() as f32;
            self.vertical(c, self.px(mode, min), em)
        } else {
            self.glyph(self.font.glyph(c), em, Some(c))
        };
        self.on_axis(b, mode)
    }

    /// Scripts after `base`, as TeX's rule 18 places them, with the
    /// constants of the MATH table.
    fn scripts(
        &self,
        base: MathBox,
        sup: Option<MathBox>,
        sub: Option<MathBox>,
        large: bool,
        mode: Mode,
    ) -> MathBox {
        let k = self.font.constants();
        let v = |value| self.value(mode, value);
        let mut sup_shift = 0.0;
        if let Some(sup) = &sup {
            let up = if mode.cramped {
                v(k.superscript_shift_up_cramped())
            } else {
                v(k.superscript_shift_up())
            };
            sup_shift = up
                .max(base.height - v(k.superscript_baseline_drop_max()))
                .max(v(k.superscript_bottom_min()) + sup.depth);
        }
        let mut sub_shift = 0.0;
        if let Some(sub) = &sub {
            sub_shift = v(k.subscript_shift_down())
                .max(base.depth + v(k.subscript_baseline_drop_min()))
                .max(sub.height - v(k.subscript_top_max()));
        }
        if let (Some(sup), Some(sub)) = (&sup, &sub) {
            let gap = (sup_shift - sup.depth) - (sub.height - sub_shift);
            let min = v(k.sub_superscript_gap_min());
            if gap < min {
                sub_shift += min - gap;
                let lift = v(k.superscript_bottom_max_with_subscript()) - (sup_shift - sup.depth);
                if lift > 0.0 {
                    sup_shift += lift;
                    sub_shift -= lift;
                }
            }
        }

        // a large operator's italic correction moves its subscript
        // left, under the slant, and anything else's moves its
        // superscript right
        let (sup_x, sub_x) = if large {
            (base.width, base.width - base.italic)
        } else {
            (base.width + base.italic, base.width)
        };
        let mut out = MathBox {
            width: base.width,
            height: base.height,
            depth: base.depth,
            ..MathBox::default()
        };
        out.put(base, 0.0, 0.0);
        if let Some(sup) = sup {
            out.height = out.height.max(sup_shift + sup.height);
            out.width = out.width.max(sup_x + sup.width);
            out.put(sup, sup_x, -sup_shift);
        }
        if let Some(sub) = sub {
            out.depth = out.depth.max(sub_shift + sub.depth);
            out.width = out.width.max(sub_x + sub.width);
            out.put(sub, sub_x, sub_shift);
        }
        out.width += v(k.space_after_script());
        out
    }

    /// Scripts above and below `base`, as TeX's rule 13a sets the limits
    /// of an operator in display style.
    fn limits(
        &self,
        base: MathBox,
        sup: Option<MathBox>,
        sub: Option<MathBox>,
        mode: Mode,
    ) -> MathBox {
        let k = self.font.constants();
        let v = |value| self.value(mode, value);
        let width = [&sup, &sub]
            .into_iter()
            .flatten()
            .map(|b| b.width)
            .fold(base.width, f32::max);
        let italic = base.italic;
        let mut out = MathBox {
            width,
            height: base.height,
            depth: base.depth,
            ..MathBox::default()
        };
        if let Some(sup) = sup {
            let rise =
                v(k.upper_limit_baseline_rise_min()).max(v(k.upper_limit_gap_min()) + sup.depth);
            let y = -(base.height + rise);
            out.height = base.height + rise + sup.height;
            let x = (width - sup.width + italic) / 2.0;
            out.put(sup, x, y);
        }
        if let Some(sub) = sub {
            let drop =
                v(k.lower_limit_baseline_drop_min()).max(v(k.lower_limit_gap_min()) + sub.height);
            let y = base.depth + drop;
            out.depth = base.depth + drop + sub.depth;
            let x = (width - sub.width - italic) / 2.0;
            out.put(sub, x, y);
        }
        let x = (width - base.width) / 2.0;
        out.put(base, x, 0.0);
        out
    }

    /// A fraction with its bar on the math axis, as TeX's rule 15 sets
    /// it.
    fn fraction(&self, num: &[Noad], den: &[Noad], mode: Mode) -> MathBox {
        let k = self.font.constants();
        let v = |value| self.value(mode, value);
        let num = self.list(num, mode.num());
        let den = self.list(den, mode.den());
        let axis = self.axis(mode);
        let bar = v(k.fraction_rule_thickness());
        let (shift_up, gap_up, shift_down, gap_down) = if mode.display() {
            (
                v(k.fraction_numerator_display_style_shift_up()),
                v(k.fraction_num_display_style_gap_min()),
                v(k.fraction_denominator_display_style_shift_down()),
                v(k.fraction_denom_display_style_gap_min()),
            )
        } else {
            (
                v(k.fraction_numerator_shift_up()),
                v(k.fraction_numerator_gap_min()),
                v(k.fraction_denominator_shift_down()),
                v(k.fraction_denominator_gap_min()),
            )
        };
        let up = shift_up.max(num.depth + axis + bar / 2.0 + gap_up);
        let down = shift_down.max(den.height - axis + bar / 2.0 + gap_down);
        let pad = NULL_DELIMITER * self.size;
        let width = num.width.max(den.width);
        let mut out = MathBox {
            width: width + 2.0 * pad,
            height: up + num.height,
            depth: down + den.depth,
            ..MathBox::default()
        };
        out.rules.push(Rule {
            x: pad,
            y: -(axis + bar / 2.0),
            width,
            height: bar,
        });
        let (num_x, den_x) = ((width - num.width) / 2.0, (width - den.width) / 2.0);
        out.put(num, pad + num_x, -up);
        out.put(den, pad + den_x, down);
        out
    }

    /// A radical sign grown to cover `radicand`, with a bar over it and
    /// `index` in its crook, as TeX's rule 11 sets it.
    fn radical(&self, index: Option<&[Noad]>, radicand: &[Noad], mode: Mode) -> MathBox {
        let k = self.font.constants();
        let v = |value| self.value(mode, value);
        let inner = self.list(radicand, mode.cramp());
        let mut gap = if mode.display() {
            v(k.radical_display_style_vertical_gap())
        } else {
            v(k.radical_vertical_gap())
        };
        let bar = v(k.radical_rule_thickness());
        let target = inner.height + inner.depth + gap + bar;
        let sign = self.vertical('√', target, self.em(mode));
        let total = sign.height + sign.depth;
        if total > target {
            gap += (total - target) / 2.0;
        }

        // the sign's top meets the top of the bar
        let top = inner.height + gap + bar;
        let shift = sign.height - top;
        let sign = sign.lowered(shift);
        let mut out = MathBox {
            height: top + v(k.radical_extra_ascender()),
            depth: inner.depth.max(sign.depth),
            ..MathBox::default()
        };
        let mut x = 0.0;
        if let Some(index) = index {
            let index = self.list(
                index,
                Mode {
                    style: Style::ScriptScript,
                    cramped: false,
                },
            );
            let before = v(k.radical_kern_before_degree());
            let after = v(k.radical_kern_after_degree());
            let raise = k.radical_degree_bottom_raise_percent() as f32 / 100.0 * total;
            let y = sign.depth - raise;
            out.height = out.height.max(index.height - y);
            x = (before + index.width + after).max(0.0);
            out.put(index, before, y);
        }
        let sign_width = sign.width;
        out.put(sign, x, 0.0);
        x += sign_width;
        out.rules.push(Rule {
            x,
            y: -(inner.height + gap + bar),
            width: inner.width,
            height: bar,
        });
        out.width = x + inner.width;
        out.put(inner, x, 0.0);
        out
    }

    /// `base` under an accent, as TeX's rule 12 sets it: the accent is
    /// centered over the point the font gives for the base's last glyph, or
    /// over the middle of the base, and rises when the base is taller than
    /// the accent's own height.
    fn accent(&self, accent: char, base: &[Noad], mode: Mode) -> MathBox {
        let em = self.em(mode);
        let scale = em / self.font.units_per_em();
        let inner = self.list(base, mode.cramp());
        let single = match base {
            [
                Noad::Atom(Atom {
                    nucleus: Nucleus::Char(c),
                    sup: None,
                    sub: None,
                    ..
                }),
            ] => self.font.top_accent_attachment(self.font.glyph(*c)),
            _ => None,
        };
        let base_at = single.map_or(inner.width / 2.0, |a| a * scale);

        let id = self.font.glyph(accent);
        let mark = self.glyph(id, em, Some(accent));
        let mark_at = self
            .font
            .top_accent_attachment(id)
            .map_or(mark.width / 2.0, |a| a * scale);
        let rise =
            (inner.height - self.value(mode, self.font.constants().accent_base_height())).max(0.0);
        let mut out = MathBox {
            width: inner.width,
            height: inner.height.max(rise + mark.height),
            depth: inner.depth,
            italic: inner.italic,
            ..MathBox::default()
        };
        out.put(inner, 0.0, 0.0);
        out.put(mark, base_at - mark_at, -rise);
        out
    }

    /// `body` between delimiters grown to its height about the math
    /// axis, as TeX's rule 19 sets `\left` and `\right`.
    fn fenced(
        &self,
        left: Option<char>,
        body: &[Noad],
        right: Option<char>,
        mode: Mode,
    ) -> MathBox {
        let inner = self.list(body, mode);
        let em = self.em(mode);
        let axis = self.axis(mode);
        let half = (inner.height - axis).max(inner.depth + axis);

        // TeX's \delimiterfactor of 901 and \delimitershortfall of 5pt
        // at 10pt: a delimiter covers at least 90.1% of the body, and
        // falls short of it by at most half an em
        let target = (2.0 * half * 0.901).max(2.0 * half - 0.5 * em);
        let delimiter = |c: Option<char>| match c {
            Some(c) => self.on_axis(self.vertical(c, target, em), mode),
            None => MathBox::kern(NULL_DELIMITER * self.size),
        };
        let mut out = MathBox::default();
        for b in [delimiter(left), inner, delimiter(right)] {
            out.height = out.height.max(b.height);
            out.depth = out.depth.max(b.depth);
            let x = out.width;
            out.width += b.width;
            out.put(b, x, 0.0);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: f32 = 20.0;

    fn set(src: &str) -> MathBox {
        layout(&Fonts::embedded(), src, false, SIZE).unwrap()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn mu(n: f32) -> f32 {
        n * SIZE / 18.0
    }

    fn axis() -> f32 {
        let fonts = Fonts::embedded();
        let font = fonts.math();
        font.constants().axis_height().value as f32 * SIZE / font.units_per_em()
    }

    #[test]
    fn a_binary_operator_is_spaced_unless_it_has_no_left_operand() {
        let w = |s| set(s).width;
        assert!(close(w("a+b"), w("a") + w("+") + w("b") + 2.0 * mu(4.0)));
        assert!(close(w("a=b"), w("a") + w("=") + w("b") + 2.0 * mu(5.0)));
        assert!(close(w("-b"), w("-") + w("b")));
        assert!(close(w("a,b"), w("a") + w(",") + w("b") + mu(3.0)));
    }

    #[test]
    fn script_styles_drop_all_but_thin_spaces() {
        let script = Mode {
            style: Style::Script,
            cramped: false,
        };
        assert_eq!(spacing(Class::Ord, Class::Bin, script), 0.0);
        assert_eq!(spacing(Class::Ord, Class::Rel, script), 0.0);
        assert_eq!(spacing(Class::Op, Class::Ord, script), 3.0);
    }

    #[test]
    fn a_superscript_is_smaller_and_raised_and_a_subscript_lowered() {
        let b = set("x_i^2");
        let [base, sup, sub] = &b.glyphs[..] else {
            panic!("expected three glyphs, got {:?}", b.glyphs);
        };
        assert_eq!(base.size, SIZE);
        assert!(sup.size < SIZE && sub.size < SIZE);
        assert!(sup.y < 0.0 && sub.y > 0.0);
        assert!(
            sup.x >= sub.x,
            "the superscript starts at the italic correction"
        );
    }

    #[test]
    fn a_fraction_bar_sits_on_the_axis_between_its_parts() {
        let b = set(r"\frac{a}{b}");
        let [bar] = b.rules[..] else {
            panic!("expected one rule");
        };
        assert!(close(bar.y + bar.height / 2.0, -axis()));
        let pad = NULL_DELIMITER * SIZE;
        assert!(close(b.width, bar.width + 2.0 * pad));
        assert!(b.glyphs[0].y < bar.y && b.glyphs[1].y > bar.y + bar.height);
        assert!(b.height > axis() && b.depth > 0.0);
    }

    #[test]
    fn a_display_operator_is_larger_and_takes_its_limits_above_and_below() {
        let fonts = Fonts::embedded();
        let text = set(r"\sum_{i=1}^n");
        let display = layout(&fonts, r"\sum_{i=1}^n", true, SIZE).unwrap();
        assert!(display.height + display.depth > text.height + text.depth);
        let op = display
            .glyphs
            .iter()
            .find(|g| g.y > -SIZE && g.y < SIZE)
            .unwrap();
        let top = display
            .glyphs
            .iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        assert!(top.y < -display.height / 2.0 && top.x > op.x);
        assert!(
            display.width < text.width,
            "limits stack instead of trailing"
        );
    }

    #[test]
    fn delimiters_grow_to_cover_what_they_fence() {
        let plain = set("(x)");
        let fenced = set(r"\left( \frac{\frac{a}{b}}{\frac{c}{d}} \right)");
        let inner = set(r"\frac{\frac{a}{b}}{\frac{c}{d}}");
        assert!(fenced.height + fenced.depth > plain.height + plain.depth);
        assert!(fenced.height + fenced.depth >= 0.9 * (inner.height + inner.depth));
        let mid = (fenced.height - fenced.depth) / 2.0;
        assert!(
            (mid - axis()).abs() < 1.0,
            "a delimiter is centered on the axis"
        );
    }

    #[test]
    fn a_radical_bar_runs_from_the_sign_over_the_radicand() {
        let radicand = set("x+y");
        let b = set(r"\sqrt{x+y}");
        let [bar] = b.rules[..] else {
            panic!("expected one rule");
        };
        assert!(close(bar.width, radicand.width));
        assert!(close(bar.x + bar.width, b.width));
        assert!(bar.y < -radicand.height);
        assert!(b.height > radicand.height + bar.height);
        let indexed = set(r"\sqrt[3]{x+y}");
        let index = indexed.glyphs.iter().find(|g| g.y < 0.0).unwrap();
        let [bar] = indexed.rules[..] else {
            panic!("expected one rule");
        };
        assert!(index.x < bar.x, "the index sits in the crook of the sign");
    }

    #[test]
    fn text_and_mathrm_are_set_in_the_regular_face() {
        let b = set(r"\text{ab} \mathrm{d}");
        assert_eq!(b.glyphs.len(), 3);
        assert!(b.glyphs.iter().all(|g| g.face == Face::Regular));
        let b = set("x");
        assert!(b.glyphs.iter().all(|g| g.face == Face::Math));
    }

    #[test]
    fn text_commands_are_set_in_their_faces() {
        for (src, face) in [
            (r"\textrm{ab}", Face::Regular),
            (r"\textbf{ab}", Face::Bold),
            (r"\textit{ab}", Face::Italic),
            (r"\texttt{ab}", Face::Mono),
        ] {
            let b = set(src);
            assert_eq!(b.glyphs.len(), 2, "{src}");
            assert!(b.glyphs.iter().all(|g| g.face == face), "{src}");
        }
    }

    #[test]
    fn mono_and_sans_alphabets_are_glyphs_of_the_math_font() {
        let italic = set("ab");
        for src in [r"\mathtt{ab}", r"\mathsf{ab}"] {
            let b = set(src);
            assert!(b.glyphs.iter().all(|g| g.face == Face::Math), "{src}");
            assert_ne!(b.glyphs[0].id, italic.glyphs[0].id, "{src}");
        }
        assert_ne!(
            set(r"\mathtt{a}").glyphs[0].id,
            set(r"\mathsf{a}").glyphs[0].id
        );
    }

    #[test]
    fn upright_greek_is_not_the_italic_glyph() {
        assert_ne!(set(r"\upalpha").glyphs[0].id, set(r"\alpha").glyphs[0].id);
        assert_eq!(set(r"\Upgamma").glyphs[0].id, set(r"\Gamma").glyphs[0].id);
    }

    #[test]
    fn glyphs_carry_the_characters_they_set() {
        let b = set(r"a + \text{fi}");
        let text: Vec<&str> = b.glyphs.iter().map(|g| &b.text[g.text.clone()]).collect();
        assert_eq!(text, ["𝑎", "+", "fi"]);
        let b = set(r"\frac{a}{b}");
        let text: Vec<&str> = b.glyphs.iter().map(|g| &b.text[g.text.clone()]).collect();
        assert_eq!(text, ["𝑎", "𝑏"]);
    }

    #[test]
    fn an_accent_sits_above_its_base_and_over_its_middle() {
        let plain = set("x");
        let hat = set(r"\hat{x}");
        assert_eq!(hat.glyphs.len(), 2);
        assert!(close(hat.width, plain.width));
        assert!(hat.height > plain.height);
        let (base, accent) = (&hat.glyphs[0], &hat.glyphs[1]);
        assert!(accent.y <= base.y);
        let mid = hat.width / 2.0;
        let over = accent.x + accent.advance / 2.0;
        assert!(
            (over - mid).abs() < 0.3 * SIZE,
            "accent at {over}, base middle {mid}"
        );
    }

    #[test]
    fn a_taller_base_lifts_its_accent() {
        let low = set(r"\hat{x}");
        let tall = set(r"\hat{b}");
        assert!(tall.glyphs[1].y < low.glyphs[1].y);
    }

    #[test]
    fn every_command_the_parser_knows_lays_out() {
        let fonts = Fonts::embedded();
        for src in [
            r"\cdot \times \leq \geq \neq \approx \infty \partial \nabla",
            r"\sum \prod \int \lim \to \in \subset \forall \exists",
            r"\ldots \cdots \pm \mp",
            r"\hat x \bar x \vec x \tilde x \dot x \ddot x",
            r"\mathbf{Ab1} \mathit{Ab} \mathcal{AB} \mathbb{RNZQC}",
            r"\mathbf{\alpha\Gamma}",
            r"\left( x \right) \left[ x \right] \left\{ x \right\} \left| x \right|",
            r"\left\langle x \right\rangle \left\lfloor x \right\rfloor \left. x \right)",
            r"\frac{a}{b} \sqrt{x} \sqrt[3]{x} \text{ab} \mathrm{d}x \operatorname{tr} A",
            r"f'(x) f''(x) x_i^2 x^{a}_{b} \log \sin \max_{x} \displaystyle \sum\limits_i",
            r"\, \: \; \! \ \quad \qquad ~ \le \ge \ne \gets \alpha \Omega \ell \hbar",
        ] {
            for display in [false, true] {
                let b =
                    layout(&fonts, src, display, SIZE).unwrap_or_else(|e| panic!("{src:?}: {e}"));
                assert!(b.width > 0.0, "{src:?}");
                assert!(b.glyphs.iter().all(|g| g.id != 0), "{src:?} uses .notdef");
            }
        }
    }

    #[test]
    fn an_unknown_command_is_an_error_with_its_byte_range() {
        let e = layout(&Fonts::embedded(), r"x + \foo y", false, SIZE).unwrap_err();
        assert_eq!(e.span, 4..8);
        assert!(e.message.contains("foo"));
    }
}
