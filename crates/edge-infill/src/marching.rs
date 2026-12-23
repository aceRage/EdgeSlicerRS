//! The Fischer-Koch S surface as a sparse pattern (`tpmsfk`): where a layer
//! cuts it, traced through a grid of squares (FillTpmsFK.cpp,
//! MarchingSquares.hpp).

use std::collections::HashMap;

use edge_geom::{Coord, Point2, UNITS_PER_MM};

/// A corner of the grid is this far from the next, in pixels, and a pixel
/// this wide in whole units: lines are made of pieces of about 0.4 mm whose
/// ends are true to 0.004 mm.
pub(crate) const WINDOW: i64 = 100;
pub(crate) const PIXEL: i64 = 4000;
/// How far the lines may be drawn from those pieces, in whole units
/// (`SCALED_SPARSE_INFILL_RESOLUTION`).
pub(crate) const TOLERANCE: f64 = 0.04 * UNITS_PER_MM;

/// Ways out of a square, as bits.
const LEFT: u8 = 1;
const DOWN: u8 = 2;
const RIGHT: u8 = 4;
const UP: u8 = 8;

pub(crate) fn fischer_koch(x: f32, y: f32, z: f32) -> f32 {
    (2.0 * x).cos() * y.sin() * z.cos()
        + (2.0 * y).cos() * z.sin() * x.cos()
        + (2.0 * z).cos() * x.sin() * y.cos()
}

/// A field over an area, `rows` by `cols` pixels, whose rings are traced
/// from corners `window` pixels apart, round where it is above a value.
pub(crate) struct Raster {
    pub rows: i64,
    pub cols: i64,
    pub window: i64,
    pub above: f32,
}

impl Raster {
    /// Where the field first comes to the value or above going from one
    /// corner of a square to the next, one pixel at a time.
    fn crossing(
        &self,
        value: &impl Fn(i64, i64) -> f32,
        from: (i64, i64),
        to: (i64, i64),
    ) -> (i64, i64) {
        let step = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
        let past = (to.0 + step.0, to.1 + step.1);
        let from = (
            from.0.clamp(0, self.rows - 1),
            from.1.clamp(0, self.cols - 1),
        );
        let past = (past.0.clamp(0, self.rows), past.1.clamp(0, self.cols));
        let mut left = (past.0 - from.0) * step.0 + (past.1 - from.1) * step.1;
        let mut first = from;
        while left > 0 {
            let half = left / 2;
            let middle = (first.0 + step.0 * half, first.1 + step.1 * half);
            if value(middle.0, middle.1) < self.above {
                first = (middle.0 + step.0, middle.1 + step.1);
                left -= half + 1;
            } else {
                left = half;
            }
        }
        // A pixel is as wide as it is: from the far side it begins one on.
        (
            first.0 + i64::from(step.0 < 0),
            first.1 + i64::from(step.1 < 0),
        )
    }

    /// The rings, each corner a row and a column; none of them closed by
    /// its first corner again. The bounds are never above.
    pub(crate) fn rings(&self, value: &impl Fn(i64, i64) -> f32) -> Vec<Vec<(i64, i64)>> {
        if self.rows <= 0 || self.cols <= 0 {
            return Vec::new();
        }
        // One corner more than the bounds have, all round, that is never above.
        let (rows, cols) = (2 + self.rows / self.window, 2 + self.cols / self.window);
        let pixel = |row: i64, col: i64| ((row - 1) * self.window, (col - 1) * self.window);
        let above: Vec<bool> = (0..rows * cols)
            .map(|at| {
                let (row, col) = pixel(at / cols, at % cols);
                (0..self.rows).contains(&row)
                    && (0..self.cols).contains(&col)
                    && value(row, col) > self.above
            })
            .collect();
        let above = |row: i64, col: i64| {
            // The last column's far side is the next row's first, never above.
            row < rows && col < cols && above[(row * cols + col) as usize]
        };
        // The ways the rings leave each square, round what is above to the
        // left: over a side whose corners go from not above to above, counted
        // from the top left down, along and up.
        let mut ways: Vec<u8> = (0..rows * cols)
            .map(|at| {
                let (row, col) = (at / cols, at % cols);
                let a = above(row, col);
                let b = above(row + 1, col);
                let c = above(row + 1, col + 1);
                let d = above(row, col + 1);
                let way = |from: bool, to: bool, way: u8| if !from && to { way } else { 0 };
                way(a, b, LEFT) | way(b, c, DOWN) | way(c, d, RIGHT) | way(d, a, UP)
            })
            .collect();
        let next = |ways: u8, came: Option<u8>| match ways {
            // Two rings pass through the square: keep to one's own.
            w if w == LEFT | RIGHT => {
                if came == Some(UP) {
                    LEFT
                } else {
                    RIGHT
                }
            }
            w if w == UP | DOWN => {
                if came == Some(RIGHT) {
                    UP
                } else {
                    DOWN
                }
            }
            w => w,
        };
        let mut rings = Vec::new();
        let mut start = 0;
        while start < ways.len() {
            if ways[start] == 0 {
                start += 1;
                continue;
            }
            let mut ring = Vec::new();
            let mut at = start;
            let mut way = next(ways[at], None);
            loop {
                ways[at] &= !way;
                let (row, col) = (at as i64 / cols, at as i64 % cols);
                let (top, left) = pixel(row, col);
                let (a, b) = ((top, left), (top + self.window, left));
                let (c, d) = (
                    (top + self.window, left + self.window),
                    (top, left + self.window),
                );
                let (from, to) = match way {
                    LEFT => (a, b),
                    DOWN => (b, c),
                    RIGHT => (c, d),
                    _ => (d, a),
                };
                ring.push(self.crossing(value, from, to));
                at = match way {
                    LEFT => at - 1,
                    DOWN => at + cols as usize,
                    RIGHT => at + 1,
                    _ => at - cols as usize,
                };
                way = next(ways[at], Some(way));
                if at == start || way == 0 {
                    break;
                }
            }
            rings.push(ring);
        }
        rings
    }
}

/// The lines of the pattern over `bounds`, as rings: each side of the
/// surface where the field is above nought, closed along the edge of the
/// bounds, which must lie outside the area. `beside` lines lie side by side.
pub(crate) fn tpms_fk(
    (low, high): (Point2, Point2),
    spacing: f64,
    density: f64,
    beside: usize,
    z: f64,
) -> Vec<Vec<Point2>> {
    if density <= 0.0 || spacing <= 0.0 {
        return Vec::new();
    }
    let period =
        f64::from(4.18f32) * spacing * beside as f64 / f64::from((density as f32).min(0.9));
    let raster = Raster {
        rows: (high.y - low.y) / PIXEL,
        cols: (high.x - low.x) / PIXEL,
        window: WINDOW,
        above: 0.0,
    };
    let turns = f64::from((2.0 * std::f64::consts::PI) as f32 / period as f32);
    let place = |(row, col): (i64, i64)| Point2 {
        x: col * PIXEL + low.x,
        y: row * PIXEL + low.y,
    };
    let value = |row: i64, col: i64| {
        let p = place((row, col));
        let turned = |at: Coord| (turns * (at as f64 / UNITS_PER_MM)) as f32;
        fischer_koch(turned(p.x), turned(p.y), (turns * z) as f32)
    };
    (raster.rings(&value).into_iter())
        .filter(|ring| ring.len() > 1)
        .map(|ring| {
            let mut ring: Vec<Point2> = ring.into_iter().map(place).collect();
            ring.push(ring[0]);
            thinned(&ring, TOLERANCE)
        })
        .collect()
}

/// A line with the points left out that it passes within `tolerance` of
/// without them (MultiPoint.cpp `_douglas_peucker`).
pub(crate) fn thinned(line: &[Point2], tolerance: f64) -> Vec<Point2> {
    let Some(&first) = line.first() else {
        return Vec::new();
    };
    let off = |p: Point2, a: Point2, b: Point2| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
        let long = dx * dx + dy * dy;
        let t = if long == 0.0 {
            0.0
        } else {
            ((px * dx + py * dy) / long).clamp(0.0, 1.0)
        };
        (px - t * dx).powi(2) + (py - t * dy).powi(2)
    };
    let mut kept = vec![first];
    let mut anchor = 0;
    let mut ends = vec![line.len() - 1];
    while let Some(&end) = ends.last() {
        let mut furthest = (0.0, anchor);
        for at in anchor + 1..end {
            let far = off(line[at], line[anchor], line[end]);
            if far > furthest.0 {
                furthest = (far, at);
            }
        }
        if furthest.0 <= tolerance * tolerance {
            if end > anchor {
                kept.push(line[end]);
            }
            anchor = end;
            ends.pop();
        } else {
            ends.push(furthest.1);
        }
    }
    kept
}

/// Joins lines whose ends meet to within a tenth of a micron: a ring cut to
/// an area is also cut at its first point, anywhere along it (FillBase.cpp
/// `join_close_ends`, at `SCALED_EPSILON`).
pub(crate) fn join_meeting_ends(mut lines: Vec<Vec<Point2>>) -> Vec<Vec<Point2>> {
    const GAP: i64 = 100;
    let end = |lines: &[Vec<Point2>], end: usize| {
        let line = &lines[end / 2];
        line[if end % 2 == 1 { line.len() - 1 } else { 0 }]
    };
    let cell = |p: Point2| (p.x.div_euclid(GAP), p.y.div_euclid(GAP));
    lines.retain(|line| line.len() >= 2);
    let count = lines.len();
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for at in 0..2 * count {
        cells.entry(cell(end(&lines, at))).or_default().push(at);
    }
    let mut gaps: Vec<(f64, usize, usize)> = Vec::new();
    for a in 0..2 * count {
        let from = end(&lines, a);
        let (x, y) = cell(from);
        for beside in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy))) {
            for &b in cells.get(&beside).into_iter().flatten() {
                let to = end(&lines, b);
                let gap = ((to.x - from.x) as f64).hypot((to.y - from.y) as f64);
                if a < b && a / 2 != b / 2 && gap <= GAP as f64 {
                    gaps.push((gap, a, b));
                }
            }
        }
    }
    if gaps.is_empty() {
        return lines;
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut partner: Vec<Option<usize>> = vec![None; 2 * count];
    let mut run: Vec<usize> = (0..count).collect();
    for (_, a, b) in gaps {
        let (of_a, of_b) = (run[a / 2], run[b / 2]);
        if partner[a].is_none() && partner[b].is_none() && of_a != of_b {
            partner[a] = Some(b);
            partner[b] = Some(a);
            for of in &mut run {
                if *of == of_a {
                    *of = of_b;
                }
            }
        }
    }
    let mut done = vec![false; count];
    let mut out = Vec::with_capacity(count);
    for from in (0..count)
        .map(|at| 2 * at)
        .chain((0..count).map(|at| 2 * at + 1))
    {
        if done[from / 2] || partner[from].is_some() {
            continue;
        }
        let mut joined: Vec<Point2> = Vec::new();
        let mut at = Some(from);
        while let Some(end) = at {
            done[end / 2] = true;
            let mut line = std::mem::take(&mut lines[end / 2]);
            if end % 2 == 1 {
                line.reverse();
            }
            let met = usize::from(joined.last() == line.first());
            joined.extend_from_slice(&line[met..]);
            at = partner[end ^ 1];
        }
        out.push(joined);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_is_traced_in_closed_rings_where_it_is_cut() {
        let bounds = (Point2::from_mm(-10.0, -5.0), Point2::from_mm(30.0, 25.0));
        let (spacing, density, z) = (0.42, 0.2, 1.4);
        let rings = tpms_fk(bounds, spacing, density, 1, z);
        assert!(rings.len() > 5, "{}", rings.len());
        let turns = std::f64::consts::TAU / (4.18 * spacing / density);
        let on_edge = |p: Point2| {
            let near = |a: i64, b: i64| (a - b).abs() <= WINDOW * PIXEL;
            near(p.x, bounds.0.x)
                || near(p.x, bounds.1.x)
                || near(p.y, bounds.0.y)
                || near(p.y, bounds.1.y)
        };
        let mut inside = 0;
        for ring in &rings {
            assert_eq!(ring.first(), ring.last());
            for &p in ring {
                assert!((bounds.0.x..=bounds.1.x).contains(&p.x));
                assert!((bounds.0.y..=bounds.1.y).contains(&p.y));
                if !on_edge(p) {
                    inside += 1;
                    let at = |mm: f64| (turns * mm) as f32;
                    let mm = |v: i64| v as f64 / UNITS_PER_MM;
                    let value = fischer_koch(at(mm(p.x)), at(mm(p.y)), at(z));
                    assert!(value.abs() < 0.02, "{value} at {p:?}");
                }
            }
        }
        assert!(inside > 200, "{inside}");
        // Two lines side by side, at twice the distance.
        let wide = tpms_fk(bounds, spacing, density, 2, z);
        assert!(wide.len() < rings.len());
    }

    #[test]
    fn lines_whose_ends_meet_are_one() {
        let p = |x: f64, y: f64| Point2::from_mm(x, y);
        // A ring cut at its first point and at the area's edge.
        let joined = join_meeting_ends(vec![
            vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0)],
            vec![p(5.0, 5.0), p(6.0, 5.0)],
            vec![p(-1.0, 1.0), p(-1.0, 0.0), p(0.0, 0.0)],
        ]);
        assert_eq!(
            joined,
            [
                vec![p(5.0, 5.0), p(6.0, 5.0)],
                vec![
                    p(-1.0, 1.0),
                    p(-1.0, 0.0),
                    p(0.0, 0.0),
                    p(1.0, 0.0),
                    p(1.0, 1.0)
                ],
            ]
        );
        // One that closes on itself is not run round again.
        let ring = vec![p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 0.0)];
        assert_eq!(join_meeting_ends(vec![ring.clone()]), [ring]);
    }
}
