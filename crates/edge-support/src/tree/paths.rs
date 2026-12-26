//! A branch's walls (SupportCommon.cpp `tree_supports_generate_paths`):
//! hollow loops, one or two, the innermost started from a hook laid
//! inside it so that it has something to start on.

use std::collections::HashMap;

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, Polygon};

use super::config::{EPSILON, SCALED_EPSILON};
use super::geometry::MITER;
use crate::SupportError;
use crate::raft::in_order;

fn mm(a: Point2, b: Point2) -> f64 {
    edge_geom::unscaled(b.x - a.x).hypot(edge_geom::unscaled(b.y - a.y))
}

/// The point `share` of the way from `from` to `to`.
fn toward(from: Point2, to: Point2, share: f64) -> Point2 {
    Point2 {
        x: (from.x as f64 + (to.x - from.x) as f64 * share) as i64,
        y: (from.y as f64 + (to.y - from.y) as f64 * share) as i64,
    }
}

/// A wall's start is kept this much of a line's spacing short of its
/// end, and its hook is this many spacings long
/// (SupportCommon.cpp `tree_supports_generate_paths`).
const SEAM_CLIP: f64 = 0.15;
const HOOK_SPACINGS: f64 = 6.0;

/// One wall round each island, and a second inside it where the island,
/// drawn in to the wall's own line, is larger than `double_over` mm² and
/// has room for one. The innermost starts from a hook laid inside it.
pub(crate) fn walls(
    islands: &[ExPolygon],
    flow: &Flow,
    double_over: f64,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    let width = flow.scaled_width() as f64;
    // Cracks up to 0.2 um wide are closed on the way.
    let crack = SCALED_EPSILON as f64;
    for wall in edge_clip::offset2_by(islands, crack, -(crack + 0.5 * width), Join::MITER)? {
        let wall = std::slice::from_ref(&wall);
        if wall[0].area_mm2() > double_over {
            let inner = edge_clip::offset2_by(wall, -1.5 * width, 0.5 * width, Join::MITER)?;
            if !inner.is_empty() {
                // Laid out as the outer wall and then the inner, and the
                // whole list turned round, holes and all.
                let mut both = Vec::new();
                loops(wall, flow, false, &mut both)?;
                loops(&inner, flow, true, &mut both)?;
                both.reverse();
                in_order(&mut both);
                paths.extend(both);
                continue;
            }
        }
        loops(wall, flow, true, paths)?;
    }
    Ok(())
}

fn clockwise(points: &mut [Point2]) {
    if winds_left(points) {
        points.reverse();
    }
}

fn winds_left(points: &[Point2]) -> bool {
    let doubled: i128 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128)
        .sum();
    doubled > 0
}

/// An outline a hook may lie on, clockwise. `of` says of each corner which
/// outline of the island it was moved in from, the island's contour (0) or
/// one of its holes; none where two of those cross.
struct Inner {
    points: Vec<Point2>,
    of: Vec<Option<usize>>,
}

/// The outlines a line's width inside an island
/// (`shrink_expolygon_with_contour_idx`).
fn inner_outlines(island: &ExPolygon, width: f64) -> Result<Vec<Inner>, SupportError> {
    let alone = |points: &[Point2]| {
        let mut points = points.to_vec();
        if !winds_left(&points) {
            points.reverse();
        }
        ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        }
    };
    let mut from: HashMap<Point2, usize> = HashMap::new();
    let mut note = |moved: &[ExPolygon], index: usize| {
        let corners = moved
            .iter()
            .flat_map(ExPolygon::rings)
            .flat_map(|ring| &ring.points);
        for &corner in corners {
            from.entry(corner).or_insert(index);
        }
    };
    let mut within = edge_clip::offset_by(&[alone(&island.contour.points)], -width, MITER)?;
    note(&within, 0);
    let mut holes = Vec::new();
    for (index, hole) in island.holes.iter().enumerate() {
        let grown = edge_clip::offset_by(&[alone(&hole.points)], width, MITER)?;
        note(&grown, index + 1);
        holes.extend(grown);
    }
    if !within.is_empty() && !holes.is_empty() {
        within = edge_clip::difference(&within, &holes)?;
    }
    Ok(within
        .iter()
        .flat_map(ExPolygon::rings)
        .filter(|ring| ring.points.len() >= 3)
        .map(|ring| {
            let mut points = ring.points.clone();
            clockwise(&mut points);
            let of = points
                .iter()
                .map(|point| from.get(point).copied())
                .collect();
            Inner { points, of }
        })
        .collect())
}

/// The outlines of some islands, all of them anticlockwise and each cut
/// short of its start (`draw_perimeters`). Hooked, each begins with a hook:
/// from a little way round the next outline in, across to the wall, so the
/// wall does not start on nothing.
pub(crate) fn loops(
    islands: &[ExPolygon],
    flow: &Flow,
    hooked: bool,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    for island in islands {
        // Where a hook may lie: one line's width further in. A wall that
        // does not outlast shrinking by two lines' width is too small for
        // one (`tree_supports_generate_paths`, EdgeSlicer #1470).
        let width = flow.scaled_width() as f64;
        let alone = std::slice::from_ref(island);
        let roomy = hooked && !edge_clip::offset_by(alone, -2.0 * width, Join::MITER)?.is_empty();
        let within = if roomy {
            inner_outlines(island, width)?
        } else {
            Vec::new()
        };
        for (own, ring) in island.rings().enumerate() {
            if ring.points.len() < 3 {
                continue;
            }
            let mut points = ring.points.clone();
            if hooked {
                // Clockwise, as it is turned round once its hook is on.
                clockwise(&mut points);
                points.push(points[0]);
            } else {
                points.push(points[0]);
                if own > 0 {
                    points.reverse();
                }
            }
            // Short of its own start.
            let mut spare = SEAM_CLIP * flow.spacing;
            while points.len() >= 2 {
                let (end, before) = (points[points.len() - 1], points[points.len() - 2]);
                let length = mm(end, before);
                if length > spare {
                    let last = points.len() - 1;
                    points[last] = toward(end, before, spare / length);
                    break;
                }
                spare -= length;
                points.pop();
            }
            if points.len() < 2 {
                continue;
            }
            // The hook starts at the nearest place on the next outline
            // in, if that is within three lines' width, and runs on
            // round it, as long as that is the same outline moved in.
            let seam = points[points.len() - 1];
            let mut nearest: Option<(f64, usize, usize, Point2)> = None;
            for (which, inner) in within.iter().enumerate() {
                for index in 0..inner.points.len() {
                    let next = (index + 1) % inner.points.len();
                    let begins = inner.of[index] == Some(own);
                    let ends = inner.of[next] == Some(own);
                    if !begins && !ends {
                        continue;
                    }
                    let (a, b) = (inner.points[index], inner.points[next]);
                    let (vx, vy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                    let squared = vx * vx + vy * vy;
                    let share = if squared == 0.0 {
                        0.0
                    } else {
                        (((seam.x - a.x) as f64 * vx + (seam.y - a.y) as f64 * vy) / squared)
                            .clamp(0.0, 1.0)
                    };
                    if !(begins || share > EPSILON) || !(ends || share < 1.0 - EPSILON) {
                        continue;
                    }
                    let foot = toward(a, b, share);
                    let distance = mm(seam, foot);
                    if nearest.is_none_or(|(least, ..)| distance < least) {
                        nearest = Some((distance, which, index, foot));
                    }
                }
            }
            if let Some((distance, which, index, foot)) = nearest
                && distance < 3.0 * flow.width
            {
                let inner = &within[which];
                points.push(foot);
                let mut left = HOOK_SPACINGS * flow.spacing - distance;
                let mut from = foot;
                for step in 1..=inner.points.len() {
                    if left <= 0.0 {
                        break;
                    }
                    let at = (index + step) % inner.points.len();
                    let to = inner.points[at];
                    let length = mm(from, to);
                    if length >= left {
                        points.push(toward(from, to, left / length));
                        break;
                    }
                    points.push(to);
                    if inner.of[at] != Some(own) {
                        break;
                    }
                    // The stretch it starts on is not counted there, so a
                    // hook is that much longer where it goes round a corner.
                    if step > 1 {
                        left -= length;
                    }
                    from = to;
                }
            }
            // The hook first, then the wall.
            if hooked {
                points.reverse();
            }
            paths.push(ExtrusionPath {
                points,
                role: Role::Support,
                flow: *flow,
                in_turn: false,
                part: 0,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::unscaled;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn a_branch_wall_starts_from_a_hook_inside_it() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        let island = [square(0.0, 0.0, 6.0, 6.0)];
        let length = |path: &ExtrusionPath| path.length_mm();
        // It stops 0.15 of a spacing short of its start, and before it
        // comes six spacings of hook, the first of them the step across
        // from the next outline in.
        let mut hooked = Vec::new();
        walls(&island, &flow, f64::MAX, &mut hooked).unwrap();
        assert_eq!(hooked.len(), 1);
        let path = &hooked[0];
        let wanted = 4.0 * 5.58 - 0.15 * flow.spacing + 6.0 * flow.spacing;
        assert!(
            (length(path) - wanted).abs() < 1e-3,
            "{} for {wanted}",
            length(path)
        );
        // It starts inside the loop, a line's width in or more.
        let start = path.points[0];
        let (x, y) = (unscaled(start.x), unscaled(start.y));
        assert!(
            (0.62..=5.38).contains(&x) && (0.62..=5.38).contains(&y),
            "{x} x {y}"
        );
        // And ends on the loop, beside where the loop began.
        let end = path.points[path.points.len() - 1];
        let on_loop = |p: Point2| {
            let (x, y) = (unscaled(p.x), unscaled(p.y));
            [x - 0.21, 5.79 - x, y - 0.21, 5.79 - y]
                .iter()
                .any(|gap| gap.abs() < 3e-6)
        };
        assert!(on_loop(end));
        let hook = path
            .points
            .iter()
            .position(|p| on_loop(*p))
            .expect("the wall follows the hook");
        assert!(mm(path.points[hook], end) < 0.15 * flow.spacing + 1e-6);
        // With two walls the hook goes with the inner one, and the
        // outer is cut short of its start all the same.
        let mut two = Vec::new();
        walls(&island, &flow, 0.0, &mut two).unwrap();
        assert_eq!(two.len(), 2);
        assert!(length(&two[0]) < length(&two[1]));
        assert!((length(&two[1]) - (4.0 * 5.58 - 0.15 * flow.spacing)).abs() < 1e-3);
        // An island too small for anything inside it gets its wall and no hook.
        let mut small = Vec::new();
        walls(&[square(0.0, 0.0, 1.0, 1.0)], &flow, f64::MAX, &mut small).unwrap();
        assert_eq!(small.len(), 1);
        assert!((length(&small[0]) - (4.0 * 0.58 - 0.15 * flow.spacing)).abs() < 1e-3);
    }

    /// What is left of the side a hook starts on is not counted in its
    /// length: up to the gap in the wall.
    #[test]
    fn a_hook_is_longer_by_what_is_left_of_its_first_side() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        let corner = |number: i32| {
            let turn = f64::from(number) * std::f64::consts::TAU / 40.0;
            Point2::from_mm(3.0 * turn.cos(), 3.0 * turn.sin())
        };
        let island = ExPolygon {
            contour: Polygon {
                points: (0..40).map(corner).collect(),
            },
            holes: Vec::new(),
        };
        let mut hooked = Vec::new();
        walls(&[island], &flow, f64::MAX, &mut hooked).unwrap();
        let side = |radius: f64| 2.0 * radius * (std::f64::consts::PI / 40.0).sin();
        let bare = 40.0 * side(2.79) - 0.15 * flow.spacing;
        let hook = hooked[0].length_mm() - bare - 6.0 * flow.spacing;
        assert!(hook > 0.01 && hook < 0.15 * flow.spacing, "{hook}");
    }

    #[test]
    fn a_hook_needs_room_and_a_second_wall_a_branch_over_5_mm() {
        let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
        let laid = |size: f64| {
            let mut paths = Vec::new();
            walls(
                &[square(0.0, 0.0, size, size)],
                &flow,
                crate::settings::DOUBLE_WALL_AREA,
                &mut paths,
            )
            .unwrap();
            paths
        };
        // A hook is laid where the wall's line is over four widths across:
        // 1.68 mm, so an island of 2.10 mm.
        let bare = |size: f64| 4.0 * (size - 0.42) - 0.15 * flow.spacing;
        assert!((laid(2.05)[0].length_mm() - bare(2.05)).abs() < 1e-3);
        assert!(laid(2.15)[0].length_mm() > bare(2.15) + 5.0 * flow.spacing);
        // The area of a 5 mm circle, 19.63 mm2, is asked of the wall's
        // line: 4.43 mm square, so an island of 4.85 mm.
        assert_eq!(laid(4.80).len(), 1);
        let both = laid(4.90);
        assert_eq!(both.len(), 2);
        // The inner one first, from its hook.
        let wide = |path: &ExtrusionPath| {
            let xs = || path.points.iter().map(|p| p.x);
            unscaled(xs().max().unwrap() - xs().min().unwrap())
        };
        assert!((wide(&both[0]) - (4.90 - 3.0 * 0.42)).abs() < 1e-3);
        assert!((wide(&both[1]) - (4.90 - 0.42)).abs() < 1e-3);
        assert!(both[1].in_turn);
    }
}
