//! Loops that follow the edge of an area inwards (`concentric`;
//! Fill/FillConcentric.cpp): lines of one width where they lie apart, walls
//! of changing width where the area is filled full. Or loops that follow
//! its outer edge alone and stop at the holes (`contourconcentric`).
//!
//! Not as the reference: a wall that is no loop keeps its whole length.
//! There it loses the seam gap from its end, as a loop does, though it
//! has no seam; of the loops of narrow solid areas, which are laid by the
//! same code, the reference has that put right (FillConcentricInternal.cpp).

use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use edge_medial::ThickPolyline;

use crate::narrow::{self, Ties};
use crate::{FillError, NarrowFill};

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

/// What the loops of a fill follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Every edge of the area, its holes' too (`concentric`).
    Edges,
    /// The outer edge alone; the holes interrupt the loops
    /// (`contourconcentric`).
    Contour,
    /// Every edge, in one line that winds from each loop on into the next
    /// (`spiralinset`).
    Spiral,
}

/// Which surfaces are filled with loops, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loops {
    pub top: Option<(Follow, LoopOrder)>,
    pub bottom: Option<(Follow, LoopOrder)>,
    /// Solid fill inside the part.
    pub solid: Option<Follow>,
    /// The nozzle the walls are shares of, and the seam gap.
    pub with: NarrowFill,
}

/// How the loops of one surface are laid.
pub(crate) struct How {
    pub role: Role,
    pub follow: Follow,
    pub order: LoopOrder,
    /// A line's width of spacing, in mm, and the share of the area covered.
    pub spacing: f64,
    pub density: f64,
    /// How the corners of loops that lie apart are rounded: the factor and
    /// the tolerance in units.
    pub smooth: Option<(f64, f64)>,
    pub with: NarrowFill,
    pub part: u32,
    /// The height of the layer, which a bridge's thread may not have.
    pub height: f64,
    /// Where the loops of a bridge begin.
    pub start: Option<crate::air::LoopStart>,
}

/// How walls of changing width are fitted to an area.
#[derive(Clone, Copy)]
pub(crate) struct Fitted {
    /// How far apart they are, in units, and what of that each lays.
    pub apart: Coord,
    pub share: f64,
    height: f64,
    /// The nozzle they are shares of.
    nozzle: f64,
}

impl How {
    /// Walls of changing width where the area is filled full; None where
    /// loops lie apart. A bridge's are fitted at any density, as gaps
    /// between them would be holes in it (FillConcentric.cpp and
    /// FillSpiralInset.cpp `_fill_surface_single`).
    pub(crate) fn fitted(&self) -> Option<Fitted> {
        let share = match self.role {
            Role::BridgeInfill => self.density,
            _ if self.density > 0.9999 => 1.0,
            _ => return None,
        };
        Some(Fitted {
            apart: match share {
                1.0 => scaled(self.spacing),
                _ => (scaled(self.spacing) as f64 / share) as Coord,
            },
            share,
            height: self.height,
            nozzle: self.with.nozzle / share,
        })
    }
}

impl Fitted {
    /// The walls of what `piece`, the lines' middles' edge, takes.
    pub(crate) fn walls(&self, piece: &ExPolygon) -> Result<Vec<narrow::Wall>, FillError> {
        let mut walls = Vec::new();
        for grown in edge_clip::offset(std::slice::from_ref(piece), self.apart / 2, Join::MITER)? {
            walls.extend(narrow::walls(
                &grown,
                self.apart,
                self.height,
                self.nozzle,
                self.nozzle,
            )?);
        }
        if self.share != 1.0 {
            for wall in &mut walls {
                for width in &mut wall.line.widths {
                    *width *= self.share;
                }
            }
        }
        Ok(walls)
    }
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
    let gap = how.with.gap(flow);
    // Cut at the holes after, where the loops pass over them.
    let whole;
    let (area, holes) = match how.follow {
        Follow::Edges | Follow::Spiral => (area, &[][..]),
        Follow::Contour => {
            whole = ExPolygon {
                contour: area.contour.clone(),
                holes: Vec::new(),
            };
            (&whole, &area.holes[..])
        }
    };
    let mut lines: Vec<ThickPolyline> = Vec::new();
    if how.follow == Follow::Spiral {
        lines = crate::spiral_inset::wind(area, how, origin)?;
    } else if let Some(fitted) = how.fitted() {
        for piece in edge_clip::offset(std::slice::from_ref(area), -spacing / 2, Join::MITER)? {
            let mut walls = fitted.walls(&piece)?;
            match how.order {
                LoopOrder::Default => {}
                LoopOrder::Inward => walls.sort_by_key(|wall| wall.inset),
                LoopOrder::Outward => walls.sort_by_key(|wall| std::cmp::Reverse(wall.inset)),
            }
            let ties = how.start.as_ref().map_or(Ties::First, Ties::Held);
            let mut last_end = origin;
            for wall in walls {
                lines.extend(wall.laid_from(&mut last_end, gap, ties));
            }
            if how.order == LoopOrder::Default {
                narrow::by_shortest_traverse(&mut lines);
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
    if !holes.is_empty() {
        lines = cut_at_holes(lines, holes, how, gap)?;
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

/// What of `loops` lies outside `holes`, in the order it is to be laid
/// (`FillContourConcentric::cut_at_holes`): the pieces end as near a hole as
/// straight lines do. In a set order the pieces of a loop follow one another
/// along it, from the end nearest where the loop before ended; otherwise all
/// of them are laid in the order that takes the least travel.
fn cut_at_holes(
    loops: Vec<ThickPolyline>,
    holes: &[Polygon],
    how: &How,
    gap: f64,
) -> Result<Vec<ThickPolyline>, ClipError> {
    let holes: Vec<ExPolygon> = holes
        .iter()
        .map(|hole| ExPolygon {
            contour: Polygon {
                points: hole.points.iter().rev().copied().collect(),
            },
            holes: Vec::new(),
        })
        .collect();
    let grown = edge_clip::offset(&holes, scaled(0.5 * how.spacing), Join::MITER)?;
    if grown.is_empty() {
        return Ok(loops);
    }
    let edges: Vec<(Point2, Point2)> = (grown.iter().flat_map(ExPolygon::rings))
        .flat_map(|ring| {
            let next = ring.points.iter().cycle().skip(1);
            ring.points.iter().copied().zip(next.copied())
        })
        .collect();
    let lengthen = scaled(0.45 * how.spacing) as f64;
    let mut out: Vec<ThickPolyline> = Vec::new();
    for line in loops {
        let mut pieces = cut(&line, &grown, &edges, lengthen, gap + EPSILON);
        let whole = pieces.len() == 1 && pieces[0].points == line.points;
        if how.order != LoopOrder::Default
            && !whole
            && let Some(last) = out.last()
        {
            start_nearest(&mut pieces, last.points[last.points.len() - 1]);
        }
        out.extend(pieces);
    }
    if how.order != LoopOrder::Default {
        return Ok(out);
    }
    let ends: Vec<[Point2; 2]> = (out.iter())
        .map(|line| [line.points[0], line.points[line.points.len() - 1]])
        .collect();
    let mut left: Vec<Option<ThickPolyline>> = out.into_iter().map(Some).collect();
    Ok(edge_extrusion::chain(&ends, &|_| true, None)
        .into_iter()
        .filter_map(|(at, turned)| {
            let mut line = left[at].take()?;
            if turned {
                line.points.reverse();
                line.widths.reverse();
            }
            Some(line)
        })
        .collect())
}

/// libslic3r's `SCALED_EPSILON`.
const EPSILON: f64 = 100.0;

/// The pieces of `line` outside `holes`, whose edges are `edges`, each
/// carried on by `lengthen` where it was cut; a line whose ends lie no
/// further apart than `closed` is a loop, and not cut where it begins
/// (`cut_loop`).
fn cut(
    line: &ThickPolyline,
    holes: &[ExPolygon],
    edges: &[(Point2, Point2)],
    lengthen: f64,
    closed: f64,
) -> Vec<ThickPolyline> {
    let at = |a: Point2, b: Point2, t: f64| Point2 {
        x: a.x + ((b.x - a.x) as f64 * t).round() as i64,
        y: a.y + ((b.y - a.y) as f64 * t).round() as i64,
    };
    let in_hole = |a: Point2, b: Point2, t: f64| {
        let middle = at(a, b, t);
        holes.iter().any(|hole| {
            self::holds(&hole.contour, middle)
                && !hole.holes.iter().any(|ring| self::holds(ring, middle))
        })
    };
    let mut pieces: Vec<ThickPolyline> = Vec::new();
    let mut open = false;
    let mut was_cut = false;
    for (index, ends) in line.points.windows(2).enumerate() {
        let (a, b) = (ends[0], ends[1]);
        if a == b {
            continue;
        }
        let mut stops = vec![0.0, 1.0];
        stops.extend((edges.iter()).filter_map(|&(c, d)| crossing((a, b), (c, d))));
        stops.sort_by(f64::total_cmp);
        let (w0, w1) = (line.widths[2 * index], line.widths[2 * index + 1]);
        for pair in stops.windows(2) {
            let (from, to) = (at(a, b, pair[0]), at(a, b, pair[1]));
            if from == to {
                continue;
            }
            if in_hole(a, b, 0.5 * (pair[0] + pair[1])) {
                (open, was_cut) = (false, true);
                continue;
            }
            if !open {
                pieces.push(ThickPolyline {
                    points: vec![from],
                    widths: Vec::new(),
                    open_ends: (true, true),
                });
                open = true;
            }
            let piece = pieces.last_mut().expect("one was begun");
            piece.points.push(to);
            piece
                .widths
                .extend([pair[0], pair[1]].map(|t| w0 + t * (w1 - w0)));
        }
    }
    if !was_cut {
        return vec![line.clone()];
    }
    let (start, end) = (line.points[0], line.points[line.points.len() - 1]);
    let apart = |a: Point2, b: Point2| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
    if pieces.len() > 1
        && pieces[0].points[0] == start
        && pieces[pieces.len() - 1].points.last() == Some(&end)
        && apart(start, end) <= closed
    {
        let first = pieces.remove(0);
        let last = pieces.last_mut().expect("two or more");
        if start == end {
            last.points.pop();
        } else {
            let width = last.widths[last.widths.len() - 1];
            last.widths.extend([width, first.widths[0]]);
        }
        last.points.extend(first.points);
        last.widths.extend(first.widths);
    }
    for piece in &mut pieces {
        // A point `lengthen` on from `a`, coming from `b`.
        let on = |a: Point2, b: Point2| at(a, b, -lengthen / apart(a, b));
        if piece.points[0] != start {
            let new = on(piece.points[0], piece.points[1]);
            piece.points.insert(0, new);
            let width = piece.widths[0];
            piece.widths.splice(0..0, [width, width]);
        }
        let count = piece.points.len();
        if piece.points[count - 1] != end {
            piece
                .points
                .push(on(piece.points[count - 1], piece.points[count - 2]));
            let width = piece.widths[piece.widths.len() - 1];
            piece.widths.extend([width, width]);
        }
    }
    pieces
}

/// How far along `line`, from 0 to 1, `edge` crosses it.
fn crossing((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> Option<f64> {
    if a.x.max(b.x) < c.x.min(d.x)
        || c.x.max(d.x) < a.x.min(b.x)
        || a.y.max(b.y) < c.y.min(d.y)
        || c.y.max(d.y) < a.y.min(b.y)
    {
        return None;
    }
    let side = |p: Point2, q: Point2, r: Point2| {
        i128::from(q.x - p.x) * i128::from(r.y - p.y)
            - i128::from(q.y - p.y) * i128::from(r.x - p.x)
    };
    let (from, to) = (side(c, d, a), side(c, d, b));
    if from == to || (from > 0) == (to > 0) || (side(a, b, c) > 0) == (side(a, b, d) > 0) {
        return None;
    }
    Some(from as f64 / (from - to) as f64)
}

/// Puts the pieces of a loop in their order along it, begun at whichever
/// end of a piece lies nearest `point` (`start_nearest_to`).
fn start_nearest(pieces: &mut [ThickPolyline], point: Point2) {
    let apart = |p: Point2| {
        let (dx, dy) = (i128::from(p.x - point.x), i128::from(p.y - point.y));
        dx * dx + dy * dy
    };
    let nearest = (pieces.iter().enumerate())
        .flat_map(|(index, piece)| {
            let ends = [piece.points[0], piece.points[piece.points.len() - 1]];
            [
                (apart(ends[0]), index, false),
                (apart(ends[1]), index, true),
            ]
        })
        .min_by_key(|&(apart, ..)| apart);
    let Some((_, mut nearest, from_end)) = nearest else {
        return;
    };
    if from_end {
        pieces.reverse();
        for piece in pieces.iter_mut() {
            piece.points.reverse();
            piece.widths.reverse();
        }
        nearest = pieces.len() - 1 - nearest;
    }
    pieces.rotate_left(nearest);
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
        let mut rings = rings(&start, line, step)?;
        if let Some((factor, tolerance)) = smooth {
            let most = 0.5 * step as f64;
            crate::smooth::smooth_rings(&mut rings, factor, tolerance, most, &[start]);
        }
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

/// The edges of `start`, then of what is left of it a `step` further in, for
/// as long as anything is: narrow necks are dropped on the way, as in the
/// reference, by shrinking half a `line` too far and growing back.
pub(crate) fn rings(
    start: &ExPolygon,
    line: Coord,
    step: Coord,
) -> Result<Vec<Polygon>, ClipError> {
    let mut rings: Vec<Polygon> = start.rings().cloned().collect();
    let mut last = vec![start.clone()];
    while !last.is_empty() {
        last = edge_clip::offset2(&last, -(step + line / 2), line / 2, Join::MITER)?;
        rings.extend(last.iter().flat_map(ExPolygon::rings).cloned());
    }
    rings.retain(|ring| ring.points.len() >= 3);
    Ok(rings)
}

/// The order of `rings` from the outside in: a loop, then all that lies
/// within it, the nearest first.
pub(crate) fn outside_in(rings: &[Polygon], origin: Point2) -> Vec<usize> {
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

/// The corner of `ring` nearest `to`, and how far off it is: the last of
/// those as near, as the reference takes (Point.cpp `nearest_point_index`),
/// which on a part that mirrors itself decides where every loop begins.
pub(crate) fn nearest_corner(ring: &Polygon, to: Point2) -> (usize, f64) {
    ring.points
        .iter()
        .enumerate()
        .map(|(corner, point)| {
            (
                corner,
                ((point.x - to.x) as f64).hypot((point.y - to.y) as f64),
            )
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .unwrap_or((0, f64::INFINITY))
}

/// Whether `point` lies inside `ring`, whichever way round the ring goes.
pub(crate) fn holds(ring: &Polygon, point: Point2) -> bool {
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
        followed(area, density, Follow::Edges, order)
    }

    fn followed(
        area: &ExPolygon,
        density: f64,
        follow: Follow,
        order: LoopOrder,
    ) -> Vec<ExtrusionPath> {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap();
        in_flow(area, &flow, Role::TopSolidInfill, density, follow, order)
    }

    fn in_flow(
        area: &ExPolygon,
        flow: &Flow,
        role: Role,
        density: f64,
        follow: Follow,
        order: LoopOrder,
    ) -> Vec<ExtrusionPath> {
        let how = How {
            role,
            follow,
            order,
            spacing: flow.spacing,
            density,
            smooth: None,
            with: NarrowFill {
                nozzle: 0.4,
                seam_gap: edge_config::FloatOrPercent::Value(0.1),
            },
            part: 3,
            height: 0.2,
            start: None,
        };
        fill(area, flow, &how, Point2::from_mm(0.0, 0.0)).unwrap()
    }

    /// `bridge_pattern` at a `bridge_density` of 80%: the loops of round
    /// threads lie that much further apart, are fitted to the area all the
    /// same, and come in the order asked for.
    #[test]
    fn a_bridges_loops_are_fitted_at_any_density() {
        let flow = Flow::new(0.45, 0.2, 0.4).unwrap().bridging(1.0, true);
        let area = ExPolygon {
            contour: square(0.0, 10.0),
            holes: Vec::new(),
        };
        let lay = |follow, order| {
            let role = Role::BridgeInfill;
            in_flow(&area, &flow, role, 0.8, follow, order)
        };
        let loops = lay(Follow::Contour, LoopOrder::Inward);
        // 10.1125 mm for lines 0.5625 mm apart: 18, each a little less.
        assert_eq!(loops.len(), 9);
        let apart = 10.1125 / 18.0;
        for (at, path) in loops.iter().enumerate() {
            assert!((depth(path) - (0.225 + apart * at as f64)).abs() < 0.01);
            assert_eq!(path.flow.height, 0.4);
            let share = path.flow.mm3_per_mm() / flow.mm3_per_mm();
            assert!((share - apart / 0.5625).abs() < 0.01, "{share}");
        }
        let out = lay(Follow::Contour, LoopOrder::Outward);
        assert!(depth(&out[0]) > 4.0 && depth(&out[8]) < 0.3);
        // As one line, begun at the edge.
        let wound = lay(Follow::Spiral, LoopOrder::Inward);
        assert!(depth(&wound[0]) < 0.3);
        let breaks = wound.windows(2);
        assert!(
            breaks
                .into_iter()
                .all(|two| two[0].points.last() == two[1].points.first())
        );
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

    /// A 10 mm square with a hole 2 mm across, 1 mm in from its left side.
    fn holed() -> ExPolygon {
        let mut hole = square(4.0, 6.0);
        for point in &mut hole.points {
            point.x -= scaled(3.0);
        }
        hole.points.reverse();
        ExPolygon {
            contour: square(0.0, 10.0),
            holes: vec![hole],
        }
    }

    #[test]
    fn loops_along_the_contour_stop_at_a_hole() {
        let spacing = Flow::new(0.45, 0.2, 0.4).unwrap().spacing;
        let area = holed();
        let hole = &area.holes[0];
        // How near the hole's edge a line may come: half a spacing less the
        // 0.45 it is carried on by.
        for density in [1.0, 0.5] {
            for order in [LoopOrder::Default, LoopOrder::Inward, LoopOrder::Outward] {
                let paths = followed(&area, density, Follow::Contour, order);
                let points = || paths.iter().flat_map(|path| &path.points);
                assert!(!points().any(|&point| holds(hole, point)));
                let gap = points()
                    .map(|point| {
                        let of = |v: i64, middle: f64| (v as f64 / 1e6 - middle).abs() - 1.0;
                        of(point.x, 2.0).max(of(point.y, 5.0))
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!((gap - 0.05 * spacing).abs() < 0.002, "{gap}");
                // From the edge to the hole the loops are whole, and the
                // same as if the hole were not there.
                let edge = scaled(1.0 - 0.5 * spacing) as f64 / 1e6;
                let kept = |area: &ExPolygon, follow| {
                    let mut deep: Vec<i64> = (followed(area, density, follow, order).iter())
                        .filter(|path| {
                            (path.points.iter()).all(|p| {
                                let of = |v: i64| (v as f64 / 1e6).min(10.0 - v as f64 / 1e6);
                                of(p.x).min(of(p.y)) < edge
                            })
                        })
                        .map(|path| (path.length_mm() * 100.0).round() as i64)
                        .collect();
                    deep.sort_unstable();
                    deep
                };
                let filled = ExPolygon {
                    contour: area.contour.clone(),
                    holes: Vec::new(),
                };
                assert_eq!(kept(&area, Follow::Contour), kept(&filled, Follow::Edges));
            }
        }
        // In order, loop after loop, whole or in pieces.
        let deepest = |path: &ExtrusionPath| {
            let of = |v: i64| (v as f64 / 1e6).min(10.0 - v as f64 / 1e6);
            (path.points.iter())
                .map(|p| of(p.x).min(of(p.y)))
                .fold(f64::INFINITY, f64::min)
        };
        let inward: Vec<f64> = (followed(&area, 0.5, Follow::Contour, LoopOrder::Inward).iter())
            .map(deepest)
            .collect();
        assert!(
            inward.windows(2).all(|pair| pair[0] <= pair[1] + 1e-3),
            "{inward:?}"
        );
    }

    #[test]
    fn a_loop_cut_twice_is_two_pieces_and_not_cut_where_it_begins() {
        // A square loop from its corner round to the corner again, and a
        // hole over the middle of its lower and upper sides.
        let mut points = square(0.0, 10.0).points;
        points.push(points[0]);
        let line = ThickPolyline {
            widths: vec![400_000.0; 8],
            points,
            open_ends: (true, true),
        };
        let bar = ExPolygon {
            contour: Polygon {
                points: [(4.0, -1.0), (6.0, -1.0), (6.0, 11.0), (4.0, 11.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let points = &bar.contour.points;
        let edges: Vec<(Point2, Point2)> = (0..4)
            .map(|at| (points[at], points[(at + 1) % 4]))
            .collect();
        let mut pieces = cut(&line, std::slice::from_ref(&bar), &edges, 100_000.0, 0.0);
        let mm = |piece: &ThickPolyline| -> Vec<(f64, f64)> {
            (piece.points.iter())
                .map(|p| (p.x as f64 / 1e6, p.y as f64 / 1e6))
                .collect()
        };
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            assert_eq!(piece.widths.len(), 2 * (piece.points.len() - 1));
        }
        let right = [
            (5.9, 0.0),
            (6.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (6.0, 10.0),
            (5.9, 10.0),
        ];
        let left = [
            (4.1, 10.0),
            (4.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
            (4.0, 0.0),
            (4.1, 0.0),
        ];
        assert_eq!(mm(&pieces[0]), right);
        assert_eq!(mm(&pieces[1]), left);
        // Taken up from the end nearest where the nozzle is, and on round.
        start_nearest(&mut pieces, Point2::from_mm(3.0, 0.0));
        let turned = |points: &[(f64, f64)]| points.iter().rev().copied().collect::<Vec<_>>();
        assert_eq!(mm(&pieces[0]), turned(&left));
        assert_eq!(mm(&pieces[1]), turned(&right));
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
