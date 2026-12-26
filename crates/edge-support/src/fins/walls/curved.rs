//! Rows under an underside that slopes several ways, as a cone's does: each
//! straight down the slope where it starts at the free edge
//! (`curved_rows`).

use std::collections::HashMap;

use edge_geom::{Coord, ExPolygon};

use super::regions::{Rise, Step, sides, steps};
use super::{
    EPSILON, Line, SupportError, Vec2, distance, dot, in_mm, length, less, long, placed, plus,
    times,
};

/// An edge faces uphill when the way out of the region is within so many
/// degrees of the way the underside rises there (`CURVED_RIM_MAX_DEG`).
const RIM_MOST: f64 = 45.0;
/// A row ends where the slope under it has turned so far from its own way,
/// in degrees (`CURVED_ROW_MAX_TURN_DEG`).
const TURN_MOST: f64 = 60.0;
/// No point of an arc is further than this off a true one, a hundredth of a
/// millimetre.
pub(super) const TOLERANCE: Coord = 10_000;

/// The way an underside rises at any place: that of the nearest piece of
/// the part's edge, which are kept in square cells to find it.
struct Ways<'a> {
    slope: &'a [Rise],
    cells: HashMap<(i64, i64), Vec<usize>>,
    low: (i64, i64),
    high: (i64, i64),
}

impl<'a> Ways<'a> {
    /// In mm.
    const CELL: f64 = 2.0;

    fn cell(at: Vec2) -> (i64, i64) {
        let of = |at: f64| (at / Self::CELL).floor() as i64;
        (of(at[0]), of(at[1]))
    }

    fn new(slope: &'a [Rise]) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        let (mut low, mut high) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
        for (index, rise) in slope.iter().enumerate() {
            let cell = Self::cell(rise.at);
            low = (low.0.min(cell.0), low.1.min(cell.1));
            high = (high.0.max(cell.0), high.1.max(cell.1));
            cells.entry(cell).or_default().push(index);
        }
        Self {
            slope,
            cells,
            low,
            high,
        }
    }

    fn up(&self, at: Vec2) -> Vec2 {
        let (x, y) = Self::cell(at);
        let furthest = (x - self.low.0)
            .max(self.high.0 - x)
            .max(y - self.low.1)
            .max(self.high.1 - y)
            .max(0);
        // The nearest, and of two as near the first.
        let mut best = (f64::MAX, usize::MAX);
        for ring in 0..=furthest {
            if best.0.sqrt() < (ring - 1).max(0) as f64 * Self::CELL {
                break;
            }
            let mut look = |cell: (i64, i64)| {
                for index in self.cells.get(&cell).into_iter().flatten() {
                    let off = less(self.slope[*index].at, at);
                    let off = (dot(off, off), *index);
                    if off < best {
                        best = off;
                    }
                }
            };
            for along in -ring..=ring {
                look((x + along, y - ring));
                if ring > 0 {
                    look((x + along, y + ring));
                }
                if along.abs() < ring {
                    look((x - ring, y + along));
                    look((x + ring, y + along));
                }
            }
        }
        self.slope.get(best.1).map_or([0.0; 2], |rise| rise.up)
    }
}

/// Where rows start: along the runs of `area`'s outline that face uphill,
/// no further apart than `spacing`, each in the middle of its share.
fn starts(area: &[ExPolygon], ways: &Ways<'_>, spacing: f64) -> Vec<Vec2> {
    let facing = RIM_MOST.to_radians().cos();
    let mut found = Vec::new();
    let mut finish = |run: &mut Vec<&Step>| {
        let all: f64 = run.iter().map(|step| step.long).sum();
        if all > EPSILON {
            let count = (all / spacing - EPSILON).ceil().max(1.0) as usize;
            let (mut at, mut done) = (0, 0.0);
            for share in 0..count {
                let target = all * (share as f64 + 0.5) / count as f64;
                while at + 1 < run.len() && done + run[at].long < target {
                    done += run[at].long;
                    at += 1;
                }
                let step = run[at];
                let part = ((target - done) / step.long).clamp(0.0, 1.0);
                found.push(plus(step.from, times(less(step.to, step.from), part)));
            }
        }
        run.clear();
    };
    for (ring, hole) in area.iter().flat_map(sides) {
        let steps: Vec<(Step, bool)> = steps(ring, hole)
            .map(|step| {
                let middle = times(plus(step.from, step.to), 0.5);
                let up = dot(step.out, ways.up(middle)) > facing;
                (step, up)
            })
            .collect();
        // From after a step that does not face uphill on, so that no run is
        // cut in two.
        let start = steps.iter().position(|(_, up)| !up).map_or(0, |at| at + 1);
        let mut run = Vec::new();
        for index in 0..steps.len() {
            let (step, up) = &steps[(start + index) % steps.len()];
            if *up {
                run.push(step);
            } else {
                finish(&mut run);
            }
        }
        finish(&mut run);
    }
    found
}

/// A row, its low end first, and the way the underside rises where it
/// starts at the free edge.
struct Row {
    line: [Vec2; 2],
    up: Vec2,
}

/// Rows within `area`, no further apart than `spacing` along the free edge.
/// Where they run together, as toward a cone's tip, each ends half the
/// spacing short of one kept before it, and two that meet head on end
/// `head_on` apart. They are kept in a halving order, the first, one in the
/// middle, one in each half, so that those that reach far in are spread
/// evenly. Each begins at its low end, which faces the part.
pub(super) fn rows(
    slope: &[Rise],
    area: &[ExPolygon],
    spacing: f64,
    head_on: f64,
    shortest: f64,
) -> Result<Vec<Line>, SupportError> {
    let mut bounds: Option<(Vec2, Vec2)> = None;
    for at in super::corners(area) {
        let (low, high) = bounds.unwrap_or((at, at));
        bounds = Some((
            [low[0].min(at[0]), low[1].min(at[1])],
            [high[0].max(at[0]), high[1].max(at[1])],
        ));
    }
    let (Some((low, high)), false) = (bounds, slope.is_empty()) else {
        return Ok(Vec::new());
    };
    let ways = Ways::new(slope);
    let reach = length(less(high, low)) + 2.0;
    let turned = TURN_MOST.to_radians().cos();
    // Each down the slope from where it starts, to where it leaves the area
    // or the slope has turned from it.
    let mut rows = Vec::new();
    for start in starts(area, &ways, spacing) {
        let up = ways.up(start);
        let line = vec![
            placed(plus(start, up)),
            placed(less(start, times(up, reach))),
        ];
        let mut nearest: Option<(f64, [Vec2; 2])> = None;
        for piece in edge_clip::clip_lines(&[line], area)? {
            let (Some(first), Some(last)) = (piece.first(), piece.last()) else {
                continue;
            };
            let (first, last) = (in_mm(*first), in_mm(*last));
            let off = [first, last].map(|end| length(less(end, start)));
            let near = off[0].min(off[1]);
            if near < nearest.map_or(1.0, |nearest| nearest.0) {
                let ends = if off[1] < off[0] {
                    [last, first]
                } else {
                    [first, last]
                };
                nearest = Some((near, ends));
            }
        }
        let Some((_, [rim, low])) = nearest else {
            continue;
        };
        let whole = length(less(low, rim));
        if whole < shortest {
            continue;
        }
        let way = times(less(low, rim), 1.0 / whole);
        let end = (1..)
            .map(|half| 0.5 * f64::from(half))
            .take_while(|along| *along < whole)
            .find(|along| dot(ways.up(plus(rim, times(way, *along))), up) < turned)
            .unwrap_or(whole);
        if end >= shortest {
            let low = plus(rim, times(way, end));
            rows.push(Row {
                line: [low, rim],
                up,
            });
        }
    }

    let bits = usize::BITS - rows.len().saturating_sub(1).leading_zeros();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    if bits > 0 {
        order.sort_by_key(|index| index.reverse_bits() >> (usize::BITS - bits));
    }
    let mut kept: Vec<Option<Line>> = vec![None; rows.len()];
    for index in order {
        let row = &rows[index];
        let mut line: Line = row.line.map(placed).to_vec();
        let mut taken = Vec::new();
        for (other, line) in rows.iter().zip(&kept) {
            if let Some(line) = line {
                let apart = match dot(other.up, row.up) < -0.7 {
                    true => head_on,
                    false => 0.5 * spacing,
                };
                taken.extend(edge_clip::thicken_round(
                    [line.as_slice()],
                    distance(apart) as i64,
                    TOLERANCE,
                )?);
            }
        }
        if !taken.is_empty() {
            let rim = line[1];
            let at_rim = |point: Option<&edge_geom::Point2>| {
                point.is_some_and(|point| length(less(in_mm(*point), in_mm(rim))) < 0.01)
            };
            let left = edge_clip::lines_outside(
                std::slice::from_ref(&line),
                &edge_clip::union_ex(&taken)?,
            )?;
            // What is left at its rim, straight from the new low end.
            let low = left.iter().find_map(|piece| {
                let (first, last) = (piece.first(), piece.last());
                if at_rim(first) {
                    last.copied()
                } else if at_rim(last) {
                    first.copied()
                } else {
                    None
                }
            });
            let Some(low) = low else {
                continue;
            };
            line = vec![low, rim];
        }
        if long(&line) >= shortest {
            kept[index] = Some(line);
        }
    }
    Ok(kept.into_iter().flatten().collect())
}
