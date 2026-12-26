//! Small geometric pieces the organic trees use throughout, after the
//! reference's helpers of the same names.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

use crate::SupportError;

pub(crate) type Polys = Vec<ExPolygon>;

/// The reference's `jtMiter` with a limit of 1.2, which most of the tree
/// code offsets with. ClipperLib takes no limit under 2, so a square corner
/// stays square.
pub(crate) const MITER: Join = Join::Miter { limit: 2.0 };
/// A unit in mm (`SCALING_FACTOR`).
pub(crate) const UNIT: f64 = 0.000_001;
/// The reference's `ApplySafetyOffset::Yes`: the clip grown by 10 units.
pub(crate) const SAFETY: Coord = 10;

pub(crate) fn round(tolerance: Coord) -> Join {
    Join::Round {
        tolerance: tolerance.max(1),
    }
}

/// Area of regions in scaled units squared, holes taken off.
pub(crate) fn area(regions: &[ExPolygon]) -> f64 {
    regions
        .iter()
        .map(|region| {
            region
                .rings()
                .map(|ring| doubled(&ring.points))
                .sum::<i128>()
        })
        .sum::<i128>() as f64
        / 2.0
}

fn doubled(points: &[Point2]) -> i128 {
    let mut sum = 0i128;
    for (index, a) in points.iter().enumerate() {
        let b = points[(index + 1) % points.len()];
        sum += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
    }
    sum
}

/// `tiny_area_threshold`: a micrometre squared.
pub(crate) fn tiny_area() -> f64 {
    (scaled(0.001) as f64).powi(2)
}

/// Extent of regions: min x, min y, max x, max y; `None` when empty.
pub(crate) fn extent(regions: &[ExPolygon]) -> Option<[Coord; 4]> {
    let mut points = regions.iter().flat_map(|region| &region.contour.points);
    let first = points.next()?;
    Some(
        points.fold([first.x, first.y, first.x, first.y], |[a, b, c, d], p| {
            [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)]
        }),
    )
}

pub(crate) fn union(regions: &[ExPolygon]) -> Result<Polys, SupportError> {
    Ok(edge_clip::union_ex(regions)?)
}

pub(crate) fn union2(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if b.is_empty() {
        return union(a);
    }
    if a.is_empty() {
        return union(b);
    }
    let mut all = a.to_vec();
    all.extend_from_slice(b);
    union(&all)
}

pub(crate) fn diff(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() {
        return Ok(Vec::new());
    }
    if b.is_empty() {
        return union(a);
    }
    Ok(edge_clip::difference(a, b)?)
}

/// `diff` with the clip cut down to the box round `a` first
/// (`diff_clipped`).
pub(crate) fn diff_near(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() {
        return Ok(Vec::new());
    }
    if b.is_empty() {
        return union(a);
    }
    Ok(edge_clip::difference_near(
        a,
        b,
        crate::tree::config::SCALED_EPSILON,
    )?)
}

/// `intersection` with `b` cut down to the box round `a` first
/// (`intersection_clipped`).
pub(crate) fn intersection_near(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    Ok(edge_clip::intersection_near(
        a,
        b,
        crate::tree::config::SCALED_EPSILON,
    )?)
}

/// `diff` with the clip grown by the safety offset.
pub(crate) fn diff_safe(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() || b.is_empty() {
        return diff(a, b);
    }
    diff(a, &edge_clip::offset(b, SAFETY, Join::MITER)?)
}

pub(crate) fn intersection(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    Ok(edge_clip::intersection(a, b)?)
}

pub(crate) fn offset(
    regions: &[ExPolygon],
    delta: Coord,
    join: Join,
) -> Result<Polys, SupportError> {
    if regions.is_empty() {
        return Ok(Vec::new());
    }
    Ok(edge_clip::offset(regions, delta, join)?)
}

/// Regions grown by so many mm. The distance is cut to a float and not to a
/// whole unit, as the reference has it (`offset_ex(…, scale_(…))`): branches
/// are set along such outlines, and which of them join hangs on their last
/// digit.
pub(crate) fn grown(regions: &[ExPolygon], by: f64, join: Join) -> Result<Polys, SupportError> {
    if regions.is_empty() {
        return Ok(Polys::new());
    }
    let by = f64::from((by / UNIT) as f32);
    Ok(edge_clip::offset_by(regions, by, join)?)
}

/// `polygons_simplify`: Douglas-Peucker to `tolerance` on every ring, the
/// rings not united again (as the reference, `strictly_simple` off).
/// Regions grown or drawn in by `first` and then by `second`.
pub(crate) fn offset2(
    regions: &[ExPolygon],
    first: Coord,
    second: Coord,
) -> Result<Polys, SupportError> {
    if regions.is_empty() {
        return Ok(Vec::new());
    }
    Ok(edge_clip::offset2(regions, first, second, Join::MITER)?)
}

pub(crate) fn simplify(regions: &[ExPolygon], tolerance: Coord) -> Result<Polys, SupportError> {
    if regions.is_empty() || tolerance <= 0 {
        return Ok(regions.to_vec());
    }
    Ok(edge_clip::simplify_rings(regions, tolerance))
}

/// Drops islands smaller than `threshold` (`remove_small`).
pub(crate) fn remove_small(regions: &mut Polys, threshold: f64) {
    regions.retain(|region| area(std::slice::from_ref(region)) >= threshold);
}

/// Unites regions, and should that lose everything, keeps their outlines
/// a hair wide instead (TreeSupport3D.cpp `safe_union`): influence areas
/// stand for where a branch's centre may be and can be very thin.
pub(crate) fn safe_union(a: &[ExPolygon], b: &[ExPolygon]) -> Result<Polys, SupportError> {
    if a.is_empty() && b.is_empty() {
        return Ok(Vec::new());
    }
    // What is passed here alone is the result of a boolean or an offset,
    // united already, but uniting it again drops points that lie on a line
    // since their rounding and has its rings begin elsewhere, which is where
    // they are thinned from.
    let result = union2(a, b)?;
    if !result.is_empty() {
        return Ok(result);
    }
    outlines(a.iter().chain(b), 0.002)
}

/// The ground along the outlines of areas, so many mm to either side with
/// the corners drawn to a point (`offset(to_polylines(…), …, jtMiter, 1.2)`):
/// what is left of an area as thin as a line still has room then.
pub(crate) fn outlines<'a>(
    areas: impl IntoIterator<Item = &'a ExPolygon>,
    by: f64,
) -> Result<Polys, SupportError> {
    let lines: Vec<Vec<Point2>> = (areas.into_iter())
        .flat_map(ExPolygon::rings)
        .map(closed_line)
        .collect();
    Ok(edge_clip::stroke(
        lines.iter().map(Vec::as_slice),
        [],
        by / UNIT,
        edge_clip::StrokeJoin::Miter { limit: 2.0 },
        edge_clip::StrokeCap::Butt,
        0.25,
    )?)
}

/// Grows regions by `distance` in steps no longer than `safe_step`, taking
/// `collision` off after each, so that nothing slips through an obstacle
/// thinner than the whole distance (TreeSupport3D.cpp `safe_offset_inc`).
pub(crate) fn safe_offset_inc(
    me: &[ExPolygon],
    distance: Coord,
    collision: &[ExPolygon],
    safe_step: Coord,
    last_step_offset_without_check: Coord,
    min_amount_offset: usize,
) -> Result<Polys, SupportError> {
    let mut do_final_difference = last_step_offset_without_check == 0;
    let mut ret = safe_union(me, &[])?;
    // Each difference takes only the collision near what it cuts, as the
    // reference trims the collision to the area's box once.
    if distance == 0 || safe_step < 0 || last_step_offset_without_check < 0 {
        return if do_final_difference {
            diff_near(&ret, collision)
        } else {
            union(&ret)
        };
    }
    let mut step_size = safe_step.max(1);
    let mut steps = if distance > last_step_offset_without_check {
        (distance - last_step_offset_without_check) / step_size
    } else {
        0
    };
    if distance - steps * step_size > last_step_offset_without_check {
        if (steps + 1) * step_size <= distance {
            steps += 1;
        } else {
            do_final_difference = true;
        }
    }
    let partial =
        Coord::from(distance < last_step_offset_without_check || distance % step_size != 0);
    if steps + partial < min_amount_offset as Coord && min_amount_offset > 1 {
        step_size = distance / min_amount_offset as Coord;
        if step_size >= safe_step {
            step_size = safe_step;
            steps = min_amount_offset as Coord;
        } else {
            steps = distance / step_size.max(1);
        }
    }
    let arc = round(scaled(0.01));
    for step in 0..steps {
        ret = diff_near(&offset(&ret, step_size, arc)?, collision)?;
        // Round offsets add vertices; thin them now and then.
        if step % 10 == 7 {
            ret = simplify(&ret, scaled(0.015))?;
        }
    }
    let last = distance - steps * step_size;
    if last > crate::tree::config::SCALED_EPSILON {
        ret = offset(&ret, last, arc)?;
    }
    ret = simplify(&ret, scaled(0.015))?;
    if do_final_difference {
        ret = diff_near(&ret, collision)?;
    }
    union(&ret)
}

#[cfg(test)]
pub(crate) fn rectangle(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: x0, y: y0 },
                Point2 { x: x1, y: y0 },
                Point2 { x: x1, y: y1 },
                Point2 { x: x0, y: y1 },
            ],
        },
        holes: Vec::new(),
    }
}

/// Whether `regions` hold a point. One on an outline is in them
/// (Polygon.cpp `contains`).
pub(crate) fn contains(regions: &[ExPolygon], point: Point2) -> bool {
    regions.iter().any(|region| {
        let mut within = false;
        for ring in region.rings() {
            let points = &ring.points;
            for index in 0..points.len() {
                let (a, b) = (points[index], points[(index + 1) % points.len()]);
                if point.y < a.y.min(b.y) || point.y > a.y.max(b.y) {
                    continue;
                }
                let side = i128::from(b.x - a.x) * i128::from(point.y - a.y)
                    - i128::from(point.x - a.x) * i128::from(b.y - a.y);
                if side == 0 && point.x >= a.x.min(b.x) && point.x <= a.x.max(b.x) {
                    return true;
                }
                if (a.y > point.y) != (b.y > point.y) && (side > 0) == (b.y > a.y) {
                    within = !within;
                }
            }
        }
        within
    })
}

/// The nearest point on the outlines of `regions` to `from`, if any
/// (TreeSupport3D.cpp `move_inside` with no distance). Each ring is gone
/// round as there, from the edge that closes it: of two places as near,
/// which a part that is the same on both sides has, the first is taken.
pub(crate) fn nearest_on_outline(regions: &[ExPolygon], from: Point2) -> Option<Point2> {
    let to = |a: Point2, b: Point2| (i128::from(b.x - a.x), i128::from(b.y - a.y));
    let dot = |a: (i128, i128), b: (i128, i128)| a.0 * b.0 + a.1 * b.1;
    let mut best: Option<(i128, Point2)> = None;
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        let [.., mut before, mut start] = ring.points[..] else {
            continue;
        };
        let edge = to(before, start);
        // Whether `from` lies past the end of the edge before this one.
        let mut past = dot(edge, to(before, from)) >= dot(edge, edge);
        for &end in &ring.points {
            let edge = to(start, end);
            let length2 = dot(edge, edge);
            if length2 == 0 {
                start = end;
                continue;
            }
            let along = dot(edge, to(start, from));
            let foot = if along <= 0 {
                // A corner counts where the edges on both sides of it end
                // short of `from`.
                past.then_some(start)
            } else if along >= length2 {
                None
            } else {
                let t = along as f64 / length2 as f64;
                Some(Point2 {
                    x: start.x + (edge.0 as f64 * t) as Coord,
                    y: start.y + (edge.1 as f64 * t) as Coord,
                })
            };
            past = along >= length2;
            if let Some(foot) = foot {
                let away = to(foot, from);
                let distance2 = dot(away, away);
                if best.is_none_or(|(least, _)| distance2 < least) {
                    best = Some((distance2, foot));
                }
            }
            (before, start) = (start, end);
        }
        let _ = before;
    }
    best.map(|(_, point)| point)
}

/// `from` if it lies inside `regions`, or else the nearest point of their
/// outlines (`move_inside_if_outside`).
pub(crate) fn move_inside_if_outside(regions: &[ExPolygon], from: Point2) -> Point2 {
    if contains(regions, from) {
        from
    } else {
        nearest_on_outline(regions, from).unwrap_or(from)
    }
}

/// A ring as an open line that ends where it begins.
pub(crate) fn closed_line(ring: &Polygon) -> Vec<Point2> {
    let mut points = ring.points.clone();
    points.extend(ring.points.first().copied());
    points
}

pub(crate) fn distance(a: Point2, b: Point2) -> f64 {
    // Not `hypot`, whose last bit can be another: points laid this far
    // along a line are cut off to whole units.
    let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    (x * x + y * y).sqrt()
}

pub(crate) fn polyline_length(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        rectangle(scaled(x0), scaled(y0), scaled(x1), scaled(y1))
    }

    /// `Polygon::contains`: a point on a side or a corner is inside, so a
    /// tip that lies there is not moved off it by a unit.
    #[test]
    fn a_point_on_an_outline_is_inside() {
        let area = [ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: 0, y: 0 },
                    Point2 { x: 30, y: 10 },
                    Point2 { x: 30, y: 40 },
                    Point2 { x: 0, y: 40 },
                ],
            },
            holes: vec![Polygon {
                points: vec![
                    Point2 { x: 10, y: 20 },
                    Point2 { x: 10, y: 30 },
                    Point2 { x: 20, y: 30 },
                    Point2 { x: 20, y: 20 },
                ],
            }],
        }];
        let at = |x, y| contains(&area, Point2 { x, y });
        for (x, y) in [
            (0, 0),
            (0, 17),
            (30, 40),
            (12, 40),
            (15, 5),
            (10, 25),
            (15, 20),
        ] {
            assert!(at(x, y), "{x} {y}");
        }
        for (x, y) in [(-1, 40), (31, 40), (15, 4), (12, 25), (-5, 20)] {
            assert!(!at(x, y), "{x} {y}");
        }
    }

    /// The offset of an open line with mitred corners, not a square brush,
    /// open where the ring begins.
    #[test]
    fn an_outline_grown_a_little_keeps_its_corners() {
        let found = outlines(&[square(0.0, 0.0, 1.0, 1.0)], 0.005).unwrap();
        let corner = Point2::from_mm(1.005, 1.005);
        assert_eq!(found[0].contour.points.len(), 6, "{found:?}");
        assert!(found[0].contour.points.contains(&corner), "{found:?}");
    }

    /// Uniting what is one region already drops the points on its sides.
    #[test]
    fn a_region_alone_is_united_too() {
        let mut one = square(0.0, 0.0, 1.0, 1.0);
        one.contour.points.insert(1, Point2::from_mm(0.5, 0.0));
        let found = safe_union(&[one], &[]).unwrap();
        assert_eq!(found[0].contour.points.len(), 4, "{found:?}");
    }

    #[test]
    fn a_square_corner_stays_square() {
        let grown = offset(
            &[rectangle(0, 0, scaled(4.0), scaled(4.0))],
            scaled(1.0),
            MITER,
        );
        assert!((area(&grown.unwrap()) / 1e12 - 36.0).abs() < 1e-6);
    }

    /// Of two places as near the first is taken, from the edge that closes
    /// the ring on (`move_inside`).
    #[test]
    fn the_nearest_place_on_an_outline_is_the_first_of_those_as_near() {
        let around = [square(-2.0, -2.0, 2.0, 2.0)];
        let nearest = |x: f64, y: f64| nearest_on_outline(&around, Point2::from_mm(x, y)).unwrap();
        assert_eq!(nearest(0.0, 0.0), Point2::from_mm(-2.0, 0.0));
        assert_eq!(nearest(1.0, 1.0), Point2::from_mm(2.0, 1.0));
        assert_eq!(nearest(3.0, 0.5), Point2::from_mm(2.0, 0.5));
        assert_eq!(nearest(3.0, 4.0), Point2::from_mm(2.0, 2.0));
        assert_eq!(nearest_on_outline(&[], Point2::from_mm(1.0, 1.0)), None);
    }

    /// A distance is no whole number of units.
    #[test]
    fn regions_grow_by_parts_of_a_unit() {
        let corners = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
        let diamond = [ExPolygon {
            contour: Polygon {
                points: corners.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }];
        let far = |by: f64| extent(&grown(&diamond, by, MITER).unwrap()).unwrap()[2];
        assert_eq!((far(0.000_001), far(0.000_001_4)), (1_000_001, 1_000_002));
    }

    #[test]
    fn an_area_grows_round_an_obstacle_but_not_through_it() {
        // A wall 0.2 mm thick between a seed and the far side.
        let seed = [square(0.0, 0.0, 1.0, 10.0)];
        let wall = [square(1.5, -20.0, 1.7, 20.0)];
        let grown = safe_offset_inc(&seed, scaled(3.0), &wall, scaled(0.15), 0, 1).unwrap();
        // It reaches up to the wall on the near side ...
        assert!(contains(&grown, Point2::from_mm(1.4, 5.0)));
        // ... but not beyond it, as one offset of 3 mm would.
        assert!(!contains(&grown, Point2::from_mm(2.0, 5.0)));
        assert!(!contains(&grown, Point2::from_mm(1.6, 5.0)));
        // Elsewhere it grows the whole way.
        assert!(contains(&grown, Point2::from_mm(-2.9, 5.0)));
    }

    #[test]
    fn a_point_outside_moves_to_the_nearest_edge() {
        let block = [square(0.0, 0.0, 10.0, 10.0)];
        assert_eq!(
            move_inside_if_outside(&block, Point2::from_mm(5.0, 5.0)),
            Point2::from_mm(5.0, 5.0)
        );
        assert_eq!(
            move_inside_if_outside(&block, Point2::from_mm(12.0, 5.0)),
            Point2::from_mm(10.0, 5.0)
        );
        assert!((area(&block) - 1e14).abs() < 1.0);
    }
}
