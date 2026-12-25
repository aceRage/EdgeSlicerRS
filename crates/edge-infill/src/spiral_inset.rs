//! The loops of a solid surface joined into one line that winds from its
//! edge to its middle, or back out (`spiralinset`;
//! Fill/FillSpiralInset.cpp).
//!
//! Not as the reference: whether a loop may be reached straight from the
//! end of the one before is always tried against the surface. There, short
//! of full density, the surface has been moved away by then, and any step
//! over a loop and a half wide breaks the line.

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use edge_medial::ThickPolyline;

use crate::FillError;
use crate::concentric::{How, LoopOrder, holds, nearest_corner, outside_in, rings};

/// One loop: its corners, each once, and the line it is laid as, which
/// ends at the point it begins at and has the same corners.
struct Loop {
    outline: Polygon,
    line: ThickPolyline,
}

/// Winds through `area` in lines of one width, `spacing` wide, `apart`
/// between their middles, from the middle out: how the dense layers of
/// supports are wound at any density (`dont_adjust`).
pub(crate) fn wind_evenly(
    area: &ExPolygon,
    spacing: Coord,
    apart: f64,
    origin: Point2,
) -> Result<Vec<ThickPolyline>, FillError> {
    let mut out = Vec::new();
    for piece in edge_clip::offset(std::slice::from_ref(area), -spacing / 2, Join::MITER)? {
        out.extend(evenly(&piece, spacing, apart, true, origin)?);
    }
    Ok(out)
}

fn evenly(
    piece: &ExPolygon,
    spacing: Coord,
    apart: f64,
    outward: bool,
    origin: Point2,
) -> Result<Vec<ThickPolyline>, FillError> {
    let apart = apart as Coord;
    let rings = rings(piece, spacing, apart)?;
    let loops: Vec<Loop> = (outside_in(&rings, origin).into_iter())
        .map(|at| Loop::even(&rings[at], spacing as f64))
        .collect();
    Ok(chained(&loops, apart as f64, piece, true, outward, None)?)
}

/// Winds through `area`, whose lines lie half a line inside it. The lines
/// come in the order they are to be laid, each from its first point.
/// `origin` is as for the loops of `concentric`.
pub(crate) fn wind(
    area: &ExPolygon,
    how: &How,
    origin: Point2,
) -> Result<Vec<ThickPolyline>, FillError> {
    let spacing = scaled(how.spacing);
    let outward = how.order != LoopOrder::Inward;
    let mut out = Vec::new();
    for piece in edge_clip::offset(std::slice::from_ref(area), -spacing / 2, Join::MITER)? {
        let Some(fitted) = how.fitted() else {
            let apart = spacing as f64 / how.density;
            out.extend(evenly(&piece, spacing, apart, outward, origin)?);
            continue;
        };
        let mut closed = Vec::new();
        let mut open = Vec::new();
        for wall in fitted.walls(&piece)? {
            if wall.closed {
                let mut outline = wall.line.points.clone();
                outline.pop();
                closed.push(Loop {
                    outline: Polygon { points: outline },
                    line: wall.line,
                });
            } else {
                open.push(wall.line);
            }
        }
        let apart = fitted.apart as f64;
        let spirals = chained(
            &nested(closed),
            apart,
            &piece,
            false,
            outward,
            how.start.as_ref(),
        )?;
        out.extend(with_open_walls(spirals, open, outward));
    }
    Ok(out)
}

impl Loop {
    /// A loop of one width.
    fn even(ring: &Polygon, width: f64) -> Loop {
        let mut points = ring.points.clone();
        points.extend(ring.points.first().copied());
        Loop {
            outline: ring.clone(),
            line: ThickPolyline {
                widths: vec![width; 2 * ring.points.len()],
                points,
                open_ends: (true, true),
            },
        }
    }

    /// The line begun, and so ended, at this corner.
    fn begun_at(&self, corner: usize) -> ThickPolyline {
        let mut line = self.line.clone();
        line.points.pop();
        line.points.rotate_left(corner);
        line.widths.rotate_left(2 * corner);
        line.points.push(line.points[0]);
        line
    }
}

/// Loops put in the order they lie in one another: each, then all inside
/// it. Walls come by how many lie between them and the edge, which round a
/// hole is not that.
fn nested(loops: Vec<Loop>) -> Vec<Loop> {
    let count = loops.len();
    let around: Vec<Vec<usize>> = (0..count)
        .map(|inner| {
            let point = loops[inner].outline.points[0];
            (0..count)
                .filter(|&outer| outer != inner && holds(&loops[outer].outline, point))
                .collect()
        })
        .collect();
    // The deepest of those round a loop is the one it lies next in.
    let parent = |inner: usize| -> Option<usize> {
        around[inner].iter().copied().reduce(|best, other| {
            if around[other].len() > around[best].len() {
                other
            } else {
                best
            }
        })
    };
    let parents: Vec<Option<usize>> = (0..count).map(parent).collect();
    let mut within: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut waiting = Vec::new();
    for at in (0..count).rev() {
        match parents[at] {
            Some(outer) => within[outer].push(at),
            None => waiting.push(at),
        }
    }
    let mut loops: Vec<Option<Loop>> = loops.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(count);
    while let Some(at) = waiting.pop() {
        out.extend(loops[at].take());
        waiting.append(&mut within[at]);
    }
    out
}

/// Joins `loops`, `apart` from one to the next and each before what lies
/// inside it, into as few lines as go without crossing what is laid
/// (`generate_spiral_insets`). With `plug`, the hole the innermost leaves
/// is filled by running on into its middle.
fn chained(
    loops: &[Loop],
    apart: f64,
    area: &ExPolygon,
    plug: bool,
    outward: bool,
    start: Option<&crate::air::LoopStart>,
) -> Result<Vec<ThickPolyline>, ClipError> {
    // A bridge's is moved to where it is held.
    let start_corner = |ring: &Polygon| {
        let corner = start_corner(ring);
        start.map_or(corner, |start| {
            start.corner(&ring.points, ring.points[corner])
        })
    };
    // The way across is laid, not travelled: it may be a little over the
    // distance between two loops anywhere, up to four times that where it
    // stays within the area, as into a sharp corner, and never more.
    let reachable = |from: Point2, to: Point2| -> Result<bool, ClipError> {
        let long = distance(from, to);
        if long > 4.0 * apart {
            return Ok(false);
        }
        if long <= 1.5 * apart {
            return Ok(true);
        }
        let inside = edge_clip::clip_lines(&[vec![from, to]], std::slice::from_ref(area))?;
        let kept: f64 = (inside.iter())
            .map(|line| distance(line[0], line[line.len() - 1]))
            .sum();
        Ok(kept >= long - 10.0)
    };
    let mut out = Vec::new();
    // The line so far, and the innermost loop in it.
    let mut so_far: Option<(ThickPolyline, usize)> = None;
    let finish = |(mut line, innermost): (ThickPolyline, usize)| {
        let ring = &loops[innermost].outline;
        if plug && let Some(middle) = middle(ring) {
            let end = last(&line);
            let hollow = edge_clip::offset(
                &[ExPolygon {
                    contour: wound_left(ring),
                    holes: Vec::new(),
                }],
                -(0.5 * apart) as Coord,
                Join::MITER,
            )?;
            if !hollow.is_empty()
                && middle != end
                && distance(end, middle) <= 2.0 * apart
                && holds(ring, middle)
                && reachable(end, middle)?
            {
                let width = line.widths[line.widths.len() - 1];
                line.points.push(middle);
                line.widths.extend([width, width]);
            }
        }
        Ok::<_, ClipError>(line)
    };
    for (index, ring) in loops.iter().enumerate() {
        if ring.outline.points.len() < 2 {
            continue;
        }
        let mut next = None;
        if let Some((line, innermost)) = &so_far {
            let end = last(line);
            let begun = ring.begun_at(nearest_corner(&ring.outline, end).0);
            if holds(&loops[*innermost].outline, begun.points[0])
                && reachable(end, begun.points[0])?
            {
                next = Some(begun);
            }
        }
        if next.is_none()
            && let Some(done) = so_far.take()
        {
            out.push(finish(done)?);
        }
        let mut next = next.unwrap_or_else(|| ring.begun_at(start_corner(&ring.outline)));
        // Room for the way into the next loop; the last one needs half.
        let room = if index + 1 == loops.len() { 0.5 } else { 1.0 };
        let room = room_at_end(&next, room * apart);
        clip_end(&mut next, room);
        if next.points.len() < 2 {
            continue;
        }
        so_far = Some(match so_far.take() {
            None => (next, index),
            Some((line, _)) => (joined(line, next), index),
        });
    }
    if let Some(done) = so_far {
        out.push(finish(done)?);
    }
    if outward {
        out.reverse();
        out.iter_mut().for_each(turn);
    }
    Ok(out)
}

/// Puts the walls that are no loops, mostly down the middle of a piece,
/// beside the middle of the spiral nearest each: before one that winds
/// out from there, after one that ends there.
fn with_open_walls(
    spirals: Vec<ThickPolyline>,
    open: Vec<ThickPolyline>,
    outward: bool,
) -> Vec<ThickPolyline> {
    if spirals.is_empty() {
        return open;
    }
    let middle = |spiral: &ThickPolyline| {
        if outward {
            spiral.points[0]
        } else {
            last(spiral)
        }
    };
    let ends = |wall: &ThickPolyline| [wall.points[0], last(wall)];
    let mut beside: Vec<Vec<ThickPolyline>> = vec![Vec::new(); spirals.len()];
    for wall in open {
        let away = |spiral: &ThickPolyline| {
            let [a, b] = ends(&wall).map(|end| distance(end, middle(spiral)));
            a.min(b)
        };
        let nearest = (0..spirals.len())
            .min_by(|&a, &b| away(&spirals[a]).total_cmp(&away(&spirals[b])))
            .unwrap_or(0);
        beside[nearest].push(wall);
    }
    let mut out = Vec::new();
    for (spiral, mut walls) in spirals.into_iter().zip(beside) {
        let mut at = middle(&spiral);
        let mut chain = Vec::with_capacity(walls.len());
        while let Some((_, turned, nearest)) = (walls.iter().enumerate())
            .flat_map(|(index, wall)| {
                let [a, b] = ends(wall).map(|end| distance(end, at));
                [(a, false, index), (b, true, index)]
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            let mut wall = walls.swap_remove(nearest);
            if turned {
                turn(&mut wall);
            }
            at = last(&wall);
            chain.push(wall);
        }
        if outward {
            chain.reverse();
            chain.iter_mut().for_each(turn);
            out.append(&mut chain);
            out.push(spiral);
        } else {
            out.push(spiral);
            out.append(&mut chain);
        }
    }
    out
}

fn distance(a: Point2, b: Point2) -> f64 {
    ((a.x - b.x) as f64).hypot((a.y - b.y) as f64)
}

fn last(line: &ThickPolyline) -> Point2 {
    line.points[line.points.len() - 1]
}

fn turn(line: &mut ThickPolyline) {
    line.points.reverse();
    line.widths.reverse();
}

fn wound_left(ring: &Polygon) -> Polygon {
    let mut ring = ring.clone();
    if ring.signed_area_mm2() < 0.0 {
        ring.points.reverse();
    }
    ring
}

/// The middle of what a ring holds.
fn middle(ring: &Polygon) -> Option<Point2> {
    let first = *ring.points.first()?;
    let (mut twice, mut x, mut y) = (0.0, 0.0, 0.0);
    for (a, b) in (ring.points.iter()).zip(ring.points.iter().cycle().skip(1)) {
        let [ax, ay, bx, by] =
            [a.x - first.x, a.y - first.y, b.x - first.x, b.y - first.y].map(|v| v as f64);
        let cross = ax * by - ay * bx;
        twice += cross;
        x += (ax + bx) * cross;
        y += (ay + by) * cross;
    }
    (twice != 0.0).then(|| Point2 {
        x: first.x + (x / (3.0 * twice)).round() as Coord,
        y: first.y + (y / (3.0 * twice)).round() as Coord,
    })
}

/// The corner a spiral starts at, which every loop further in then follows
/// (`find_spiral_start_corner`): one within five degrees of square if there
/// is any, or else the widest, as the way to the next loop is longest from
/// a sharp one; none that points inwards, away from which the next loop
/// moves.
fn start_corner(ring: &Polygon) -> usize {
    let points = &ring.points;
    let count = points.len();
    let left = if ring.signed_area_mm2() > 0.0 {
        1.0
    } else {
        -1.0
    };
    // The cosine at 85° and at 179°, beyond which it is no corner.
    let (mut squarest, mut widest) = ((0.08716, None), (1.0, None));
    for at in 0..count {
        let (before, corner, after) = (
            points[(at + count - 1) % count],
            points[at],
            points[(at + 1) % count],
        );
        let (ax, ay) = ((corner.x - before.x) as f64, (corner.y - before.y) as f64);
        let (bx, by) = ((after.x - corner.x) as f64, (after.y - corner.y) as f64);
        let long = ax.hypot(ay) * bx.hypot(by);
        if long == 0.0 || left * (ax * by - ay * bx) <= 0.0 {
            continue;
        }
        let cos = -(ax * bx + ay * by) / long;
        if cos.abs() < squarest.0 {
            squarest = (cos.abs(), Some(at));
        }
        if cos > -0.99985 && cos < widest.0 {
            widest = (cos, Some(at));
        }
    }
    squarest.1.or(widest.1).unwrap_or(0)
}

/// How much a loop's end is cut back so as not to lie on the way into the
/// next, `gap` away from it (`loop_clip_length`).
fn room_at_end(line: &ThickPolyline, gap: f64) -> f64 {
    let points = &line.points;
    let (before, end, after) = (points[points.len() - 2], last(line), points[1]);
    let (ax, ay) = ((end.x - before.x) as f64, (end.y - before.y) as f64);
    let (bx, by) = ((after.x - end.x) as f64, (after.y - end.y) as f64);
    let turned = (ax * by - ay * bx).abs().atan2(ax * bx + ay * by);
    if turned > std::f64::consts::FRAC_PI_4 && turned < 2.0 * std::f64::consts::FRAC_PI_3 {
        gap / turned.sin()
    } else {
        gap
    }
}

/// Cuts `long` off the end, the width there what it was at that place;
/// nothing is left of a line no longer.
fn clip_end(line: &mut ThickPolyline, mut long: f64) {
    while long > 0.0 && line.points.len() >= 2 {
        let count = line.points.len();
        let (from, to) = (line.points[count - 2], line.points[count - 1]);
        let step = distance(from, to);
        if step > long {
            let share = long / step;
            line.points[count - 1] = Point2 {
                x: to.x + ((from.x - to.x) as f64 * share) as Coord,
                y: to.y + ((from.y - to.y) as f64 * share) as Coord,
            };
            let ends = &mut line.widths[2 * count - 4..];
            ends[1] = ends[0] + (ends[1] - ends[0]) * (1.0 - share);
            return;
        }
        line.points.pop();
        line.widths.truncate(2 * count - 4);
        long -= step;
    }
    if line.points.len() < 2 {
        line.points.clear();
        line.widths.clear();
    }
}

/// One line run on into another, its width changing over the way across.
fn joined(mut line: ThickPolyline, next: ThickPolyline) -> ThickPolyline {
    if last(&line) == next.points[0] {
        line.points.extend_from_slice(&next.points[1..]);
    } else {
        let width = line.widths[line.widths.len() - 1];
        line.widths.extend([width, next.widths[0]]);
        line.points.extend(next.points);
    }
    line.widths.extend(next.widths);
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NarrowFill;
    use crate::concentric::{Follow, fill};
    use edge_extrusion::{ExtrusionPath, Flow, Role};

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
            follow: Follow::Spiral,
            order,
            spacing: flow.spacing,
            density,
            smooth: None,
            with: NarrowFill {
                nozzle: 0.4,
                seam_gap: edge_config::FloatOrPercent::Value(0.1),
            },
            part: 0,
            height: 0.2,
            start: None,
        };
        fill(area, &flow, &how, Point2::from_mm(0.0, 0.0)).unwrap()
    }

    /// The paths put together where one begins at the end of the last.
    fn runs(paths: &[ExtrusionPath]) -> Vec<Vec<Point2>> {
        let mut out: Vec<Vec<Point2>> = Vec::new();
        for path in paths {
            match out.last_mut() {
                Some(run) if run.last() == path.points.first() => {
                    run.extend_from_slice(&path.points[1..]);
                }
                _ => out.push(path.points.clone()),
            }
        }
        out
    }

    fn covered(paths: &[ExtrusionPath]) -> f64 {
        (paths.iter())
            .map(|path| {
                let long: f64 = (path.points.windows(2))
                    .map(|pair| distance(pair[0], pair[1]))
                    .sum();
                long / edge_geom::UNITS_PER_MM * path.flow.spacing
            })
            .sum()
    }

    /// How far a point is from the edge of a 10 mm square.
    fn depth(p: Point2) -> f64 {
        let of = |v: i64| (v as f64 / 1e6).min(10.0 - v as f64 / 1e6);
        of(p.x).min(of(p.y))
    }

    #[test]
    fn a_square_is_filled_with_one_line_wound_out_or_in() {
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: Vec::new(),
        };
        for density in [1.0, 0.5] {
            for (order, out) in [
                (LoopOrder::Default, true),
                (LoopOrder::Outward, true),
                (LoopOrder::Inward, false),
            ] {
                let paths = laid(&area, density, order);
                let runs = runs(&paths);
                assert_eq!(runs.len(), 1, "{order:?} at {density}");
                let ends = [runs[0][0], runs[0][runs[0].len() - 1]].map(depth);
                let (middle, edge) = if out {
                    (ends[0], ends[1])
                } else {
                    (ends[1], ends[0])
                };
                assert!(middle > 4.0 && edge < 0.5, "{order:?}: {ends:?}");
                let share = covered(&paths) / (100.0 * density);
                assert!((0.93..=1.1).contains(&share), "{density}: {share}");
            }
        }
    }

    #[test]
    fn a_spiral_breaks_off_rather_than_cross_a_hole() {
        let mut hole = square(4.0, 6.0);
        hole.points.reverse();
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: vec![hole],
        };
        let paths = laid(&area, 1.0, LoopOrder::Default);
        let within = |p: Point2| {
            [p.x, p.y]
                .iter()
                .all(|v| (4_100_000..=5_900_000).contains(v))
        };
        for path in &paths {
            for pair in path.points.windows(2) {
                for step in 0..=10 {
                    let at = |a: i64, b: i64| a + (b - a) * step / 10;
                    let p = Point2 {
                        x: at(pair[0].x, pair[1].x),
                        y: at(pair[0].y, pair[1].y),
                    };
                    assert!(!within(p), "{p:?}");
                }
            }
        }
        let share = covered(&paths) / 96.0;
        assert!((0.93..=1.05).contains(&share), "{share}");
    }

    #[test]
    fn a_spiral_starts_at_a_square_corner_or_else_the_widest() {
        let ring = |points: &[(f64, f64)]| Polygon {
            points: points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        };
        // A sharp corner first, then a square one.
        let triangle = ring(&[(0.0, 0.0), (10.0, 0.0), (10.0, 4.0)]);
        assert_eq!(start_corner(&triangle), 1);
        // None square: the widest that points outwards.
        let arrow = ring(&[(0.0, 0.0), (5.0, 2.0), (10.0, 0.0), (5.0, 7.0)]);
        assert_eq!(start_corner(&arrow), 3);
    }

    #[test]
    fn a_line_is_cut_back_with_its_width() {
        let p = |x: f64| Point2::from_mm(x, 0.0);
        let mut line = ThickPolyline {
            points: vec![p(0.0), p(1.0), p(3.0)],
            widths: vec![4.0, 4.0, 4.0, 8.0],
            open_ends: (true, true),
        };
        clip_end(&mut line, 0.5e6);
        assert_eq!(line.points, [p(0.0), p(1.0), p(2.5)]);
        assert_eq!(line.widths, [4.0, 4.0, 4.0, 7.0]);
        clip_end(&mut line, 9e6);
        assert!(line.points.is_empty() && line.widths.is_empty());
    }
}
