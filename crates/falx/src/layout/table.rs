//! Setting a `tabular`: column widths, row heights and rules, after
//! LaTeX's `array` package and booktabs.

use crate::doc::{Cell, CellAlign, Column, Constant, Gap, Row as DocRow, Rule, Spec, Table, Trim};
use crate::fonts::Fonts;
use crate::lang::{Error, Span};
use crate::layout::paragraph::{self, Align};
use crate::layout::{Kind, Line, Mark, Widths, baseline_skip, extent};

// \tabcolsep, \arrayrulewidth and \doublerulesep
const TAB_COL_SEP: f32 = 6.0;
const ARRAY_RULE: f32 = 0.4;
const DOUBLE_RULE_SEP: f32 = 2.0;

// the width a single-line cell is set at, which no cell reaches
const UNBOUNDED: f32 = 1.0e5;

/// A table set in points: `width` wide, from the top of its first row.
pub struct Set {
    pub width: f32,
    pub rows: Vec<Row>,
    /// The space and rules after the last row's depth.
    pub below: f32,
}

/// A row of cells with the rules around it. `marks` are relative to
/// the left edge of the table and the row's baseline.
pub struct Row {
    /// The space and rules between the row before and this row's top.
    pub above: f32,
    pub height: f32,
    pub depth: f32,
    pub marks: Vec<Mark>,
}

/// A cell set into lines, with where it sits.
struct Placed<'a> {
    cell: &'a Cell,
    /// The first column it covers.
    start: usize,
    column: Column,
    lines: Vec<Line>,
    /// The width of the text: a `p` column's width, or the one line's.
    natural: f32,
}

impl Placed<'_> {
    fn end(&self) -> usize {
        self.start + self.cell.columns
    }

    // how far the cell's box reaches past the columns it covers on each
    // side: a `\multicolumn` with `@{}` where the table pads reaches
    // into the pad
    fn reach(&self, spec: &Spec) -> (f32, f32) {
        let Some(own) = &self.cell.spec else {
            return (0.0, 0.0);
        };
        let diff = |table: Gap, cell: Gap| pad(table) - pad(cell);
        (
            diff(spec.gaps[self.start], own.gaps[0]),
            diff(spec.gaps[self.end()], own.gaps[1]),
        )
    }

    fn depth(&self, skip: f32) -> f32 {
        let last = self.lines.last().map_or(0.0, |l| l.depth);
        (self.lines.len() - 1) as f32 * skip + last
    }
}

fn rule(source: Span, x: f32, y: f32, width: f32, height: f32) -> Mark {
    Mark {
        x,
        y,
        source,
        colour: None,
        kind: Kind::Rule { width, height },
    }
}

fn pad(gap: Gap) -> f32 {
    if gap.padded { TAB_COL_SEP } else { 0.0 }
}

fn rules_width(rules: u8) -> f32 {
    match rules {
        0 => 0.0,
        n => n as f32 * ARRAY_RULE + (n - 1) as f32 * DOUBLE_RULE_SEP,
    }
}

// the gap before column `at`: pad, rules, pad. The table's edges have
// no pad outside the rules.
fn gap_width(gap: Gap, at: usize, columns: usize) -> f32 {
    let pads = usize::from(at > 0) + usize::from(at < columns);
    pads as f32 * pad(gap) + rules_width(gap.rules)
}

// the x of the first rule in the gap before column `at`
fn rules_start(gap: Gap, at: usize) -> f32 {
    if at > 0 { pad(gap) } else { 0.0 }
}

/// Set `table` at `size`, with `widths` the lengths a `p` column's width
/// may name.
pub fn set(
    fonts: &Fonts,
    constants: &[Constant],
    table: &Table,
    size: f32,
    widths: Widths,
) -> Result<Set, Error> {
    let spec = &table.spec;
    let n = spec.columns.len();
    let skip = baseline_skip(size);

    let mut items = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        match row {
            DocRow::Cells(cells) => items.push(Item::Cells(place(
                fonts, constants, cells, spec, size, widths,
            )?)),
            DocRow::Rule(rule, source) => items.push(Item::Rule(rule, source)),
        }
    }

    // a column is as wide as its widest cell, or as its `p` width. A
    // cell over several columns widens the last of them that can
    // stretch, shortest spans first.
    let fixed: Vec<Option<f32>> = spec
        .columns
        .iter()
        .map(|c| c.width.map(|w| widths.resolve(w)))
        .collect();
    let mut widths: Vec<f32> = fixed.iter().map(|w| w.unwrap_or(0.0)).collect();
    let longest = items
        .iter()
        .filter_map(|i| match i {
            Item::Cells(cells) => cells.iter().map(|c| c.cell.columns).max(),
            Item::Rule(..) => None,
        })
        .max()
        .unwrap_or(1);
    for columns in 1..=longest {
        for item in &items {
            let Item::Cells(cells) = item else { continue };
            for cell in cells.iter().filter(|c| c.cell.columns == columns) {
                let (left, right) = cell.reach(spec);
                let inner: f32 = (cell.start + 1..cell.end())
                    .map(|b| gap_width(spec.gaps[b], b, n))
                    .sum();
                let have = widths[cell.start..cell.end()].iter().sum::<f32>() + inner;
                let extra = cell.natural - left - right - have;
                let growing = (cell.start..cell.end()).rev().find(|&i| fixed[i].is_none());
                if let (true, Some(i)) = (extra > 0.0, growing) {
                    widths[i] += extra;
                }
            }
        }
    }

    // the x where each gap starts and each column's text does
    let mut gap_at = Vec::with_capacity(n + 1);
    let mut text_at = Vec::with_capacity(n);
    let mut x = 0.0;
    for b in 0..=n {
        gap_at.push(x);
        x += gap_width(spec.gaps[b], b, n);
        if let Some(width) = widths.get(b) {
            text_at.push(x);
            x += width;
        }
    }
    let width = x;
    let columns = Columns {
        spec,
        gap_at,
        text_at,
        widths,
        width,
    };

    let mut rows: Vec<Row> = Vec::new();
    // the space since the last row's bottom, and the rules in it as
    // the distance of their tops below that bottom
    let mut cursor = 0.0;
    let mut pending: Vec<Bar> = Vec::new();
    let mut cmid_top: Option<f32> = None;
    let measure = Measure::new(size);
    for item in &items {
        match item {
            Item::Rule(rule, source) => {
                let (above, thickness, below) = measure.vertical(rule);
                let (x0, x1) = columns.horizontal(rule, size);
                // a cmidrule right after another sits level with it
                let top = match (rule, cmid_top) {
                    (Rule::Cmid { .. }, Some(top)) => top,
                    _ => {
                        cursor += above;
                        let top = cursor;
                        cursor += thickness + below;
                        top
                    }
                };
                cmid_top = matches!(rule, Rule::Cmid { .. }).then_some(top);
                pending.push(Bar {
                    source: (*source).clone(),
                    top,
                    thickness,
                    x0,
                    x1,
                });
            }
            Item::Cells(cells) => {
                let mut row = columns.row(cells, skip);
                for bar in pending.drain(..) {
                    row.marks.push(rule(
                        bar.source,
                        bar.x0,
                        -row.height - (cursor - bar.top),
                        bar.x1 - bar.x0,
                        bar.thickness,
                    ));
                }
                row.above = cursor;
                rows.push(row);
                cursor = 0.0;
                cmid_top = None;
            }
        }
    }
    if let Some(last) = rows.last_mut() {
        for bar in pending {
            last.marks.push(rule(
                bar.source,
                bar.x0,
                last.depth + bar.top,
                bar.x1 - bar.x0,
                bar.thickness,
            ));
        }
    }
    Ok(Set {
        width,
        rows,
        below: cursor,
    })
}

enum Item<'a> {
    Cells(Vec<Placed<'a>>),
    Rule(&'a Rule, &'a Span),
}

/// A horizontal rule waiting for the row it is drawn against.
struct Bar {
    source: Span,
    top: f32,
    thickness: f32,
    x0: f32,
    x1: f32,
}

fn place<'a>(
    fonts: &Fonts,
    constants: &[Constant],
    cells: &'a [Cell],
    spec: &Spec,
    size: f32,
    widths: Widths,
) -> Result<Vec<Placed<'a>>, Error> {
    let mut placed = Vec::with_capacity(cells.len());
    let mut start = 0;
    for cell in cells {
        let column = match &cell.spec {
            Some(own) => own.columns[0],
            None => spec.columns[start],
        };
        let (lines, natural) = match column.width {
            Some(width) => {
                let width = widths.resolve(width);
                let lines = paragraph::set(
                    fonts,
                    constants,
                    &cell.inlines,
                    size,
                    widths.at_line(width),
                    0.0,
                    Align::Justify,
                )?;
                (lines, width)
            }
            None => {
                let unbounded = widths.at_line(UNBOUNDED);
                let lines = paragraph::set(
                    fonts,
                    constants,
                    &cell.inlines,
                    size,
                    unbounded,
                    0.0,
                    Align::Left,
                )?;
                let natural = lines.first().map_or(0.0, |l| extent(&l.marks));
                (lines, natural)
            }
        };
        placed.push(Placed {
            cell,
            start,
            column,
            lines,
            natural,
        });
        start += cell.columns;
    }
    Ok(placed)
}

/// Where the columns of a table sit, once their widths are known.
struct Columns<'a> {
    spec: &'a Spec,
    /// The x where the gap before each column, and after the last, starts.
    gap_at: Vec<f32>,
    /// The x where each column's text starts.
    text_at: Vec<f32>,
    widths: Vec<f32>,
    width: f32,
}

impl Columns<'_> {
    // the cells' glyphs on one baseline, the rows' vertical rules, and
    // the row's extent
    fn row(&self, cells: &[Placed<'_>], skip: f32) -> Row {
        let mut height = 0.7 * skip;
        let mut depth = 0.3 * skip;
        for cell in cells {
            height = height.max(cell.lines[0].height);
            depth = depth.max(cell.depth(skip));
        }
        let mut marks = Vec::new();
        for cell in cells {
            let (left, right) = cell.reach(self.spec);
            let x0 = self.text_at[cell.start] - left;
            let x1 = self.text_at[cell.end() - 1] + self.widths[cell.end() - 1] + right;
            let x = x0
                + match cell.column.align {
                    CellAlign::Left => 0.0,
                    CellAlign::Center => (x1 - x0 - cell.natural) / 2.0,
                    CellAlign::Right => x1 - x0 - cell.natural,
                };
            for (i, line) in cell.lines.iter().enumerate() {
                let y = i as f32 * skip;
                marks.extend(line.marks.iter().cloned().map(|m| m.shifted(x, y)));
            }
        }
        // a rule belongs to the cell on its left, except the first
        let covered = cells.last().map_or(0, Placed::end);
        for at in 0..=covered {
            let rules = match cells.iter().find(|c| c.end() == at) {
                Some(cell) => cell.cell.spec.as_ref().map(|s| s.gaps[1]),
                None => cells
                    .first()
                    .filter(|_| at == 0)
                    .and_then(|c| c.cell.spec.as_ref().map(|s| s.gaps[0])),
            }
            .unwrap_or(self.spec.gaps[at])
            .rules;
            let x = self.gap_at[at] + rules_start(self.spec.gaps[at], at);
            for j in 0..rules {
                marks.push(rule(
                    0..0,
                    x + j as f32 * (ARRAY_RULE + DOUBLE_RULE_SEP),
                    -height,
                    ARRAY_RULE,
                    height + depth,
                ));
            }
        }
        Row {
            above: 0.0,
            height,
            depth,
            marks,
        }
    }

    // where a rule starts and ends across the table
    fn horizontal(&self, rule: &Rule, size: f32) -> (f32, f32) {
        let Rule::Cmid { columns, trim } = rule else {
            return (0.0, self.width);
        };
        let Trim { left, right } = *trim;
        // booktabs' \cmidrulekern
        let kern = 0.5 * size;
        let first = columns.start;
        let last = columns.end - 1;
        let x0 = self.text_at[first] - pad(self.spec.gaps[first]);
        let x1 = self.text_at[last] + self.widths[last] + pad(self.spec.gaps[last + 1]);
        (
            x0 + if left { kern } else { 0.0 },
            x1 - if right { kern } else { 0.0 },
        )
    }
}

/// booktabs' rule widths and the spaces around its rules.
struct Measure {
    heavy: f32,
    light: f32,
    above: f32,
    below: f32,
}

impl Measure {
    // \heavyrulewidth 0.08em, \lightrulewidth 0.05em, \aboverulesep
    // 0.4ex and \belowrulesep 0.65ex
    fn new(size: f32) -> Measure {
        let ex = 0.43 * size;
        Measure {
            heavy: 0.08 * size,
            light: 0.05 * size,
            above: 0.4 * ex,
            below: 0.65 * ex,
        }
    }

    // the space above a rule, its thickness, and the space below
    fn vertical(&self, rule: &Rule) -> (f32, f32, f32) {
        match rule {
            Rule::Hline => (0.0, ARRAY_RULE, 0.0),
            Rule::Top => (0.0, self.heavy, self.below),
            Rule::Mid | Rule::Cmid { .. } => (self.above, self.light, self.below),
            Rule::Bottom => (self.above, self.heavy, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{self, Block};
    use crate::fonts::Face;
    use crate::text;

    fn set_source(body: &str) -> Set {
        let source = format!(
            "\\documentclass{{article}}\\usepackage{{booktabs}}\\begin{{document}}{body}\\end{{document}}"
        );
        let document =
            doc::build(&source, "today").unwrap_or_else(|e| panic!("{}", e.display(&source)));
        let Block::Tabular(table) = &document.blocks[0] else {
            panic!("a tabular")
        };
        let widths = Widths {
            line: 345.0,
            column: 345.0,
            text: 345.0,
        };
        set(&Fonts::embedded(), &[], table, 10.0, widths).unwrap()
    }

    fn width_of(text: &str) -> f32 {
        text::shape(&Fonts::embedded(), Face::Regular, 10.0, text).width
    }

    // each rule as x, y, width, height
    fn rules(row: &Row) -> Vec<(f32, f32, f32, f32)> {
        row.marks
            .iter()
            .filter_map(|m| match m.kind {
                Kind::Rule { width, height } => Some((m.x, m.y, width, height)),
                _ => None,
            })
            .collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn columns_are_as_wide_as_their_widest_cell() {
        let set = set_source("\\begin{tabular}{lr}a & bbb \\\\ aaaa & b\\end{tabular}");
        // 6pt of pad at each edge and 12pt between the columns
        let want = width_of("aaaa") + width_of("bbb") + 24.0;
        assert!(close(set.width, want), "{} != {want}", set.width);
        assert_eq!(set.rows.len(), 2);
    }

    #[test]
    fn at_braces_drop_the_pad() {
        let set = set_source("\\begin{tabular}{@{}l@{}}aa\\end{tabular}");
        assert!(close(set.width, width_of("aa")));
    }

    #[test]
    fn vertical_rules_stand_between_the_pads() {
        let set = set_source("\\begin{tabular}{|l|r|}a & b\\end{tabular}");
        let xs: Vec<f32> = rules(&set.rows[0]).iter().map(|r| r.0).collect();
        let second = 0.4 + 6.0 + width_of("a") + 6.0;
        let third = second + 0.4 + 6.0 + width_of("b") + 6.0;
        assert_eq!(xs.len(), 3);
        for (got, want) in xs.iter().zip([0.0, second, third]) {
            assert!(close(*got, want), "{got} != {want}");
        }
        assert!(close(set.width, third + 0.4));
    }

    #[test]
    fn a_row_is_at_least_a_strut_tall() {
        let set = set_source("\\begin{tabular}{l}a\\end{tabular}");
        assert!(close(set.rows[0].height, 8.4));
        assert!(close(set.rows[0].depth, 3.6));
    }

    #[test]
    fn hlines_take_the_array_rule_width() {
        let set =
            set_source("\\begin{tabular}{l}\\hline a \\\\ \\hline b \\\\ \\hline\\end{tabular}");
        assert!(close(set.rows[0].above, 0.4));
        assert!(close(set.rows[1].above, 0.4));
        assert!(close(set.below, 0.4));
        let top = rules(&set.rows[0])[0];
        assert!(close(top.1, -8.4 - 0.4) && close(top.3, 0.4) && close(top.2, set.width));
        let bottom = rules(&set.rows[1])[1];
        assert!(close(bottom.1, 3.6));
    }

    #[test]
    fn booktabs_rules_have_their_widths_and_spaces() {
        let set = set_source(
            "\\begin{tabular}{l}\\toprule a \\\\ \\midrule b \\\\ \\bottomrule\\end{tabular}",
        );
        let ex = 4.3;
        assert!(close(set.rows[0].above, 0.8 + 0.65 * ex));
        assert!(close(set.rows[1].above, 0.4 * ex + 0.5 + 0.65 * ex));
        assert!(close(set.below, 0.4 * ex + 0.8));
        let mid = rules(&set.rows[1])[0];
        assert!(close(mid.3, 0.5));
        assert!(close(mid.1, -8.4 - 0.65 * ex - 0.5));
    }

    #[test]
    fn a_cmidrule_runs_under_its_columns_less_the_trim() {
        let set = set_source("\\begin{tabular}{lll}\\cmidrule(lr){2-3} a & b & c\\end{tabular}");
        let (x, _, width, _) = rules(&set.rows[0])[0];
        let second = 6.0 + width_of("a") + 12.0;
        // from the pad before column 2 to the pad after column 3, less
        // 0.5em at each end
        assert!(close(x, second - 6.0 + 5.0));
        assert!(close(x + width, set.width - 5.0));
    }

    #[test]
    fn cmidrules_in_a_row_sit_level() {
        let set = set_source(
            "\\begin{tabular}{llll}\\cmidrule{1-2}\\cmidrule{3-4} a & b & c & d\\end{tabular}",
        );
        let marks = rules(&set.rows[0]);
        assert_eq!(marks.len(), 2);
        assert!(close(marks[0].1, marks[1].1));
        assert!(close(set.rows[0].above, 0.4 * 4.3 + 0.5 + 0.65 * 4.3));
    }

    #[test]
    fn a_multicolumn_widens_the_last_column_it_covers() {
        let set = set_source(
            "\\begin{tabular}{lr}\\multicolumn{2}{c}{a long heading over both} \\\\ a & b\\end{tabular}",
        );
        let heading = width_of("a long heading over both");
        // the heading and its own two pads span the whole table
        assert!(close(set.width, heading + 12.0), "{} {heading}", set.width);
    }

    #[test]
    fn a_paragraph_column_wraps_at_its_width() {
        let set = set_source(
            "\\begin{tabular}{p{2cm}}one two three four five six seven eight\\end{tabular}",
        );
        let two_cm = 2.0 * 28.4528 * 72.0 / 72.27;
        assert!(close(set.width, two_cm + 12.0));
        // later lines hang a baselineskip apart below the first, so the
        // row's depth is those gaps plus the last line's depth
        let mut baselines: Vec<i32> = set.rows[0]
            .marks
            .iter()
            .filter_map(|m| match m.kind {
                Kind::Glyphs { .. } => Some((m.y * 100.0) as i32),
                _ => None,
            })
            .collect();
        baselines.dedup();
        let lines = baselines.len();
        assert!(lines >= 3);
        assert!(close(set.rows[0].depth, (lines - 1) as f32 * 12.0 + 3.0));
    }

    #[test]
    fn a_wide_table_is_set_at_its_natural_width() {
        let set = set_source("\\begin{tabular}{p{20cm}}text\\end{tabular}");
        assert!(set.width > 345.0);
    }
}
