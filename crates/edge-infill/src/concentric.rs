//! Loops that follow the edge of an area inwards (`concentric`;
//! Fill/FillConcentric.cpp): lines of one width where they lie apart, walls
//! of changing width where the area is filled full.
//!
//! Not as the reference: a wall that is no loop keeps its whole length.
//! There it loses the seam gap from its end, as a loop does, though it
//! has no seam; of the loops of narrow solid areas, which are laid by the
//! same code, the reference has that put right (FillConcentricInternal.cpp).

use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, Polygon, scaled};
use edge_medial::ThickPolyline;

use crate::{FillError, NarrowFill, narrow};

/// The order the loops of a top or bottom surface are laid in
/// (`top_surface_fill_order`, `bottom_surface_fill_order`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopOrder {
    /// The one that takes the least travel.
    #[default]
    Default,
    /// From the edge in.
    Inward,
    /// From the middle out.
    Outward,
}

/// Which surfaces are filled with loops, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loops {
    pub top: Option<LoopOrder>,
    pub bottom: Option<LoopOrder>,
    /// Solid fill inside the part.
    pub solid: bool,
    /// The nozzle the walls are shares of, and the seam gap.
    pub with: NarrowFill,
}

/// How the loops of one surface are laid.
pub(crate) struct How {
    pub role: Role,
    pub order: LoopOrder,
    /// A line's width of spacing, in mm, and the share of the area covered.
    pub spacing: f64,
    pub density: f64,
    /// How the corners of loops that lie apart are rounded: the factor and
    /// the tolerance in units.
    pub smooth: Option<(f64, f64)>,
    pub with: NarrowFill,
    pub part: u32,
}

/// Fills `area` with loops, in the order they are to be laid and each from
/// its first point (`fill_surface_arachne`). `origin` is the middle of the
/// object, where the reference's own coordinates have their zero.
pub(crate) fn fill(
    area: &ExPolygon,
    flow: &Flow,
    how: &How,
    origin: Point2,
) -> Result<Vec<ExtrusionPath>, FillError> {
    let spacing = scaled(how.spacing);
    if spacing <= 0 || how.density <= 0.0 {
        return Ok(Vec::new());
    }
    let gap = scaled(how.with.seam_gap) as f64;
    let mut lines: Vec<ThickPolyline> = Vec::new();
    if how.density > 0.9999 {
        for piece in edge_clip::offset(std::slice::from_ref(area), -spacing / 2, Join::MITER)? {
            let grown = edge_clip::offset(&[piece], spacing / 2, Join::MITER)?;
            let first = lines.len();
            let mut walls = Vec::new();
            for piece in &grown {
                walls.extend(narrow::walls(
                    piece,
                    spacing,
                    flow.height,
                    how.with.nozzle,
                    how.with.nozzle,
                )?);
            }
            match how.order {
                LoopOrder::Default => {}
                LoopOrder::Inward => walls.sort_by_key(|wall| wall.inset),
                LoopOrder::Outward => walls.sort_by_key(|wall| std::cmp::Reverse(wall.inset)),
            }
            let mut last_end = origin;
            for wall in walls {
                lines.extend(wall.laid_from(&mut last_end, gap));
            }
            if how.order == LoopOrder::Default {
                narrow::nearest_next(&mut lines[first..]);
            }
        }
    } else {
        for points in loops(
            area,
            how.spacing,
            how.spacing / how.density,
            how.smooth,
            origin,
            how.order,
        )? {
            let mut line = ThickPolyline {
                widths: vec![spacing as f64; 2 * (points.len() - 1)],
                points,
                open_ends: (true, true),
            };
            narrow::clip_end(&mut line, gap);
            if line.points.len() >= 2 {
                lines.push(line);
            }
        }
    }
    let mut paths = Vec::new();
    for line in &lines {
        paths.extend(edge_medial::varying_width(line, how.role, flow));
    }
    for (index, path) in paths.iter_mut().enumerate() {
        path.part = how.part;
        path.in_turn = index > 0;
    }
    Ok(paths)
}

/// Loops of lines `line` mm wide and `apart` mm from one to the next that
/// follow the edge of `area`, the first half a line inside it, from the
/// outside in or, `Outward`, from the inside out, each begun at the corner
/// nearest where the one before ended (`_fill_surface_single`, with
/// FillBase.cpp `fill_surface` before it) and ended there. The first is
/// begun nearest `origin`, the middle of the object, which is where the
/// reference's own coordinates have their zero.
///
/// Not as the reference in one thing: where the loops fall into several
/// nests, as round two holes, the reference takes the nests in the order
/// of a shortest path through their first corners; here each is taken
/// nearest first from where the nozzle is.
pub(crate) fn loops(
    area: &ExPolygon,
    line: f64,
    apart: f64,
    smooth: Option<(f64, f64)>,
    origin: Point2,
    order: LoopOrder,
) -> Result<Vec<Vec<Point2>>, ClipError> {
    let (line, step) = (scaled(line), scaled(apart));
    if line <= 0 || step <= 0 {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for start in edge_clip::offset(std::slice::from_ref(area), -line / 2, Join::MITER)? {
        // The edge itself, then what is left a step further in, for as
        // long as anything is: narrow necks are dropped on the way, as
        // there, by shrinking half a line too far and growing back.
        let mut rings: Vec<Polygon> = start.rings().cloned().collect();
        let mut last = vec![start.clone()];
        while !last.is_empty() {
            last = edge_clip::offset2(&last, -(step + line / 2), line / 2, Join::MITER)?;
            rings.extend(last.iter().flat_map(ExPolygon::rings).cloned());
        }
        if let Some((factor, tolerance)) = smooth {
            let most = 0.5 * step as f64;
            crate::smooth::smooth_rings(&mut rings, factor, tolerance, most, &[start]);
        }
        rings.retain(|ring| ring.points.len() >= 3);
        let mut walk = outside_in(&rings, origin);
        if order == LoopOrder::Outward {
            walk.reverse();
        }
        let mut at = origin;
        for ring in walk {
            let corner = nearest_corner(&rings[ring], at).0;
            // Every loop is laid counter-clockwise, from its corner
            // round to that corner again.
            let mut points = rings[ring].points.clone();
            points.rotate_left(corner);
            if rings[ring].signed_area_mm2() < 0.0 {
                points[1..].reverse();
            }
            points.push(points[0]);
            at = points[0];
            paths.push(points);
        }
    }
    Ok(paths)
}

/// The order of `rings` from the outside in: a loop, then all that lies
/// within it, the nearest first.
fn outside_in(rings: &[Polygon], origin: Point2) -> Vec<usize> {
    // Which loop lies inside which: the smallest that holds it.
    let sizes: Vec<f64> = rings
        .iter()
        .map(|ring| ring.signed_area_mm2().abs())
        .collect();
    let parent: Vec<Option<usize>> = (0..rings.len())
        .map(|inner| {
            (0..rings.len())
                .filter(|&outer| {
                    outer != inner
                        && sizes[outer] > sizes[inner]
                        && holds(&rings[outer], rings[inner].points[0])
                })
                .min_by(|&a, &b| sizes[a].total_cmp(&sizes[b]).then(a.cmp(&b)))
        })
        .collect();
    let within = |outer: Option<usize>| -> Vec<usize> {
        (0..rings.len())
            .filter(|&ring| parent[ring] == outer)
            .collect()
    };
    let mut walk = Vec::with_capacity(rings.len());
    let mut at = origin;
    let mut waiting = vec![within(None)];
    while let Some(siblings) = waiting.last_mut() {
        let nearest = siblings
            .iter()
            .enumerate()
            .map(|(place, &ring)| {
                let (corner, apart) = nearest_corner(&rings[ring], at);
                (apart, place, corner)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((_, place, corner)) = nearest else {
            waiting.pop();
            continue;
        };
        let ring = siblings.remove(place);
        at = rings[ring].points[corner];
        walk.push(ring);
        waiting.push(within(Some(ring)));
    }
    walk
}

/// The corner of `ring` nearest `to`, and how far off it is.
fn nearest_corner(ring: &Polygon, to: Point2) -> (usize, f64) {
    ring.points
        .iter()
        .enumerate()
        .map(|(corner, point)| {
            (
                corner,
                ((point.x - to.x) as f64).hypot((point.y - to.y) as f64),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .unwrap_or((0, f64::INFINITY))
}

/// Whether `point` lies inside `ring`, whichever way round the ring goes.
fn holds(ring: &Polygon, point: Point2) -> bool {
    let points = &ring.points;
    let mut inside = false;
    for (index, &a) in points.iter().enumerate() {
        let b = points[(index + 1) % points.len()];
        if (a.y > point.y) != (b.y > point.y) {
            let cross =
                (b.x - a.x) as f64 * (point.y - a.y) as f64 / (b.y - a.y) as f64 + a.x as f64;
            if (point.x as f64) < cross {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(low: f64, high: f64) -> Polygon {
        Polygon {
            points: [(low, low), (high, low), (high, high), (low, high)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        }
    }

    fn laid(area: &ExPolygon, density: f64, order: LoopOrder) -> Vec<ExtrusionPath> {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap();
        let how = How {
            role: Role::TopSolidInfill,
            order,
            spacing: flow.spacing,
            density,
            smooth: None,
            with: NarrowFill {
                nozzle: 0.4,
                seam_gap: 0.1,
            },
            part: 3,
        };
        fill(area, &flow, &how, Point2::from_mm(0.0, 0.0)).unwrap()
    }

    /// How far the first point of a path is from the square's edge, in mm.
    fn depth(path: &ExtrusionPath) -> f64 {
        let p = path.points[0];
        let of = |v: i64| {
            let v = v as f64 / 1e6;
            v.min(10.0 - v)
        };
        of(p.x).min(of(p.y))
    }

    #[test]
    fn a_full_square_is_filled_with_loops_a_spacing_apart_in_the_order_set() {
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: Vec::new(),
        };
        let spacing = Flow::new(0.45, 0.2, 0.4).unwrap().spacing;
        let depths = |order| -> Vec<f64> {
            let paths = laid(&area, 1.0, order);
            assert!(!paths[0].in_turn && paths[1..].iter().all(|path| path.in_turn));
            assert!(paths.iter().all(|path| path.part == 3));
            // All of the area is covered: 100 mm² at a spacing each.
            let covered: f64 = paths
                .iter()
                .map(|path| {
                    let long: f64 = path
                        .points
                        .windows(2)
                        .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64) / 1e6)
                        .sum();
                    long * path.flow.spacing
                })
                .sum();
            assert!((98.0..100.5).contains(&covered), "{covered}");
            paths.iter().map(depth).collect()
        };
        let inward = depths(LoopOrder::Inward);
        assert!((inward[0] - spacing / 2.0).abs() < 0.01, "{}", inward[0]);
        assert!((inward[1] - 1.5 * spacing).abs() < 0.01, "{}", inward[1]);
        assert!(inward.is_sorted(), "{inward:?}");
        let outward = depths(LoopOrder::Outward);
        assert!(outward.iter().rev().is_sorted(), "{outward:?}");
        assert!((outward[outward.len() - 1] - spacing / 2.0).abs() < 0.01);
    }

    #[test]
    fn loops_short_of_full_lie_further_apart_and_stop_short_of_their_start() {
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: Vec::new(),
        };
        let spacing = Flow::new(0.45, 0.2, 0.4).unwrap().spacing;
        let paths = laid(&area, 0.25, LoopOrder::Default);
        // At `spacing / 2`, then four times the spacing further in while
        // there is room: 5 mm hold three.
        assert_eq!(paths.len(), 3);
        for (index, path) in paths.iter().enumerate() {
            let at = spacing * (0.5 + 4.0 * index as f64);
            assert!((depth(path) - at).abs() < 0.001, "{index}");
            assert!((path.flow.width - 0.45).abs() < 0.001);
            // Four sides, less the seam gap at the end of the last.
            assert_eq!(path.points.len(), 5);
            let (first, last) = (path.points[0], path.points[4]);
            let open = ((last.x - first.x) as f64).hypot((last.y - first.y) as f64);
            assert!((open - 100_000.0).abs() < 2.0, "{open}");
        }
        let mut outward = laid(&area, 0.25, LoopOrder::Outward);
        outward.reverse();
        assert_eq!(
            outward.iter().map(depth).collect::<Vec<_>>(),
            paths.iter().map(depth).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_corner_is_rounded_only_where_the_curve_stays_inside() {
        // A frame 2 mm wide: the outer loop's corners may be cut, the
        // hole's not, for that would lay the line over the wall there.
        let mut hole = square(2.0, 8.0);
        hole.points.reverse();
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: vec![hole],
        };
        let rounded = loops(
            &area,
            0.4,
            1.6,
            Some((0.5, 12_000.0)),
            Point2::from_mm(0.0, 0.0),
            LoopOrder::Default,
        )
        .unwrap();
        assert_eq!(rounded.len(), 2);
        assert!(rounded[0].len() > 12, "{}", rounded[0].len());
        assert_eq!(rounded[1].len(), 5);
    }
}
