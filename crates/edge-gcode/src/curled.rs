//! Where the edges of a layer are expected to curl up, so that what is laid
//! over them next goes slower (`slowdown_for_curled_perimeters`).
//!
//! Follows the reference's estimate (Support/SupportSpotsGenerator.cpp
//! `estimate_malformations`, `estimate_curled_up_height`) and its use
//! (GCode/ExtrusionProcessor.hpp `estimate_extrusion_quality`,
//! `artificial_distance_to_curled_lines`). Each piece of an outer wall that
//! reaches out past the outer wall beneath it, by a fifth of its width up to
//! a little more than all of it, curls up: more the further it reaches, and
//! more again round a convex bend, where the cooling line pulls its outer
//! edge in. What curled beneath a piece shows through it, less three
//! quarters of a layer.
//!
//! Two things are done as the reference means them, not as it has them. The
//! lengths its curvature goes by are off by one piece
//! (`estimate_points_properties` steps from a point to the one before it by
//! the length of the piece before that), so on a wall of uneven pieces it
//! looks for the bend in the wrong place. And it takes in a piece of no
//! length at every wall's start, with the start's own curvature, which puts
//! a curl wherever a wall happens to start on a corner.

use std::f64::consts::PI;

use edge_extrusion::{Flow, Role};
use edge_geom::{Point2, unscaled};

use crate::Layer;
use crate::overhang::Below;

/// `EPSILON` (libslic3r.h).
const EPSILON: f64 = 1e-4;
/// The longest piece a wall is taken in, in mm (`Params::bridge_distance`).
const LONGEST: f64 = 16.0;
/// The shares of a wall's width it curls between
/// (`malformation_distance_factors`).
const CURLS: (f64, f64) = (0.2, 1.1);
/// The most a piece curls up, in layers (`max_curled_height_factor`).
const MOST: f64 = 10.0;
/// What is not worth slowing for, in mm (`curling_tolerance_limit`).
const TOLERANCE: f64 = 0.1;
/// The lengths of wall its curvature is looked for over, in mm.
const WINDOWS: [f64; 3] = [3.0, 9.0, 16.0];

/// A stretch of wall and how far it stands up above its layer, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    a: (f64, f64),
    b: (f64, f64),
    pub(crate) height: f64,
}

impl Piece {
    /// Distance in mm from a point to the piece.
    fn from(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        let along =
            (((x - self.a.0) * dx + (y - self.a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - self.a.0 - along * dx).hypot(y - self.a.1 - along * dy)
    }
}

/// The pieces of a layer, found by where they are.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pieces {
    pieces: Vec<Piece>,
    min: (f64, f64),
    columns: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

/// Side of a cell of [`Pieces`], in mm.
const CELL: f64 = 2.0;

impl Pieces {
    fn new(pieces: Vec<Piece>) -> Self {
        if pieces.is_empty() {
            return Self::default();
        }
        let (mut min, mut max) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for piece in &pieces {
            min = (
                min.0.min(piece.a.0.min(piece.b.0)),
                min.1.min(piece.a.1.min(piece.b.1)),
            );
            max = (
                max.0.max(piece.a.0.max(piece.b.0)),
                max.1.max(piece.a.1.max(piece.b.1)),
            );
        }
        let columns = ((max.0 - min.0) / CELL) as usize + 1;
        let rows = ((max.1 - min.1) / CELL) as usize + 1;
        let mut found = Self {
            pieces: Vec::new(),
            min,
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
        };
        for (index, piece) in pieces.iter().enumerate() {
            found.over(piece.a, piece.b, 0.0, |cell| cell.push(index as u32));
        }
        found.pieces = pieces;
        found
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The columns and rows of the cells the line from `a` to `b` goes
    /// through, with those up to `by` mm to either side.
    fn cells(&self, a: (f64, f64), b: (f64, f64), by: f64) -> impl Iterator<Item = usize> + use<> {
        let (min, columns, rows) = (self.min, self.columns, self.rows);
        let cell = |at: f64, from: f64| ((at - from) / CELL).floor();
        let clamp = move |low: f64, high: f64, count: usize| {
            let low = low.max(0.0);
            let high = high.min(count as f64 - 1.0);
            // Off the grid altogether there is nothing.
            if low > high {
                0..0
            } else {
                low as usize..high as usize + 1
            }
        };
        let across = clamp(
            cell(a.1.min(b.1) - by, min.1),
            cell(a.1.max(b.1) + by, min.1),
            rows,
        );
        across.flat_map(move |row| {
            // Where the line is within the row, which a long slanting one
            // is over a few columns alone.
            let (low, high) = (
                min.1 + row as f64 * CELL - by,
                min.1 + (row + 1) as f64 * CELL + by,
            );
            let rise = b.1 - a.1;
            let (from, to) = if rise.abs() < 1e-9 {
                (0.0, 1.0)
            } else {
                let (from, to) = ((low - a.1) / rise, (high - a.1) / rise);
                (from.min(to).max(0.0), from.max(to).min(1.0))
            };
            let run = b.0 - a.0;
            let (left, right) = (a.0 + from * run, a.0 + to * run);
            clamp(
                cell(left.min(right) - by - 1e-6, min.0),
                cell(left.max(right) + by + 1e-6, min.0),
                columns,
            )
            .map(move |column| row * columns + column)
        })
    }

    fn over(&mut self, a: (f64, f64), b: (f64, f64), by: f64, mut then: impl FnMut(&mut Vec<u32>)) {
        for cell in self.cells(a, b, by) {
            then(&mut self.cells[cell]);
        }
    }

    /// The pieces near a line, each once, in order.
    fn near(&self, a: (f64, f64), b: (f64, f64), by: f64) -> Vec<&Piece> {
        let mut found: Vec<u32> = (self.cells(a, b, by))
            .flat_map(|cell| self.cells[cell].iter().copied())
            .collect();
        found.sort_unstable();
        found.dedup();
        (found.into_iter())
            .map(|index| &self.pieces[index as usize])
            .collect()
    }

    /// The nearest piece to a point and how far it is, if it is no further
    /// than `limit` mm.
    fn nearest(&self, x: f64, y: f64, limit: f64) -> Option<(f64, &Piece)> {
        let mut best: Option<(f64, &Piece)> = None;
        for piece in self.near((x, y), (x, y), limit) {
            let away = piece.from(x, y);
            if away <= limit && best.is_none_or(|(least, _)| away < least) {
                best = Some((away, piece));
            }
        }
        best
    }

    /// Where the line from `a` to `b` crosses the pieces, as shares of its
    /// length, in order.
    fn crossings(&self, a: (f64, f64), b: (f64, f64)) -> Vec<f64> {
        let v1 = (b.0 - a.0, b.1 - a.1);
        let mut found: Vec<f64> = (self.near(a, b, 0.0).into_iter())
            .filter_map(|piece| {
                let v2 = (piece.b.0 - piece.a.0, piece.b.1 - piece.a.1);
                let denom = v1.0 * v2.1 - v1.1 * v2.0;
                if denom.abs() < EPSILON {
                    return None;
                }
                let v12 = (a.0 - piece.a.0, a.1 - piece.a.1);
                let along = (v2.0 * v12.1 - v2.1 * v12.0) / denom;
                let across = (v1.0 * v12.1 - v1.1 * v12.0) / denom;
                ((0.0..=1.0).contains(&along) && (0.0..=1.0).contains(&across)).then_some(along)
            })
            .collect();
        found.sort_by(f64::total_cmp);
        found
    }

    /// How much further out over the layer beneath than it is a line `width`
    /// mm wide on a layer of `height` counts, in mm, for the curled edges
    /// it goes over from `a` to `b` (`artificial_distance_to_curled_lines`).
    /// They count up to ten widths from the line's middle, the less the
    /// further off they are.
    pub(crate) fn shift(&self, a: (f64, f64), b: (f64, f64), width: f32, height: f64) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let limit = 10.0 * f64::from(width);
        let middle = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
        let near: Vec<(f64, &Piece)> = (self.near(middle, middle, limit).into_iter())
            .map(|piece| (piece.from(middle.0, middle.1), piece))
            .filter(|(away, _)| *away <= limit)
            .collect();
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        // "If by accident, there is small curled line near the middle of
        // this long line the whole segment gets slower unnecesarily": over
        // 2 mm, the curled lines beside it have to come to two fifths of
        // its length.
        if length > 2.0 {
            let way = ((b.0 - a.0) / length, (b.1 - a.1) / length);
            let beside: f64 = near
                .iter()
                .map(|(_, piece)| {
                    let local = |at: (f64, f64)| {
                        let (x, y) = (at.0 - a.0, at.1 - a.1);
                        (x * way.0 + y * way.1, y * way.0 - x * way.1)
                    };
                    let (from, to) = (local(piece.a), local(piece.b));
                    let (mut start, mut end) = (0.0f64, 1.0f64);
                    for (from, to, low, high) in
                        [(from.0, to.0, 0.0, length), (from.1, to.1, -limit, limit)]
                    {
                        let run = to - from;
                        if run.abs() < 1e-12 {
                            if from < low || from > high {
                                return 0.0;
                            }
                            continue;
                        }
                        let (at_low, at_high) = ((low - from) / run, (high - from) / run);
                        start = start.max(at_low.min(at_high));
                        end = end.min(at_low.max(at_high));
                    }
                    (end - start).max(0.0) * (to.0 - from.0).abs()
                })
                .sum();
            if beside < 0.4 * length {
                return 0.0;
            }
        }
        (near.iter())
            .map(|(away, piece)| {
                let share = 1.0 - away / limit;
                (f64::from(width) * share * share * (piece.height / (height * MOST))) as f32
            })
            .fold(0.0, f32::max)
    }
}

/// How far a piece of wall stands up (`estimate_curled_up_height`), where it
/// reaches `out` mm past the wall beneath, which stands up by `beneath`.
fn height(out: f64, curvature: f64, layer: f64, width: f64, beneath: f64) -> f64 {
    let mut up = 0.0;
    if out.abs() < 3.0 * width {
        up = (beneath - layer * 0.75).max(0.0);
    }
    if out > CURLS.0 * width && out < CURLS.1 * width {
        // The floating edge shrinks back to the round shape of the nozzle.
        let swelling = (layer + out) / 2.0;
        up += ((swelling - layer) / 2.0).max(0.0);
        // "On convex turns, there is larger tension on the floating edge".
        if curvature > 0.01 {
            let anchored = (1.0 / curvature / 100.0).sqrt() * width;
            up += (out * out - anchored * anchored).max(0.0).sqrt();
        }
        up = up.min(MOST * layer);
    }
    up
}

/// A wall as it is measured (`estimate_points_properties`): its own points,
/// where it crosses the walls `beneath`, and every [`LONGEST`] mm of a long
/// line, each with the curvature there, in 1/mm, positive where the wall
/// turns left: on a circle half of 1 / radius, which is what the estimate
/// was made for.
fn annotated(path: &[(f64, f64)], beneath: &Pieces, width: f64) -> (Vec<(f64, f64)>, Vec<f64>) {
    let spacing = width * 0.25;
    let to = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).hypot(b.1 - a.1);
    let on = |at: (f64, f64)| beneath.nearest(at.0, at.1, EPSILON).is_some();
    let between = |a: (f64, f64), b: (f64, f64), share: f64| {
        (a.0 + share * (b.0 - a.0), a.1 + share * (b.1 - a.1))
    };
    let mut points = vec![path[0]];
    let mut last_on = on(path[0]);
    for &next in &path[1..] {
        let previous = points[points.len() - 1];
        let next_on = on(next);
        let mut stretch = vec![previous];
        if last_on != next_on {
            for share in beneath.crossings(previous, next) {
                let at = between(previous, next, share);
                if to(previous, at) > spacing && to(at, next) > spacing {
                    stretch.push(at);
                }
            }
        }
        stretch.push(next);
        for pair in stretch.windows(2) {
            let length = to(pair[0], pair[1]);
            for piece in 1..=(length / LONGEST) as usize {
                let at = between(pair[0], pair[1], piece as f64 * LONGEST / length);
                if to(pair[0], at) > spacing && to(at, pair[1]) > spacing {
                    points.push(at);
                }
            }
            if length > 0.0 {
                points.push(pair[1]);
            }
        }
        last_on = next_on;
    }

    // Lengths from each point to the next.
    let closed = path[0] == path[path.len() - 1];
    let count = points.len();
    let lengths: Vec<f64> = (1..count)
        .map(|at| to(points[at - 1], points[at]))
        .collect();
    let mut curvature = vec![0.0f64; count];
    if lengths.iter().sum::<f64>() <= EPSILON {
        return (points, curvature);
    }
    // The point `window / 2` along the wall from another, or its end.
    let walk = |from: usize, window: f64, forwards: bool| {
        let (mut at, mut left) = (from, window * 0.5);
        loop {
            let next = match (forwards, closed) {
                // The first point of a closed wall is its last again.
                (true, true) if at == count - 1 => 1,
                (true, false) if at == count - 1 => return points[at],
                (true, _) => at + 1,
                (false, true) if at == 0 => count - 2,
                (false, false) if at == 0 => return points[0],
                (false, _) => at - 1,
            };
            let here = if forwards && at == count - 1 {
                0
            } else if !forwards && at == 0 {
                count - 1
            } else {
                at
            };
            let length = lengths[here.min(next)];
            if length >= left {
                return between(points[here], points[next], left / length);
            }
            left -= length;
            at = next;
        }
    };
    for window in WINDOWS {
        for (index, most) in curvature.iter_mut().enumerate() {
            let (at, back, front) = (
                points[index],
                walk(index, window, false),
                walk(index, window, true),
            );
            let (v1, v2) = (
                (at.0 - back.0, at.1 - back.1),
                (front.0 - at.0, front.1 - at.1),
            );
            let turn = (v1.0 * v2.1 - v1.1 * v2.0).atan2(v1.0 * v2.0 + v1.1 * v2.1);
            debug_assert!(turn.abs() <= PI);
            let new = turn / window;
            if most.abs() < new.abs() {
                *most = new;
            }
        }
    }
    (points, curvature)
}

/// The outlines beneath a layer's parts, each once.
fn outlines(parts: &[Layer<'_>]) -> Vec<Below> {
    let mut seen: Vec<&[edge_geom::ExPolygon]> = Vec::new();
    for part in parts {
        if !seen.iter().any(|below| std::ptr::eq(*below, part.below)) {
            seen.push(part.below);
        }
    }
    (seen.into_iter())
        .filter_map(|below| Below::new(below, 1.0))
        .collect()
}

/// The outer walls of a layer's parts, each piece with how far it stands up,
/// from those of the layer beneath (one round of `estimate_malformations`).
///
/// With objects of their `own_heights` the layer's height is how far it is
/// above the plate's last, and a wall's own is its object's layer's.
fn layer(parts: &[Layer<'_>], own_heights: bool, beneath: &Pieces) -> Pieces {
    let thick = |part: &Layer<'_>, flow: Flow| match own_heights {
        true => flow.height,
        false => part.height,
    };
    let mut pieces = Vec::new();
    let place = |point: &Point2| (unscaled(point.x), unscaled(point.y));
    // Every part of a layer has the same outline under it, but for those of
    // objects printed in one pass.
    let outlines = outlines(if beneath.is_empty() { &[] } else { parts });
    let mut add = |path: Vec<(f64, f64)>, width: f64, thick: f64| {
        if path.len() < 2 {
            return;
        }
        let (points, curvature) = annotated(&path, beneath, width);
        for at in 1..points.len() {
            let (a, b) = (points[at - 1], points[at]);
            let middle = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
            // Further off than this nothing comes of it.
            let near = beneath.nearest(middle.0, middle.1, 3.0 * width);
            let up = near.map_or(0.0, |(away, piece)| {
                // "correctify the distance sign using slice polygons"
                let within = (outlines.iter())
                    .any(|outline| outline.distance(middle.0, middle.1) + 0.5 * width < 0.0);
                height(
                    if within { -away } else { away },
                    0.5 * (curvature[at - 1] + curvature[at]),
                    thick,
                    width,
                    piece.height,
                )
            });
            pieces.push(Piece { a, b, height: up });
        }
    };
    for part in parts {
        for wall in part.loops {
            if wall.role == Role::ExternalPerimeter {
                let mut path: Vec<_> = wall.polygon.points.iter().map(place).collect();
                path.extend(path.first().copied());
                add(path, wall.flow.width, thick(part, wall.flow));
            }
        }
        for wall in part.paths {
            if wall.role == Role::ExternalPerimeter {
                add(
                    wall.points.iter().map(place).collect(),
                    wall.flow.width,
                    thick(part, wall.flow),
                );
            }
        }
    }
    Pieces::new(pieces)
}

/// The curled edges of every layer, told apart from the layers' other
/// pieces of wall. `groups` are the entries that make up each layer, and
/// `starts` says of a layer whether it lies on the bed (the first of the
/// print, or of its copy printing object by object).
///
/// The reference goes object by object. Here the plate's objects are taken
/// together, which comes to the same for any that stand further apart than
/// ten line widths. With objects of their `own_heights` a layer has only
/// some of them on it, and the last layer of each other one stays as it was
/// until the next of its own is laid on it.
pub(crate) fn estimate(
    layers: &[Layer<'_>],
    groups: &[std::ops::Range<usize>],
    own_heights: bool,
    starts: impl Fn(usize) -> bool,
) -> Vec<Pieces> {
    let mut beneath = Pieces::default();
    (groups.iter().enumerate())
        .map(|(index, group)| {
            if starts(index) {
                beneath = Pieces::default();
            }
            let parts = &layers[group.clone()];
            let mut now = layer(parts, own_heights, &beneath);
            if own_heights && !beneath.is_empty() {
                let covered = outlines(parts);
                let kept = (beneath.pieces.iter())
                    .filter(|piece| {
                        let (x, y) = (0.5 * (piece.a.0 + piece.b.0), 0.5 * (piece.a.1 + piece.b.1));
                        !(covered.iter()).any(|outline| outline.distance(x, y) < TOLERANCE)
                    })
                    .copied();
                now = Pieces::new(now.pieces.into_iter().chain(kept).collect());
            }
            beneath = now;
            Pieces::new(
                (beneath.pieces.iter())
                    .filter(|piece| piece.height > TOLERANCE)
                    .copied()
                    .collect(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_extrusion::ExtrusionLoop;
    use edge_geom::Polygon;

    fn piece(a: (f64, f64), b: (f64, f64), height: f64) -> Piece {
        Piece { a, b, height }
    }

    /// By hand from `estimate_curled_up_height` at a layer of 0.2 mm and a
    /// line of 0.4.
    #[test]
    fn a_wall_curls_by_how_far_it_reaches_out() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} for {b}");
        // Within a fifth of the width of the wall beneath, nothing.
        near(height(0.08, 0.0, 0.2, 0.4, 0.0), 0.0);
        // Three quarters of the width out: ((0.2 + 0.3) / 2 - 0.2) / 2.
        near(height(0.3, 0.0, 0.2, 0.4, 0.0), 0.025);
        // On a bend of 4 mm across, b = sqrt(2 / 100) * 0.4, and
        // sqrt(0.09 - 0.0032) more.
        near(height(0.3, 0.5, 0.2, 0.4, 0.0), 0.025 + 0.0868f64.sqrt());
        // The other way round it does not pull up.
        near(height(0.3, -0.5, 0.2, 0.4, 0.0), 0.025);
        // Right on top of a curl, three quarters of a layer less of it; on
        // the inside of the wall beneath the same.
        near(height(0.0, 0.0, 0.2, 0.4, 0.5), 0.35);
        near(height(-0.3, 0.5, 0.2, 0.4, 0.5), 0.35);
        // Never more than ten layers.
        near(height(0.3, 0.5, 0.2, 0.4, 3.0), 2.0);
        // Too far out to rest on it at all.
        near(height(1.3, 0.0, 0.2, 0.4, 0.5), 0.0);
    }

    /// A wall reaching out by 0.3 mm curls as much whichever
    /// heights the plate's other objects are printed at, and whichever way
    /// round it is laid.
    #[test]
    fn a_wall_curls_by_its_own_layers_height() {
        let square = |out: f64| ExtrusionLoop {
            starts: None,
            polygon: Polygon {
                points: [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .map(|(x, y)| Point2::from_mm(x * (10.0 + out), y * (10.0 + out)))
                    .to_vec(),
            },
            role: Role::ExternalPerimeter,
            is_hole: false,
            depth: 0,
            flow: Flow::new(0.42, 0.2, 0.4).unwrap(),
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            brick: Default::default(),
        };
        let loops = [[square(0.0)], [square(0.3)]];
        let told = |loops: &[[ExtrusionLoop; 1]; 2], height: f64, own_heights: bool| -> Vec<f64> {
            let layers: Vec<Layer<'_>> = (loops.iter().zip(1..))
                .map(|(loops, at)| Layer {
                    height,
                    ..crate::seam_plan::tests::layer(0.2 * f64::from(at), loops, &[])
                })
                .collect();
            (estimate(&layers, &[0..1, 1..2], own_heights, |index| index == 0).iter())
                .flat_map(|pieces| pieces.pieces.iter().map(|piece| piece.height))
                .collect()
        };
        let curled = |height, own_heights| told(&loops, height, own_heights);
        let alone = curled(0.2, false);
        assert!(!alone.is_empty());
        // Whichever way round it is laid: the reference finds no bends in a
        // wall laid clockwise.
        let round = (loops.clone()).map(|walls| {
            walls.map(|wall| ExtrusionLoop {
                clockwise: true,
                ..wall
            })
        });
        assert_eq!(told(&round, 0.2, false), alone);
        // With an object of 0.12 mm layers beside it, the plate's layers
        // under this one's tops are 0.04 or 0.08 mm.
        assert_eq!(curled(0.04, true), alone);
        assert_ne!(curled(0.04, false), alone);
    }

    #[test]
    fn curvature_is_that_of_the_circle_and_of_the_corner() {
        // A circle 20 mm across, both ways round: half of 1 / 10 mm, as the
        // wall turns by half of what it goes through in a window from the
        // middle of the one half of it to the middle of the other.
        for (way, sign) in [(1.0, 1.0), (-1.0, -1.0)] {
            let circle: Vec<_> = (0..=360)
                .map(|at| f64::from(at % 360) * PI / 180.0 * way)
                .map(|at| (10.0 * at.cos(), 10.0 * at.sin()))
                .collect();
            let (_, curvature) = annotated(&circle, &Pieces::default(), 0.4);
            for found in curvature {
                assert!((found - 0.05 * sign).abs() < 0.0005, "{found}");
            }
        }
        // A square's corner turns by a right angle within the smallest of
        // the windows; the middles of its sides not at all. The first
        // point's is the last's.
        let square = [
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 30.0),
            (0.0, 30.0),
            (0.0, 0.0),
        ];
        let (points, curvature) = annotated(&square, &Pieces::default(), 0.4);
        assert_eq!(points.len(), 9);
        assert!((curvature[0] - PI / 6.0).abs() < 1e-9);
        assert!((curvature[8] - PI / 6.0).abs() < 1e-9);
        assert_eq!(points[1], (16.0, 0.0));
        assert!(curvature[1].abs() < 1e-9);
        // Whatever the pieces it comes in: the corner's own stays put with
        // a point a hair before it.
        let uneven = [
            (0.0, 0.0),
            (29.9, 0.0),
            (30.0, 0.0),
            (30.0, 30.0),
            (0.0, 30.0),
            (0.0, 0.0),
        ];
        let (points, curvature) = annotated(&uneven, &Pieces::default(), 0.4);
        let at = points.iter().position(|point| *point == (30.0, 0.0));
        assert!((curvature[at.unwrap()] - PI / 6.0).abs() < 1e-9);
    }

    /// By hand from `estimate_extrusion_quality`, for a line 0.4 mm wide on
    /// a layer of 0.2.
    #[test]
    fn a_line_counts_as_further_out_over_a_curl() {
        // A curl of 1 mm, half of the most, along the line, 1 mm to its
        // side: a quarter of the reach.
        let curls = Pieces::new(vec![piece((0.0, 1.0), (10.0, 1.0), 1.0)]);
        let shift = |a, b| curls.shift(a, b, 0.4, 0.2);
        let expected = 0.4 * 0.75 * 0.75 * 0.5;
        assert!((shift((0.0, 0.0), (10.0, 0.0)) - expected).abs() < 1e-6);
        assert!((shift((3.0, 0.0), (4.0, 0.0)) - expected).abs() < 1e-6);
        // Further off than ten widths it does not count.
        assert_eq!(shift((0.0, -3.5), (10.0, -3.5)), 0.0);
        // Nor where it runs beside less than two fifths of a line longer
        // than 2 mm, or across it.
        assert_eq!(shift((-10.0, 0.0), (15.1, 0.0)), 0.0);
        assert!(shift((-10.0, 0.0), (14.9, 0.0)) > 0.0);
        assert_eq!(shift((5.0, -5.0), (5.0, 5.0)), 0.0);
        assert!(shift((5.0, 0.1), (5.0, 1.9)) > 0.0);
    }

    #[test]
    fn pieces_are_found_wherever_they_are() {
        // Every piece of a fan of lines is nearest to its own middle.
        let pieces: Vec<Piece> = (0..40)
            .map(|at| f64::from(at) * PI / 20.0)
            .map(|at| {
                piece(
                    (5.0 * at.cos(), 5.0 * at.sin()),
                    (40.0 * at.cos(), 40.0 * at.sin()),
                    1.0,
                )
            })
            .collect();
        let found = Pieces::new(pieces.clone());
        for own in &pieces {
            let middle = (0.5 * (own.a.0 + own.b.0), 0.5 * (own.a.1 + own.b.1));
            let (away, nearest) = found.nearest(middle.0, middle.1, 1.0).unwrap();
            assert!(away < 1e-9);
            assert_eq!(nearest, own);
        }
        // A line across all of one half meets the lines that point there.
        assert_eq!(found.crossings((10.0, -60.0), (10.1, 60.0)).len(), 17);
        assert!(found.nearest(100.0, 0.0, 5.0).is_none());
    }
}
