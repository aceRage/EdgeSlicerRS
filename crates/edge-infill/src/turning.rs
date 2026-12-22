//! Sparse patterns whose lines turn back where they would cross
//! (`sparse_infill_strategy` at `non_crossing`), so that nothing is laid
//! twice there: grid, triangles, tri-hexagon, cubic and quarter cubic
//! (FillRectilinear.cpp `fill_surface_trapezoidal`).

use edge_geom::{Coord, Point2};

use crate::Pattern;

type Vec2 = (f64, f64);

/// Whether a pattern's lines can be laid so.
pub(crate) fn turns_back(pattern: Pattern) -> bool {
    matches!(
        pattern,
        Pattern::Grid
            | Pattern::Triangles
            | Pattern::Stars
            | Pattern::Cubic
            | Pattern::QuarterCubic
    )
}

/// How far past the fill's direction the frame lies that the rows are
/// built in.
pub(crate) fn frame_turn(pattern: Pattern) -> f64 {
    match pattern {
        Pattern::Grid | Pattern::QuarterCubic => std::f64::consts::FRAC_PI_4,
        _ => std::f64::consts::FRAC_PI_2,
    }
}

/// The least and greatest corners of a tile's worth more than `points`.
fn cover(points: impl Iterator<Item = Point2>, more: Coord) -> (Point2, Point2) {
    let (mut low, mut high) = (
        Point2 {
            x: Coord::MAX,
            y: Coord::MAX,
        },
        Point2 {
            x: Coord::MIN,
            y: Coord::MIN,
        },
    );
    for p in points {
        (low.x, low.y) = (low.x.min(p.x), low.y.min(p.y));
        (high.x, high.y) = (high.x.max(p.x), high.y.max(p.y));
    }
    low.x -= more;
    low.y -= more;
    high.x += more;
    high.y += more;
    (low, high)
}

fn below(at: f64, step: f64) -> Coord {
    (at / step).floor() as Coord
}

fn above(at: f64, step: f64) -> Coord {
    (at / step).ceil() as Coord
}

/// The rows of a pattern over `outline`, in a frame about the object's
/// middle, [`frame_turn`] on from the fill's direction. `line` is the
/// spacing of its lines and `z` the layer's height, both in units.
pub(crate) fn rows(
    pattern: Pattern,
    outline: &[Point2],
    line: Coord,
    density: f64,
    z: f64,
    layer: usize,
) -> Vec<Vec<Point2>> {
    if outline.is_empty() || line <= 0 || density <= 0.0 {
        return Vec::new();
    }
    let apart = 2.0 * line as f64 / density;
    let odd = layer % 2 == 1;
    // Odd layers of the two square patterns are the even ones mirrored
    // across the diagonal, which keeps their lines in place.
    let mirrored = |p: Point2| Point2 { x: p.y, y: p.x };
    match pattern {
        Pattern::Grid => {
            let period = (apart * std::f64::consts::SQRT_2) as Coord;
            let over = cover(
                (outline.iter()).map(|p| if odd { mirrored(*p) } else { *p }),
                period,
            );
            let mut rows = grid(over, period, line);
            if odd {
                for p in rows.iter_mut().flatten() {
                    *p = mirrored(*p);
                }
            }
            rows
        }
        Pattern::QuarterCubic => {
            let period = (line as f64 / density) as Coord * 4;
            let over = cover(
                (outline.iter()).map(|p| if odd { mirrored(*p) } else { *p }),
                period,
            );
            quarter_cubic(over, period, line, z, odd)
        }
        _ => {
            // Turned a third of a turn on every layer.
            let period = (apart * 3f64.sqrt()) as Coord;
            let angle = (layer % 3) as f64 * 2.0 * std::f64::consts::PI / 3.0;
            let turn = |p: Point2, angle: f64| {
                let (sin, cos) = angle.sin_cos();
                let (x, y) = (p.x as f64, p.y as f64);
                Point2 {
                    x: (cos * x - sin * y).round() as Coord,
                    y: (cos * y + sin * x).round() as Coord,
                }
            };
            let over = cover(outline.iter().map(|p| turn(*p, -angle)), period);
            let mut rows = match pattern {
                Pattern::Triangles => triangles(over, period, line),
                Pattern::Stars => stars(over, period, line),
                _ => cubic(over, period, line, z),
            };
            if !layer.is_multiple_of(3) {
                for p in rows.iter_mut().flatten() {
                    *p = turn(*p, angle);
                }
            }
            rows
        }
    }
}

/// Rows of trapezoids, every other one upside down, that touch along
/// their flat stretches.
fn grid((low, high): (Point2, Point2), period: Coord, line: Coord) -> Vec<Vec<Point2>> {
    let rise = (0.5 * period as f64 - line as f64) as Coord;
    let (half, pitch) = (line / 2, period / 2);
    let tiles = below(low.x as f64, period as f64) - 1..above(high.x as f64, period as f64) + 1;
    let row: Vec<Point2> = tiles
        .flat_map(|tile| {
            let x = tile * period;
            [
                (x, half),
                (x + half, half),
                (x + half + rise, half + rise),
                (x + half + rise + line, half + rise),
                (x + period - half, half),
            ]
        })
        .map(|(x, y)| Point2 { x, y })
        .collect();
    let numbers = below(low.y as f64, pitch as f64) - 1..=above(high.y as f64, pitch as f64) + 1;
    numbers
        .map(|number| {
            (row.iter())
                .map(|p| Point2 {
                    x: p.x,
                    y: number * pitch + if number % 2 == 0 { p.y } else { pitch - p.y },
                })
                .collect()
        })
        .collect()
}

/// Straight lines, and between each two a row of trapezoids.
fn triangles((low, high): (Point2, Point2), period: Coord, line: Coord) -> Vec<Vec<Point2>> {
    let flat = (2.0 / 3f64.sqrt() * line as f64) as Coord;
    let tall = (0.5 * 3f64.sqrt() * period as f64) as Coord;
    let (first, last) = (
        below(low.x as f64, period as f64) - 1,
        above(high.x as f64, period as f64) + 1,
    );
    let row: Vec<Point2> = (first..last)
        .flat_map(|tile| {
            let x = tile * period;
            [
                (x + flat / 2, line),
                (x + period / 2 - flat / 2, tall - line),
                (x + period / 2 + flat / 2, tall - line),
                (x + period - flat / 2, line),
                (x + period, line),
            ]
        })
        .map(|(x, y)| Point2 { x, y })
        .collect();
    let numbers = below(low.y as f64, tall as f64) - 1..=above(high.y as f64, tall as f64) + 1;
    numbers
        .flat_map(|number| {
            let y = number * tall;
            let base = [first, last]
                .map(|tile| Point2 {
                    x: tile * period,
                    y,
                })
                .to_vec();
            let row = (row.iter())
                .map(|p| Point2 {
                    x: p.x,
                    y: y + if number % 2 == 0 { p.y } else { tall - p.y },
                })
                .collect();
            [base, row]
        })
        .collect()
}

/// Rows of cut-off triangles and their mirror images, hexagons between.
fn stars((low, high): (Point2, Point2), period: Coord, line: Coord) -> Vec<Vec<Point2>> {
    let hexagon = (0.5 * 3f64.sqrt() * period as f64) as Coord;
    let triangle = hexagon / 2;
    let half = line / 2;
    let chamfer = (3f64.sqrt() * half as f64) as Coord;
    let foot = (half as f64 / 3f64.sqrt()) as Coord;
    let up = triangle - (2 * triangle) / 3;
    let tiles = below(low.x as f64, period as f64) - 1..above(high.x as f64, period as f64) + 1;
    // The reference starts a tile half a period back and moves the row on
    // by as much.
    let row: Vec<Point2> = tiles
        .flat_map(|tile| {
            let x = tile * period - period / 2;
            [
                (x, hexagon),
                (x + period / 4 - line, hexagon),
                (x + period / 4 + half, hexagon - chamfer),
                (x + period / 2 - foot, triangle + half),
                (x + period / 2 + foot, triangle + half),
                (x + (period * 3) / 4 - half, hexagon - chamfer),
                (x + (period * 3) / 4 + line, hexagon),
            ]
        })
        .map(|(x, y)| Point2 { x, y })
        .collect();
    let numbers = below((low.y - up) as f64, hexagon as f64) - 1
        ..=above((high.y - up) as f64, hexagon as f64) + 1;
    numbers
        .flat_map(|number| {
            let y = number * hexagon + up;
            let along = if number % 2 == 0 { 1 } else { 2 } * (period / 2);
            [false, true].map(|mirrored| {
                (row.iter())
                    .map(|p| Point2 {
                        x: p.x + along,
                        y: y + if mirrored { hexagon - p.y } else { p.y },
                    })
                    .collect()
            })
        })
        .collect()
}

/// The upper of the two lines in a band `h` high of the cubic pattern,
/// over one period, from the crossing `tau` up at its start to the one at
/// its end: up a slanted line, round it, along the straight one, and down.
fn cubic_level(tau: f64, h: f64, period: f64, line: f64) -> Vec<Vec2> {
    let s3 = 3f64.sqrt();
    let cut = (tau - 0.5 * line).min(h - line).max(0.0) + line;
    let flat = h.min(h + cut - 2.0 * line);
    let x2 = (h - tau) / s3 + line;
    let x3 = (h + tau) / s3 - line;
    // Slope and height of the rising line, its chamfer, the straight one,
    // and the falling chamfer and line.
    let lines: [Vec2; 5] = [
        (s3, tau),
        (1.0 / s3, h - x2 / s3),
        (0.0, flat),
        (-1.0 / s3, h + x3 / s3),
        (-s3, tau + s3 * period),
    ];
    let height = |x: f64| {
        (lines.iter())
            .map(|(slope, at)| slope * x + at)
            .fold(f64::MAX, f64::min)
            .max(cut)
    };
    let mut xs = Vec::new();
    for (at, a) in lines.iter().enumerate() {
        if a.0 != 0.0 {
            xs.push((cut - a.1) / a.0);
        }
        for b in &lines[at + 1..] {
            xs.push((b.1 - a.1) / (a.0 - b.0));
        }
    }
    xs.retain(|x| *x > 1.0 && *x < period - 1.0);
    xs.extend([0.0, period]);
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|b, a| *b - *a < 1.0);
    let mut level: Vec<Vec2> = Vec::new();
    for x in xs {
        let p = (x, height(x));
        if let [.., a, b] = level[..] {
            let slope = |a: Vec2, b: Vec2| (b.1 - a.1) / (b.0 - a.0);
            if (slope(a, b) - slope(b, p)).abs() < 1e-4 {
                level.pop();
            }
        }
        level.push(p);
    }
    level
}

fn cubic((low, high): (Point2, Point2), period: Coord, line: Coord, z: f64) -> Vec<Vec<Point2>> {
    let (period, line) = (period as f64, line as f64);
    let h = 0.5 * 3f64.sqrt() * period;
    let shift = 0.5f64.sqrt() * z;
    let tau = (-3.0 * shift).rem_euclid(h);
    let start = (-2.0 * shift).rem_euclid(2.0 * h);
    let mut lower = cubic_level(h - tau, h, period, line);
    for p in &mut lower {
        p.1 = h - p.1;
    }
    let levels = [lower, cubic_level(tau, h, period, line)];
    let mut rows = Vec::new();
    for number in below(low.y as f64 - start, h) - 1..=above(high.y as f64 - start, h) + 1 {
        let along = if number % 2 == 0 { 0.0 } else { 0.5 * period };
        let base = start + number as f64 * h - tau;
        let first = below(low.x as f64 - along, period) - 1;
        for level in &levels {
            let mut row = Vec::new();
            for tile in first..=above(high.x as f64 - along, period) {
                // Each tile but the first starts where the last one ended.
                for p in &level[usize::from(tile != first)..] {
                    row.push(Point2 {
                        x: (along + tile as f64 * period + p.0).round() as Coord,
                        y: (base + p.1).round() as Coord,
                    });
                }
            }
            rows.push(row);
        }
    }
    rows
}

/// How far the lines of one direction of the quarter cubic pattern lie to
/// either side of their middle at this height.
fn quarter_shift(z: f64, part: f64, period: Coord, least: Coord) -> Coord {
    let raw = (std::f64::consts::FRAC_1_SQRT_2 * (z + part * period as f64 * 2.0)) as Coord
        % period.max(1);
    raw.min(period - raw).min(period / 2 - least).max(least)
}

fn quarter_cubic(
    (low, high): (Point2, Point2),
    period: Coord,
    line: Coord,
    z: f64,
    mirrored: bool,
) -> Vec<Vec<Point2>> {
    let cos45 = 0.5f64.sqrt();
    let a = quarter_shift(z, 0.0, period, line / 2) as f64;
    let b = quarter_shift(z, 0.5, period, line / 2) as f64;
    let (p, line) = (period as f64, line as f64);
    // Where two lines of a pair lie too close for both to be cut, the
    // crossings on one move up and those on the other down.
    let push = |shift: f64| {
        0.5 * ((line - 2.0 * shift * cos45).max(0.0) - (line - (p - 2.0 * shift) * cos45).max(0.0))
    };
    let (push_a, push_b) = (push(a), push(b));
    let staircase = |first: i32| -> Vec<Vec2> {
        [
            (-1.0, first, false),
            (-1.0, first + 1, true),
            (1.0, first + 1, false),
            (1.0, first + 2, true),
        ]
        .into_iter()
        .flat_map(|(side, number, peak)| {
            let v_side = if number % 2 == 1 { 1.0 } else { -1.0 };
            let u = side * a;
            let v = v_side * b + f64::from(number / 2) * p;
            let moved = v_side * push_b - side * push_a;
            let half = 0.5 * line + if peak { -moved } else { moved };
            let x = cos45 * (u + v);
            let y = cos45 * (v - u) + moved + if peak { -0.5 } else { 0.5 } * line;
            [(x - half, y), (x + half, y)]
        })
        .collect()
    };
    let levels = [staircase(0), staircase(1)];
    let step = cos45 * p;
    let mut rows = Vec::new();
    for number in below(-step - high.y as f64, step)..=above(2.0 * step - low.y as f64, step) {
        let offset = number as f64 * step;
        let tiles = below(low.x as f64 - offset, 2.0 * step) - 1
            ..=above(high.x as f64 - offset, 2.0 * step) + 1;
        for level in &levels {
            let mut row: Vec<Point2> = Vec::new();
            for tile in tiles.clone() {
                for bend in level {
                    let x = (offset + bend.0 + 2.0 * tile as f64 * step).round() as Coord;
                    let y = (bend.1 - offset).round() as Coord;
                    let point = if mirrored {
                        Point2 { x: y, y: x }
                    } else {
                        Point2 { x, y }
                    };
                    // On a short stretch the two bends meet.
                    if row.last().is_none_or(|last| {
                        (point.x - last.x).abs().max((point.y - last.y).abs()) > 100
                    }) {
                        row.push(point);
                    }
                }
            }
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: Coord = 400_000;

    fn square() -> [Point2; 4] {
        [(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)].map(|(x, y)| Point2::from_mm(x, y))
    }

    #[test]
    fn a_grids_rows_are_trapezoids_that_meet_back_to_back() {
        // Lines 0.4 mm wide at 20 %: 4 mm apart, so 5.656854 along x.
        let rows = rows(Pattern::Grid, &square(), LINE, 0.2, 0.0, 0);
        let row = (rows.iter())
            .find(|row| row.contains(&Point2 { x: 0, y: 200_000 }))
            .unwrap();
        let at = row
            .iter()
            .position(|p| *p == Point2 { x: 0, y: 200_000 })
            .unwrap();
        // Up by half a period less a line, 2.428427 mm, at 45 degrees.
        assert_eq!(
            row[at..at + 5],
            [
                (0, 200_000),
                (200_000, 200_000),
                (2_628_427, 2_628_427),
                (3_028_427, 2_628_427),
                (5_456_854, 200_000)
            ]
            .map(|(x, y)| Point2 { x, y })
        );
        // The row above comes down to a line's width over it there.
        assert!(rows.iter().flatten().any(|p| *p
            == Point2 {
                x: 2_628_427,
                y: 3_028_427
            }));
        // On an odd layer the same, x for y.
        let odd = super::rows(Pattern::Grid, &square(), LINE, 0.2, 0.0, 1);
        assert!(odd.iter().flatten().any(|p| *p
            == Point2 {
                x: 3_028_427,
                y: 2_628_427
            }));
    }

    /// Whether two stretches cross, ends and touching aside.
    fn cross(a: [Point2; 2], b: [Point2; 2]) -> bool {
        let side = |o: Point2, p: Point2, q: Point2| {
            i128::from(p.x - o.x) * i128::from(q.y - o.y)
                - i128::from(p.y - o.y) * i128::from(q.x - o.x)
        };
        let apart = |[p, q]: [Point2; 2], c: [Point2; 2]| {
            (side(p, q, c[0]).signum() * side(p, q, c[1]).signum()) < 0
        };
        apart(a, b) && apart(b, a)
    }

    #[test]
    fn no_line_crosses_another_and_the_sparse_fill_is_as_dense_as_asked() {
        for pattern in [
            Pattern::Grid,
            Pattern::Triangles,
            Pattern::Stars,
            Pattern::Cubic,
            Pattern::QuarterCubic,
        ] {
            assert!(turns_back(pattern));
            for layer in 0..6 {
                let z = (0.3 + 0.7 * layer as f64) * edge_geom::UNITS_PER_MM;
                let rows = rows(pattern, &square(), LINE, 0.2, z, layer);
                let parts: Vec<[Point2; 2]> = (rows.iter())
                    .flat_map(|row| row.windows(2).map(|pair| [pair[0], pair[1]]))
                    .collect();
                for (at, a) in parts.iter().enumerate() {
                    assert!(
                        parts[at + 1..].iter().all(|b| !cross(*a, *b)),
                        "{pattern:?} {layer}"
                    );
                }
                // Length over the square times the width of a line, less
                // what is saved where two would cross.
                let area = edge_geom::ExPolygon {
                    contour: edge_geom::Polygon {
                        points: square().to_vec(),
                    },
                    holes: Vec::new(),
                };
                let length: f64 = (edge_clip::clip_lines(&rows, &[area]).unwrap().iter())
                    .flat_map(|line| line.windows(2))
                    .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64))
                    .sum();
                let share = length * LINE as f64 / (30.0 * edge_geom::UNITS_PER_MM).powi(2);
                assert!(
                    (0.16..0.215).contains(&share),
                    "{pattern:?} {layer}: {share}"
                );
            }
        }
        assert!(!turns_back(Pattern::Gyroid));
    }
}
