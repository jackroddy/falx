//! Breaking a paragraph into lines by the method of Knuth and Plass,
//! "Breaking Paragraphs into Lines" (1981), without hyphenation.

/// One element of a paragraph as the line breaker sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// Material that cannot break or change width.
    Box { width: f32 },
    /// Space that can stretch, shrink, and break when it follows a box.
    Glue {
        width: f32,
        stretch: f32,
        shrink: f32,
    },
    /// A possible break that costs `cost`. `FORCED` always breaks and
    /// `FORBIDDEN` never does.
    Penalty { width: f32, cost: f32 },
}

pub const FORCED: f32 = -10_000.0;
pub const FORBIDDEN: f32 = 10_000.0;

/// The stretch of the glue that ends a paragraph, which fills the last
/// line; TeX's `\parfillskip` is `0pt plus 1fil`.
pub const FIL: f32 = 1.0e6;

/// A line break: the index of the item it breaks at, and how far the
/// glue on the line before it stretches (positive) or shrinks
/// (negative), as a fraction of the stretch or shrink there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Break {
    pub at: usize,
    pub ratio: f32,
}

// TeX's plain-format values
const LINE_PENALTY: f32 = 10.0;
const ADJ_DEMERITS: f32 = 10_000.0;
const TOLERANCE: f32 = 200.0;
const PRETOLERANCE: f32 = 100.0;

/// The breaks that set `items` in lines of `width` with the fewest
/// demerits. The last break is at the last item, which must be a
/// forced penalty. A paragraph no tolerance can set breaks greedily,
/// with overfull lines.
pub fn breaks(items: &[Item], width: f32) -> Vec<Break> {
    debug_assert!(matches!(items.last(), Some(Item::Penalty { cost, .. }) if *cost <= FORCED));
    let sums = Sums::new(items);
    for tolerance in [PRETOLERANCE, TOLERANCE, f32::INFINITY] {
        if let Some(found) = optimum(items, &sums, width, tolerance) {
            return found;
        }
    }
    greedy(items, &sums, width)
}

/// Prefix sums of width, stretch and shrink: `sums.width[i]` is the
/// width of `items[..i]`.
struct Sums {
    width: Vec<f32>,
    stretch: Vec<f32>,
    shrink: Vec<f32>,
}

impl Sums {
    fn new(items: &[Item]) -> Sums {
        let mut sums = Sums {
            width: vec![0.0; items.len() + 1],
            stretch: vec![0.0; items.len() + 1],
            shrink: vec![0.0; items.len() + 1],
        };
        for (i, item) in items.iter().enumerate() {
            let (w, y, z) = match *item {
                Item::Box { width } => (width, 0.0, 0.0),
                Item::Glue {
                    width,
                    stretch,
                    shrink,
                } => (width, stretch, shrink),
                Item::Penalty { .. } => (0.0, 0.0, 0.0),
            };
            sums.width[i + 1] = sums.width[i] + w;
            sums.stretch[i + 1] = sums.stretch[i] + y;
            sums.shrink[i + 1] = sums.shrink[i] + z;
        }
        sums
    }

    // the adjustment ratio of a line from `start` to the break at `at`
    fn ratio(&self, items: &[Item], start: usize, at: usize, width: f32) -> f32 {
        let mut natural = self.width[at] - self.width[start];
        if let Item::Penalty { width, .. } = items[at] {
            natural += width;
        }
        if natural < width {
            let stretch = self.stretch[at] - self.stretch[start];
            if stretch > 0.0 {
                (width - natural) / stretch
            } else {
                f32::INFINITY
            }
        } else if natural > width {
            let shrink = self.shrink[at] - self.shrink[start];
            if shrink > 0.0 {
                (width - natural) / shrink
            } else {
                f32::NEG_INFINITY
            }
        } else {
            0.0
        }
    }
}

// a feasible break the search can extend
struct Node {
    at: usize,
    /// The first item of the line after this break.
    start: usize,
    fitness: u8,
    demerits: f32,
    ratio: f32,
    previous: Option<usize>,
}

fn optimum(items: &[Item], sums: &Sums, width: f32, tolerance: f32) -> Option<Vec<Break>> {
    let mut nodes = vec![Node {
        at: 0,
        start: 0,
        fitness: 1,
        demerits: 0.0,
        ratio: 0.0,
        previous: None,
    }];
    let mut active = vec![0];
    for (at, item) in items.iter().enumerate() {
        let cost = match *item {
            Item::Penalty { cost, .. } if cost < FORBIDDEN => cost,
            Item::Glue { .. } if at > 0 && matches!(items[at - 1], Item::Box { .. }) => 0.0,
            _ => continue,
        };
        // the best new break for each fitness class
        let mut best: [Option<(f32, usize, f32)>; 4] = [None; 4];
        active.retain(|&a| {
            let node = &nodes[a];
            let ratio = sums.ratio(items, node.start, at, width);
            if ratio < -1.0 || cost <= FORCED {
                // an overfull line, or a forced break past this node:
                // no later break can use it either
                if ratio >= -1.0 {
                    consider(&mut best, node, a, ratio, cost, tolerance);
                }
                return false;
            }
            consider(&mut best, node, a, ratio, cost, tolerance);
            true
        });
        let start = next_start(items, at);
        for (fitness, found) in best.iter().enumerate() {
            if let Some((demerits, previous, ratio)) = *found {
                nodes.push(Node {
                    at,
                    start,
                    fitness: fitness as u8,
                    demerits,
                    ratio,
                    previous: Some(previous),
                });
                active.push(nodes.len() - 1);
            }
        }
        if active.is_empty() {
            return None;
        }
    }
    let last = items.len() - 1;
    let end = active
        .iter()
        .copied()
        .filter(|&a| nodes[a].at == last)
        .min_by(|&a, &b| nodes[a].demerits.total_cmp(&nodes[b].demerits))?;
    let mut found = Vec::new();
    let mut node = Some(end);
    while let Some(n) = node {
        if nodes[n].previous.is_some() {
            found.push(Break {
                at: nodes[n].at,
                ratio: nodes[n].ratio,
            });
        }
        node = nodes[n].previous;
    }
    found.reverse();
    Some(found)
}

fn consider(
    best: &mut [Option<(f32, usize, f32)>; 4],
    node: &Node,
    index: usize,
    ratio: f32,
    cost: f32,
    tolerance: f32,
) {
    let badness = badness(ratio);
    if badness > tolerance {
        return;
    }
    let mut demerits = (LINE_PENALTY + badness).powi(2);
    if cost >= 0.0 {
        demerits += cost * cost;
    } else if cost > FORCED {
        demerits -= cost * cost;
    }
    let fitness = fitness(ratio);
    if fitness.abs_diff(node.fitness) > 1 {
        demerits += ADJ_DEMERITS;
    }
    let total = node.demerits + demerits;
    let slot = &mut best[fitness as usize];
    if slot.is_none_or(|(d, _, _)| total < d) {
        *slot = Some((total, index, ratio.clamp(-1.0, 100.0)));
    }
}

// TeX's badness, about 100 r^3, capped at 10000
fn badness(ratio: f32) -> f32 {
    if ratio.is_infinite() {
        return 10_000.0;
    }
    (100.0 * ratio.abs().powi(3)).min(10_000.0)
}

// TeX's fitness classes: 0 tight, 1 decent, 2 loose, 3 very loose
fn fitness(ratio: f32) -> u8 {
    if ratio < -0.5 {
        0
    } else if ratio <= 0.5 {
        1
    } else if ratio <= 1.0 {
        2
    } else {
        3
    }
}

// the first item after a break that is not glue or an unforced penalty,
// since those vanish at the start of a line
fn next_start(items: &[Item], at: usize) -> usize {
    let mut i = at + 1;
    while i < items.len() {
        match items[i] {
            Item::Glue { .. } => i += 1,
            Item::Penalty { cost, .. } if cost > FORCED => i += 1,
            _ => break,
        }
    }
    i
}

fn greedy(items: &[Item], sums: &Sums, width: f32) -> Vec<Break> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut last_fit: Option<usize> = None;
    let mut at = 0;
    while at < items.len() {
        let breakable = match items[at] {
            Item::Penalty { cost, .. } => cost < FORBIDDEN,
            Item::Glue { .. } => at > 0 && matches!(items[at - 1], Item::Box { .. }),
            Item::Box { .. } => false,
        };
        if breakable {
            let forced = matches!(items[at], Item::Penalty { cost, .. } if cost <= FORCED);
            let ratio = sums.ratio(items, start, at, width);
            if ratio < -1.0 && last_fit.is_some() {
                let b = last_fit.take().expect("checked");
                found.push(Break {
                    at: b,
                    ratio: sums.ratio(items, start, b, width).clamp(-1.0, 100.0),
                });
                start = next_start(items, b);
                at = start;
                continue;
            }
            if forced || ratio < -1.0 {
                found.push(Break {
                    at,
                    ratio: if forced && ratio > 0.0 {
                        0.0
                    } else {
                        ratio.clamp(-1.0, 100.0)
                    },
                });
                start = next_start(items, at);
                last_fit = None;
            } else {
                last_fit = Some(at);
            }
        }
        at += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // words of `len` units each, separated by glue of width 1 that can
    // stretch by 1 and shrink by 0.5, ending a paragraph the TeX way
    fn paragraph(lens: &[f32]) -> Vec<Item> {
        let mut items = Vec::new();
        for (i, &len) in lens.iter().enumerate() {
            if i > 0 {
                items.push(Item::Glue {
                    width: 1.0,
                    stretch: 1.0,
                    shrink: 0.5,
                });
            }
            items.push(Item::Box { width: len });
        }
        items.push(Item::Penalty {
            width: 0.0,
            cost: FORBIDDEN,
        });
        items.push(Item::Glue {
            width: 0.0,
            stretch: FIL,
            shrink: 0.0,
        });
        items.push(Item::Penalty {
            width: 0.0,
            cost: FORCED,
        });
        items
    }

    #[test]
    fn one_short_line() {
        let items = paragraph(&[3.0, 3.0]);
        let found = breaks(&items, 20.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, items.len() - 1);
    }

    #[test]
    fn lines_fit_the_width() {
        let items = paragraph(&[4.0; 12]);
        let found = breaks(&items, 20.0);
        assert!(found.len() >= 3);
        let sums = Sums::new(&items);
        let mut start = 0;
        for b in &found {
            assert!(sums.ratio(&items, start, b.at, 20.0) >= -1.0);
            start = next_start(&items, b.at);
        }
    }

    #[test]
    fn balances_lines_where_greedy_would_not() {
        // greedy fills the first line and leaves the second very loose;
        // the optimum spreads the slack across both
        let items = paragraph(&[5.0, 5.0, 5.0, 1.0, 5.0, 5.0]);
        let width = 20.0;
        let found = breaks(&items, width);
        let sums = Sums::new(&items);
        let greedy = greedy(&items, &sums, width);
        assert_eq!(found.len(), 2);
        let worst = |bs: &[Break]| {
            bs[..bs.len() - 1]
                .iter()
                .map(|b| b.ratio.abs())
                .fold(0.0, f32::max)
        };
        assert!(worst(&found) <= worst(&greedy));
    }

    #[test]
    fn a_word_wider_than_the_line_still_breaks() {
        let items = paragraph(&[3.0, 50.0, 3.0]);
        let found = breaks(&items, 20.0);
        assert_eq!(found.last().unwrap().at, items.len() - 1);
        assert!(found.len() >= 2);
    }

    #[test]
    fn forced_breaks_are_taken() {
        let mut items = paragraph(&[3.0, 3.0]);
        items.insert(
            2,
            Item::Penalty {
                width: 0.0,
                cost: FORCED,
            },
        );
        let found = breaks(&items, 100.0);
        assert_eq!(found[0].at, 2);
    }
}
