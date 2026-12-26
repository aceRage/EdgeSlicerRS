//! The lines of one curved layer (`curved_tops_layer_paths` of the
//! reference's CurvedTops.cpp): a wall along the edge, the fill inside it
//! in the pattern asked for, and beads of changing width in what the two
//! leave open.

use edge_clip::{ClipError, Join};
use edge_extrusion::Flow;
use edge_geom::{Coord, ExPolygon, Point2, scaled};
use edge_medial::ThickPolyline;

use super::plan::length;
use super::spiral::{self, Edge, Lead};
use super::surface::rounds;

/// A gap's bead that ends this many spacings from a line's end is joined to
/// it, by a thread of this share of the fill's plastic; and a shorter one
/// than this, in mm, is not laid by itself.
const JOINED: f64 = 2.0;
const THREAD: f64 = 0.15;
const LEAST_ALONE: f64 = 0.5;
/// How far, in spacings, swept lines reach over the wall's inner edge where
/// the nozzle may touch what is laid.
const OVER_WALL: f64 = 0.25;

/// `curved_tops_pattern`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pattern {
    Concentric,
    Monotonic,
    Spiral,
}

impl Pattern {
    pub fn read(settings: &edge_config::Settings) -> Pattern {
        match settings.text("curved_tops_pattern").unwrap_or_default() {
            "concentric" => Pattern::Concentric,
            "spiral" => Pattern::Spiral,
            _ => Pattern::Monotonic,
        }
    }
}

/// A line laid from its first point to its last.
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub points: Vec<Point2>,
    pub flow: Flow,
    pub wall: bool,
}

/// What a curved layer's lines are laid with.
pub(super) struct With {
    pub pattern: Pattern,
    pub wall: Flow,
    pub fill: Flow,
    /// How deep the nozzle may go into what is laid, in mm.
    pub tolerance: f64,
    /// The smallest nozzle on the printer, in mm.
    pub nozzle: f64,
    /// The middle of the object.
    pub middle: Point2,
}

/// Why a layer has no lines.
#[derive(Debug)]
pub(super) enum Failure {
    /// Its fill came out empty where there is room for some: a wall with
    /// nothing in it is not printed.
    NoFill,
    Clip(ClipError),
}

impl From<ClipError> for Failure {
    fn from(error: ClipError) -> Self {
        Failure::Clip(error)
    }
}

/// The middle of the box round regions.
pub(super) fn middle(of: &[ExPolygon]) -> Point2 {
    let boxes = of.iter().filter_map(ExPolygon::extents);
    let round = boxes.reduce(|(a, b), (c, d)| {
        let low = Point2 {
            x: a.x.min(c.x),
            y: a.y.min(c.y),
        };
        let high = Point2 {
            x: b.x.max(d.x),
            y: b.y.max(d.y),
        };
        (low, high)
    });
    round.map_or(Point2 { x: 0, y: 0 }, |(low, high)| Point2 {
        x: (low.x + high.x) / 2,
        y: (low.y + high.y) / 2,
    })
}

/// Where a loop begins on a layer: spread round it from layer to layer and
/// from loop to loop, by its own points nearest that far round
/// (`curved_tops_seam_index`). `ring` does not repeat its first point.
pub(super) fn seam(ring: &[Point2], layer: usize, index: i64) -> usize {
    let count = ring.len();
    // Counted from the leftmost point, whichever the ring begins with.
    let Some(anchor) = (0..count).min_by_key(|at| (ring[*at].x, ring[*at].y, *at)) else {
        return 0;
    };
    let mut along = vec![0.0];
    for step in 0..count {
        let (a, b) = (
            ring[(anchor + step) % count],
            ring[(anchor + step + 1) % count],
        );
        along.push(along[step] + ((b.x - a.x) as f64).hypot((b.y - a.y) as f64));
    }
    if along[count] <= 0.0 {
        return anchor;
    }
    let share = (layer as f64 * 3.0 + index as f64) * 0.618_033_988_749_894_9;
    let target = (share - share.floor()) * along[count];
    let mut best = 0;
    for at in 1..count {
        if (along[at] - target).abs() < (along[best] - target).abs() {
            best = at;
        }
    }
    (anchor + best) % count
}

/// `ring` from its seam round to it again.
fn from_seam(ring: &[Point2], layer: usize, index: i64) -> Vec<Point2> {
    let mut points = ring.to_vec();
    if points.len() >= 3 {
        points.rotate_left(seam(ring, layer, index));
    }
    points.extend(points.first().copied());
    points
}

/// The lines of curved layer `layer`, counted from the lowest, over `area`,
/// in the order they are laid.
pub(super) fn lines(area: &ExPolygon, layer: usize, with: &With) -> Result<Vec<Line>, Failure> {
    let (wall, fill) = (&with.wall, &with.fill);
    let own = std::slice::from_ref(area);
    let (wide, wall_apart) = (wall.scaled_width() as f64, wall.scaled_spacing() as f64);
    let apart = fill.scaled_spacing() as f64;
    // From the edge to that of the fill, which its lines' own edges are at.
    let inner = wide - 0.5 * wall_apart + 0.5 * apart;
    let mut out: Vec<Line> = Vec::new();
    let mut loops = 0;
    let around = |ring: &edge_geom::Polygon, number: &mut i64| {
        *number += 1;
        Line {
            points: from_seam(&ring.points, layer, -*number),
            flow: *wall,
            wall: true,
        }
    };
    let walls = edge_clip::offset(own, (-0.5 * wide) as Coord, Join::MITER)?;
    if with.pattern == Pattern::Spiral {
        let mut alone = 0;
        let mut filled = false;
        for round in &walls {
            let inside = (-(inner - 0.5 * wide)) as Coord;
            let areas = edge_clip::offset(std::slice::from_ref(round), inside, Join::MITER)?;
            let mut chains = Vec::new();
            for area in &areas {
                chains.extend(spiral::chains(area, apart)?);
            }
            // The wall leads into the line inside it where the area is one
            // piece, and a hole's wall into the line round the hole.
            let mut led = vec![false; round.holes.len() + 1];
            let leads: Vec<Option<&edge_geom::Polygon>> = (chains.iter())
                .map(|chain| match (chain.of, areas.len()) {
                    (Some(Edge::Outline), 1) => {
                        led[0] = true;
                        Some(&round.contour)
                    }
                    (Some(Edge::Hole), 1) => {
                        let ring = chain.rings.first()?;
                        let hole = (round.holes.iter().enumerate()).position(|(at, hole)| {
                            !led[at + 1] && hole.points.first().is_some_and(|p| rounds(ring, *p))
                        })?;
                        led[hole + 1] = true;
                        Some(&round.holes[hole])
                    }
                    _ => None,
                })
                .collect();
            for (ring, led) in round.rings().zip(&led) {
                if !led {
                    out.push(around(ring, &mut loops));
                }
            }
            for (chain, lead) in chains.iter().zip(leads) {
                let from = out.len();
                let line = match lead {
                    Some(ring) => {
                        loops += 1;
                        let lead = Lead {
                            ring,
                            strip: wall_apart,
                            distance: inner - 0.5 * wide + 0.5 * apart,
                        };
                        spiral::wind(Some(lead), &chain.rings, apart, layer, -loops)
                    }
                    None => {
                        alone += 1;
                        spiral::wind(None, &chain.rings, apart, layer, alone - 1)
                    }
                };
                spiral::pieces(&line, wall, fill, &mut out);
                filled |= out[from..].iter().any(|line| !line.wall);
            }
        }
        let room = !filled && area.area_mm2() > 4.0;
        if room && !edge_clip::offset(own, -inner as Coord, Join::MITER)?.is_empty() {
            return Err(Failure::NoFill);
        }
    } else {
        for ring in walls.iter().flat_map(ExPolygon::rings) {
            out.push(around(ring, &mut loops));
        }
        let over = if with.pattern == Pattern::Monotonic && with.tolerance > 0.0 {
            OVER_WALL * apart
        } else {
            0.0
        };
        for area in edge_clip::offset(own, -(inner - over) as Coord, Join::MITER)? {
            let lines = if with.pattern == Pattern::Monotonic {
                let angle = if layer.is_multiple_of(2) {
                    45.0f64
                } else {
                    135.0
                };
                let middle = middle(std::slice::from_ref(&area));
                edge_infill::solid_lines(&area, fill, angle.to_radians(), middle)?
            } else {
                (edge_infill::solid_loops(&area, fill, with.middle)?
                    .iter()
                    .enumerate())
                .map(|(index, ring)| from_seam(&ring[..ring.len() - 1], layer, index as i64 + 1))
                .collect()
            };
            if lines.is_empty() && area.area_mm2() > 1.0 {
                return Err(Failure::NoFill);
            }
            out.extend(lines.into_iter().map(|points| Line {
                points,
                flow: *fill,
                wall: false,
            }));
        }
        // Beads in the wedges at the ends of swept lines touch what is
        // beside them; where the nozzle may not, they stay open.
        if with.pattern == Pattern::Monotonic && with.tolerance <= 0.0 {
            return Ok(out);
        }
    }
    let beads = beads(area, &out, layer, with)?;
    Ok(joined(out, beads, fill))
}

/// The narrowest gap that gets a bead, in mm.
fn least_gap(with: &With) -> f64 {
    0.25 * with.nozzle
}

/// What of `area` the lines leave open, without slivers.
pub(super) fn open(
    area: &ExPolygon,
    lines: &[Line],
    with: &With,
) -> Result<Vec<ExPolygon>, ClipError> {
    let mut covered = Vec::new();
    for line in lines.iter().filter(|line| line.points.len() >= 2) {
        let half = scaled(0.5 * line.flow.spacing + 0.005);
        covered.extend(edge_clip::thicken([line.points.as_slice()], half)?);
    }
    let left = edge_clip::difference(std::slice::from_ref(area), &covered)?;
    edge_clip::opening(&left, scaled(0.5 * least_gap(with)), Join::MITER)
}

fn volume(bead: &[Line]) -> f64 {
    (bead.iter())
        .map(|line| length(&line.points) * line.flow.mm3_per_mm())
        .sum()
}

/// Beads in what the lines leave open, each in pieces of one width.
fn beads(
    area: &ExPolygon,
    lines: &[Line],
    layer: usize,
    with: &With,
) -> Result<Vec<Vec<Line>>, ClipError> {
    let fill = &with.fill;
    let height = fill.height;
    let (least, most) = (least_gap(with), 2.0 * fill.spacing);
    let bead = |points: Vec<Point2>, flow: Flow| Line {
        points,
        flow,
        wall: false,
    };
    let mut out = Vec::new();
    for gap in open(area, lines, with)? {
        let gap = edge_clip::simplify_rings(std::slice::from_ref(&gap), scaled(0.0125));
        for gap in gap {
            let units = edge_geom::UNITS_PER_MM;
            // A gap no axis can be found for stays open.
            let axis = edge_medial::medial_axis(&gap, least * units, most * units);
            let axis = axis.unwrap_or_default();
            if !axis.is_empty() {
                let from = out.len();
                for line in axis.iter().filter(|line| line.length() >= 0.2 * units) {
                    let pieces: Vec<Line> = (by_width(line, fill).into_iter())
                        .map(|(points, flow)| bead(points, flow))
                        .collect();
                    if !pieces.is_empty() {
                        out.push(pieces);
                    }
                }
                // Never more than the gap holds: a bead's round ends
                // reach past the ends of its line.
                let laid: f64 = out[from..].iter().map(|bead| volume(bead)).sum();
                let room = gap.area_mm2() * height;
                if laid > room && laid > 0.0 {
                    for line in out[from..].iter_mut().flatten() {
                        let less = line.flow.spacing * room / laid;
                        line.flow = line.flow.with_spacing(less).unwrap_or(line.flow);
                    }
                }
                continue;
            }
            // A round hole with no middle line, as at the top of a dome:
            // one short line through it.
            let size = gap.area_mm2();
            let Some((low, high)) = gap.extents().filter(|_| (0.05..=1.0).contains(&size)) else {
                continue;
            };
            let middle = [(low.x + high.x) / 2, (low.y + high.y) / 2].map(edge_geom::unscaled);
            let reach = [high.x - low.x, high.y - low.y].map(edge_geom::unscaled);
            let (way, half, flow) = if with.pattern == Pattern::Spiral {
                let turned = layer as f64 * std::f64::consts::FRAC_PI_3;
                let across = 2.0 * (size / std::f64::consts::PI).sqrt();
                let half = 0.5 * (across - fill.width).max(0.1);
                let own = fill.mm3_per_mm();
                let lays = (size * height / (2.0 * half)).clamp(0.25 * own, 2.0 * own);
                let flow = fill.with_spacing(lays / height).unwrap_or(*fill);
                ([turned.cos(), turned.sin()], half, flow)
            } else {
                let half = 0.5 * (reach[0].max(reach[1]) - fill.width).max(0.1);
                let way = if reach[0] >= reach[1] {
                    [1.0, 0.0]
                } else {
                    [0.0, 1.0]
                };
                (way, half, *fill)
            };
            let at = |by: f64| Point2::from_mm(middle[0] + way[0] * by, middle[1] + way[1] * by);
            out.push(vec![bead(vec![at(-half), at(half)], flow)]);
        }
    }
    Ok(out)
}

/// A line of changing width as pieces of one width each, end to end; a
/// stretch that changes by more than a twentieth of a millimetre is cut
/// (VariableWidth.cpp `thick_polyline_to_multi_path`). Its widths are how
/// wide the gap is, a line's spacing.
fn by_width(line: &ThickPolyline, flow: &Flow) -> Vec<(Vec<Point2>, Flow)> {
    let most = 0.05 * edge_geom::UNITS_PER_MM;
    let mut out: Vec<(Vec<Point2>, f64)> = Vec::new();
    let mut from = None;
    for (index, pair) in line.points.windows(2).enumerate() {
        let (a, b) = (from.unwrap_or(pair[0]), pair[1]);
        let (start, end) = (line.widths[2 * index], line.widths[2 * index + 1]);
        let run = [(b.x - a.x) as f64, (b.y - a.y) as f64];
        if run[0].hypot(run[1]) < 100.0 {
            // Too short to have a width: it goes with what is beside it.
            match out.last_mut() {
                Some((points, _)) => {
                    points.pop();
                    points.push(b);
                }
                None => from = Some(a),
            }
            continue;
        }
        from = None;
        let steps = ((end - start).abs() / most).ceil().max(1.0) as usize;
        let at = |step: usize| {
            let along = step as f64 / steps as f64;
            let point = if step == steps {
                b
            } else {
                Point2 {
                    x: a.x + (run[0] * along) as Coord,
                    y: a.y + (run[1] * along) as Coord,
                }
            };
            (point, start + (end - start) * along)
        };
        for step in 0..steps {
            let ((a, one), (b, other)) = (at(step), at(step + 1));
            let width = one.max(other);
            match out.last_mut() {
                Some((points, own)) if (*own - width).abs() <= 100.0 => points.push(b),
                _ => out.push((vec![a, b], width)),
            }
        }
    }
    (out.into_iter())
        .filter_map(|(points, width)| {
            let flow = flow.with_spacing(width / edge_geom::UNITS_PER_MM).ok()?;
            Some((points, flow))
        })
        .collect()
}

/// `lines` with the beads among them (`place_gap_beads`), the longest
/// first: one that ends near where a run of lines laid without a break
/// begins or ends is joined to it, so that the nozzle need not stop for it;
/// another is laid by itself, or left out where it is no more than a dab.
fn joined(lines: Vec<Line>, mut beads: Vec<Vec<Line>>, fill: &Flow) -> Vec<Line> {
    let ends = |run: &[Line]| -> Option<(Point2, Point2)> {
        let first = run.first()?.points.first()?;
        Some((*first, *run.last()?.points.last()?))
    };
    let long = |bead: &[Line]| -> f64 { bead.iter().map(|line| length(&line.points)).sum() };
    let away = |a: Point2, b: Point2| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
    let thread = |a: Point2, b: Point2| Line {
        points: vec![a, b],
        flow: fill.with_spacing(THREAD * fill.spacing).unwrap_or(*fill),
        wall: false,
    };
    let mut runs: Vec<Vec<Line>> = Vec::new();
    for line in lines.into_iter().filter(|line| !line.points.is_empty()) {
        let on = runs.last().and_then(|run| ends(run)).map(|(_, end)| end);
        if on != line.points.first().copied() {
            runs.push(Vec::new());
        }
        if let Some(run) = runs.last_mut() {
            run.push(line);
        }
    }
    beads.sort_by(|a, b| long(b).total_cmp(&long(a)));
    for mut bead in beads {
        let Some((first, last)) = ends(&bead) else {
            continue;
        };
        // How far, which run, whether at its end, whether turned about.
        let mut best = (f64::INFINITY, 0, true, false);
        for (index, (begins, stops)) in runs.iter().filter_map(|run| ends(run)).enumerate() {
            for (from, to, end, turned) in [
                (stops, first, true, false),
                (stops, last, true, true),
                (begins, last, false, false),
                (begins, first, false, true),
            ] {
                let far = away(from, to);
                if far < best.0 {
                    best = (far, index, end, turned);
                }
            }
        }
        let (far, index, at_end, turned) = best;
        if turned {
            bead.reverse();
            for line in &mut bead {
                line.points.reverse();
            }
        }
        if far <= scaled(JOINED * fill.spacing) as f64 {
            let mut run = std::mem::take(&mut runs[index]);
            let (mut before, after) = if at_end {
                (run, bead)
            } else {
                (bead, std::mem::take(&mut run))
            };
            if let (Some((_, a)), Some((b, _))) = (ends(&before), ends(&after))
                && a != b
            {
                before.push(thread(a, b));
            }
            before.extend(after);
            runs[index] = before;
        } else if long(&bead) >= LEAST_ALONE {
            runs.push(bead);
        }
    }
    runs.into_iter().flatten().collect()
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
