//! A curved layer laid in one winding line (the "Spiral" pattern of the
//! reference's CurvedTops.cpp, `spiral_chains` and `spiral_unit`).
//!
//! The insets of the area, a spacing apart, are taken as chains of rings
//! that lie singly in one another; over each chain one line winds inward,
//! moving from ring to ring all the way round. Where the wall round the
//! area lies about such a chain, the line begins with the wall's lap. The
//! last turn's plastic falls to nothing as it closes on the turn outside.

use std::collections::HashMap;

use edge_clip::{ClipError, Join};
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, Polygon};

use super::paths::{Line, seam};
use super::surface::rounds;

/// How far apart a ring's points are at most before a line winds over it,
/// and the shortest ring one is wound on, in mm.
const STEP: f64 = 0.25;
const SHORTEST: f64 = 1.0;

type Vector = [f64; 2];

fn minus(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1]]
}

fn plus(a: Vector, b: Vector, times: f64) -> Vector {
    [a[0] + b[0] * times, a[1] + b[1] * times]
}

fn norm(a: Vector) -> f64 {
    a[0].hypot(a[1])
}

fn vector(p: Point2) -> Vector {
    [p.x as f64, p.y as f64]
}

fn point(v: Vector) -> Point2 {
    Point2 {
        x: v[0].round() as i64,
        y: v[1].round() as i64,
    }
}

/// A ring with points close together, how far round each is, and its
/// stretches by where they are.
struct Loop {
    points: Vec<Point2>,
    along: Vec<f64>,
    length: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

/// The side of a cell the stretches of a ring are kept by: longer than any
/// of them.
const CELL: i64 = 500_000;

impl Loop {
    /// None where the ring is too short to wind on.
    fn new(ring: &Polygon) -> Option<Loop> {
        let step = STEP * edge_geom::UNITS_PER_MM;
        let mut points: Vec<Point2> = Vec::new();
        for (index, from) in ring.points.iter().enumerate() {
            let to = ring.points[(index + 1) % ring.points.len()];
            let (a, b) = (vector(*from), vector(to));
            let pieces = (norm(minus(b, a)) / step).ceil().max(1.0) as usize;
            for piece in 0..pieces {
                let at = point(plus(a, minus(b, a), piece as f64 / pieces as f64));
                if points.last() != Some(&at) {
                    points.push(at);
                }
            }
        }
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        let count = points.len();
        let mut along = vec![0.0; count + 1];
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for index in 0..count {
            let (a, b) = (points[index], points[(index + 1) % count]);
            along[index + 1] = along[index] + norm(minus(vector(b), vector(a)));
            for x in a.x.min(b.x).div_euclid(CELL)..=a.x.max(b.x).div_euclid(CELL) {
                for y in a.y.min(b.y).div_euclid(CELL)..=a.y.max(b.y).div_euclid(CELL) {
                    cells.entry((x, y)).or_default().push(index);
                }
            }
        }
        let length = along[count];
        (count >= 3 && length > SHORTEST * edge_geom::UNITS_PER_MM).then_some(Loop {
            points,
            along,
            length,
            cells,
        })
    }

    /// The nearest point of the ring, and how far round it is.
    fn nearest(&self, p: Vector) -> (f64, Vector) {
        let own = point(p);
        let (cx, cy) = (own.x.div_euclid(CELL), own.y.div_euclid(CELL));
        let mut best = (f64::INFINITY, 0.0, vector(self.points[0]));
        let mut look = |index: usize| {
            let a = vector(self.points[index]);
            let d = minus(vector(self.points[(index + 1) % self.points.len()]), a);
            let w = minus(p, a);
            let square = d[0] * d[0] + d[1] * d[1];
            let t = if square > 0.0 {
                ((w[0] * d[0] + w[1] * d[1]) / square).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = plus(a, d, t);
            let away = norm(minus(p, q));
            if away < best.0 {
                best = (away, self.along[index] + norm(minus(q, a)), q);
            }
            best.0
        };
        // Cell by cell outward, until none farther out can be nearer.
        let mut nearest = f64::INFINITY;
        for ring in 0..200i64 {
            for x in cx - ring..=cx + ring {
                let edge = (x - cx).abs() == ring;
                let step = if edge { 1 } else { (2 * ring).max(1) };
                for y in (cy - ring..=cy + ring).step_by(step as usize) {
                    for index in self.cells.get(&(x, y)).into_iter().flatten() {
                        nearest = look(*index);
                    }
                }
            }
            if nearest <= (ring * CELL) as f64 {
                return (best.1, best.2);
            }
        }
        for index in 0..self.points.len() {
            look(index);
        }
        (best.1, best.2)
    }

    /// The point so far round the ring, however often round.
    fn at(&self, along: f64) -> Vector {
        let along = along.rem_euclid(self.length);
        let after = self.along.partition_point(|at| *at <= along);
        let index = after.saturating_sub(1).min(self.points.len() - 1);
        let stretch = self.along[index + 1] - self.along[index];
        let a = vector(self.points[index]);
        let b = vector(self.points[(index + 1) % self.points.len()]);
        if stretch > 0.0 {
            plus(a, minus(b, a), (along - self.along[index]) / stretch)
        } else {
            a
        }
    }

    /// The ring's points after `start`, in order, each with how far from it.
    fn after(&self, start: f64) -> Vec<(f64, usize)> {
        let mut out: Vec<(f64, usize)> = (0..self.points.len())
            .map(|index| ((self.along[index] - start).rem_euclid(self.length), index))
            .filter(|(from, _)| *from > 1.0 && *from < self.length - 1.0)
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out
    }
}

/// A ring as the line runs it, from where it starts round to there again,
/// with how much of its turn is done at each point. That is carried from
/// ring to ring, so that the turns to either side of one agree on it.
struct Turn {
    points: Vec<Vector>,
    done: Vec<f64>,
}

impl Turn {
    fn first(ring: &Loop, start: f64) -> Turn {
        let mut turn = Turn {
            points: vec![ring.at(start)],
            done: vec![0.0],
        };
        for (from, index) in ring.after(start) {
            turn.points.push(vector(ring.points[index]));
            turn.done.push(from / ring.length);
        }
        turn.points.push(turn.points[0]);
        turn.done.push(1.0);
        turn
    }

    /// The way it runs at a point, as a unit's length to the left of it:
    /// inward, as outlines run counter-clockwise and holes clockwise.
    fn inward(&self, index: usize) -> Option<Vector> {
        let next = if index + 1 < self.points.len() {
            index + 1
        } else {
            1
        };
        let run = minus(self.points[next], self.points[index - 1]);
        let length = norm(run);
        (length > 1.0).then(|| [-run[1] / length, run[0] / length])
    }

    /// How far it is from a point along `way` to the ring's other side, at
    /// most `most`.
    fn across(&self, index: usize, way: Vector, most: f64) -> f64 {
        let p = self.points[index];
        let count = self.points.len() - 1;
        let mut best = most;
        for edge in 0..count {
            let (a, b) = (self.points[edge], self.points[edge + 1]);
            let own = edge == index % count || (edge + 1) % count == index % count;
            if own || norm(minus(a, p)) < 1.0 || norm(minus(b, p)) < 1.0 {
                continue;
            }
            let d = minus(b, a);
            let den = way[0] * d[1] - way[1] * d[0];
            if den.abs() < 1e-12 {
                continue;
            }
            let w = minus(a, p);
            let t = (w[0] * d[1] - w[1] * d[0]) / den;
            let u = (w[0] * way[1] - w[1] * way[0]) / den;
            if t > 0.0 && t < best && (0.0..=1.0).contains(&u) {
                best = t;
            }
        }
        best
    }

    /// Where each of its points heads for on the next ring, in order round
    /// it, and that ring's turn.
    fn to(&self, ring: &Loop) -> (Vec<Vector>, Turn) {
        let (count, length) = (self.points.len(), ring.length);
        let found: Vec<f64> = self.points.iter().map(|p| ring.nearest(*p).0).collect();
        let start = found[0];
        let mut at = vec![0.0; count];
        for index in 1..count {
            let from = (found[index] - start).rem_euclid(length);
            let near = from + ((at[index - 1] - from) / length).round() * length;
            at[index] = near.max(at[index - 1]).clamp(0.0, length);
        }
        at[count - 1] = length;
        let targets = at.iter().map(|from| ring.at(start + from)).collect();
        let mut next = Turn {
            points: vec![ring.at(start)],
            done: vec![0.0],
        };
        let mut index = 0;
        for (from, vertex) in ring.after(start) {
            while index + 1 < count && at[index + 1] <= from {
                index += 1;
            }
            let mut done = self.done[index];
            if index + 1 < count && at[index + 1] > at[index] {
                let share = (from - at[index]) / (at[index + 1] - at[index]);
                done += (self.done[index + 1] - self.done[index]) * share.clamp(0.0, 1.0);
            }
            let before = next.done.last().copied().unwrap_or_default();
            next.points.push(vector(ring.points[vertex]));
            next.done.push(done.max(before).clamp(0.0, 1.0));
        }
        next.points.push(next.points[0]);
        next.done.push(1.0);
        (targets, next)
    }
}

/// A point of the line: how wide a strip the stretch up to it newly covers,
/// in units, and whether that is the wall's lap.
pub(super) struct Vertex {
    at: Vector,
    strip: f64,
    wall: bool,
}

/// The wall's lap a line begins with: the wall's middle, how wide a strip it
/// covers and how far outside the first ring it lies, in units.
#[derive(Clone, Copy)]
pub(super) struct Lead<'a> {
    pub ring: &'a Polygon,
    pub strip: f64,
    pub distance: f64,
}

/// The line wound over `rings`, the outermost first and each `spacing`
/// units in from the last, beginning with `lead`'s lap if there is one.
pub(super) fn wind(
    lead: Option<Lead<'_>>,
    rings: &[Polygon],
    spacing: f64,
    layer: usize,
    index: i64,
) -> Vec<Vertex> {
    let s = spacing;
    let mut loops = Vec::with_capacity(rings.len() + 1);
    if let Some(lead) = &lead {
        match Loop::new(lead.ring) {
            Some(ring) => loops.push(ring),
            None => return Vec::new(),
        }
    }
    // A ring too short to wind on ends the line on the one before.
    loops.extend(rings.iter().map_while(Loop::new));
    let Some(first) = loops.first() else {
        return Vec::new();
    };
    let expected = |ring: usize| match &lead {
        Some(lead) if ring == 0 => lead.distance,
        _ => s,
    };
    // Of eight places to start at, the first that leads on inward from
    // every ring: from the tip of a narrow limb the line would cut across.
    let mut start = (usize::MAX, 0.0);
    for attempt in 0..8 {
        if start.0 == 0 {
            break;
        }
        let along = first.along[seam(&first.points, layer, index + 7 * attempt)];
        let mut p = first.at(along);
        let mut bad = 0;
        for (ring, next) in loops.iter().skip(1).enumerate() {
            let q = next.nearest(p).1;
            bad += usize::from(norm(minus(q, p)) > 1.75 * expected(ring));
            p = q;
        }
        if bad < start.0 {
            start = (bad, along);
        }
    }
    let mut turn = Turn::first(first, start.1);
    let first_strip = lead.as_ref().map_or(s, |lead| lead.strip);
    let mut out: Vec<Vertex> = (turn.points.iter())
        .map(|at| Vertex {
            at: *at,
            strip: first_strip,
            wall: lead.is_some(),
        })
        .collect();
    if loops.len() == 1 {
        return out;
    }
    let half = 0.5 * first_strip;
    for (ring, next) in loops.iter().skip(1).enumerate() {
        let (targets, onto) = turn.to(next);
        let reach = expected(ring);
        for index in 1..turn.points.len() {
            let a = turn.points[index];
            let way = minus(targets[index], a);
            let (far, done) = (norm(way), turn.done[index]);
            // Toward the next ring, and what that covers.
            let (to_next, strip) = if ring == 0 {
                let edge = (far - 0.5 * s + done * s).clamp(half, half + 1.1 * s);
                let to = if far > 1.0 {
                    plus(a, way, 0.5 * (half + edge) / far)
                } else {
                    a
                };
                (to, edge - half)
            } else {
                (plus(a, way, done), s)
            };
            // Where the next ring has nothing opposite, as at the tip of a
            // limb, its nearest point lies along the limb: there the line
            // steps in across its own ring instead, no farther than halfway
            // to the other side.
            let share = ((2.0 * reach - far) / (0.5 * reach)).clamp(0.0, 1.0);
            if share >= 1.0 {
                out.push(Vertex {
                    at: to_next,
                    strip,
                    wall: false,
                });
                continue;
            }
            let (mut tip, mut tip_strip) = (a, 0.0);
            if let Some(inward) = turn.inward(index) {
                let across = turn.across(index, inward, 4.0 * s);
                let (low, most) = if ring == 0 {
                    (half, 1.1)
                } else {
                    (done * s - 0.5 * s, 1.0)
                };
                let high = (0.5 * across).min(low + most * s);
                tip_strip = (high - low).max(0.0);
                tip = plus(a, inward, (0.5 * (low + high)).clamp(0.0, 0.5 * across));
            }
            out.push(Vertex {
                at: plus(tip, minus(to_next, tip), share),
                strip: strip * share + tip_strip * (1.0 - share),
                wall: false,
            });
        }
        turn = onto;
    }
    // The last turn, on the innermost ring.
    for index in 1..turn.points.len() {
        let done = turn.done[index];
        let mut at = turn.points[index];
        if let Some(inward) = turn.inward(index) {
            let across = turn.across(index, inward, s);
            at = plus(at, inward, (0.5 * done * s).min(0.45 * across));
        }
        out.push(Vertex {
            at,
            strip: (1.0 - done) * s,
            wall: false,
        });
    }
    out
}

/// The line in pieces of one width each, end to end: the lap as the wall
/// is laid, whole turns as the fill is, and where a turn's strip grows or
/// shrinks, steps of under a tenth of a spacing.
pub(super) fn pieces(line: &[Vertex], wall: &Flow, fill: &Flow, out: &mut Vec<Line>) {
    let s = fill.scaled_spacing() as f64;
    let mut start = 0;
    while start + 1 < line.len() {
        let next = &line[start + 1];
        let same = |v: &Vertex| {
            v.wall == next.wall && (v.wall || (v.strip - next.strip).abs() <= 0.08 * s)
        };
        let more = line[start + 2..].iter().take_while(|v| same(v)).count();
        let end = start + 1 + more;
        let (mut length, mut sum) = (0.0, 0.0);
        let mut points = vec![point(line[start].at)];
        for index in start + 1..=end {
            let at = point(line[index].at);
            if points.last() != Some(&at) {
                points.push(at);
            }
            let way = norm(minus(line[index].at, line[index - 1].at));
            length += way;
            sum += way * line[index].strip;
        }
        start = end;
        if points.len() < 2 {
            continue;
        }
        let flow = if next.wall {
            *wall
        } else {
            let strip = if length > 0.0 {
                sum / length
            } else {
                next.strip
            };
            if (strip - s).abs() <= 0.02 * s {
                *fill
            } else {
                let spacing = (strip / edge_geom::UNITS_PER_MM).max(0.02);
                fill.with_spacing(spacing).unwrap_or(*fill)
            }
        };
        out.push(Line {
            points,
            flow,
            wall: next.wall,
            gap: false,
        });
    }
}

/// The rings one line can wind over, the outermost first, and what of the
/// area's first inset they follow, where that is one piece: its outline, or
/// one of its holes.
pub(super) struct Chain {
    pub rings: Vec<Polygon>,
    pub of: Option<Edge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Outline,
    Hole,
}

struct Inset {
    area: ExPolygon,
    inside: Vec<usize>,
}

/// The insets of `area`, `spacing` units apart, as chains: one goes on while
/// what lies inside it is one piece with the same holes, and ends where it
/// parts or meets a hole's.
pub(super) fn chains(area: &ExPolygon, spacing: f64) -> Result<Vec<Chain>, ClipError> {
    let mut insets: Vec<Inset> = Vec::new();
    let (mut roots, mut before) = (Vec::new(), Vec::<usize>::new());
    for step in 0..5000 {
        // Shrunk half a spacing too far and grown back, so a ring's two
        // sides are always a spacing apart; what is narrower is a gap.
        let deep = -((1.0 + f64::from(step)) * spacing) as i64;
        let level = edge_clip::offset(std::slice::from_ref(area), deep, Join::MITER)?;
        let level = edge_clip::offset(&level, (0.5 * spacing) as i64, Join::MITER)?;
        if level.is_empty() {
            break;
        }
        let mut now = Vec::new();
        for area in level
            .into_iter()
            .filter(|area| area.contour.points.len() >= 3)
        {
            let own = area.contour.points[0];
            let outside = (before.iter().copied())
                .find(|outer| super::surface::holds(&insets[*outer].area, own));
            let index = insets.len();
            insets.push(Inset {
                area,
                inside: Vec::new(),
            });
            match outside {
                Some(outer) => insets[outer].inside.push(index),
                None => roots.push(index),
            }
            now.push(index);
        }
        before = now;
    }
    let mut out = Vec::new();
    let single = roots.len() == 1;
    let mut left: Vec<(usize, bool)> = roots.into_iter().rev().map(|root| (root, single)).collect();
    while let Some((first, leads)) = left.pop() {
        let mut run = vec![first];
        let mut maps: Vec<Vec<usize>> = Vec::new();
        loop {
            let inset = &insets[run[run.len() - 1]];
            let [inside] = inset.inside[..] else { break };
            let Some(map) = holes(&inset.area, &insets[inside].area) else {
                break;
            };
            maps.push(map);
            run.push(inside);
        }
        out.push(Chain {
            rings: (run.iter())
                .map(|at| insets[*at].area.contour.clone())
                .collect(),
            of: leads.then_some(Edge::Outline),
        });
        for hole in 0..insets[first].area.holes.len() {
            let mut own = hole;
            let mut rings = Vec::with_capacity(run.len());
            for (step, at) in run.iter().enumerate() {
                rings.push(insets[*at].area.holes[own].clone());
                own = maps.get(step).map_or(own, |map| map[own]);
            }
            out.push(Chain {
                rings,
                of: leads.then_some(Edge::Hole),
            });
        }
        let inside = &insets[run[run.len() - 1]].inside;
        left.extend(inside.iter().rev().map(|at| (*at, false)));
    }
    Ok(out)
}

/// Which hole of the inner inset goes round each of the outer one's; none
/// where they do not match one to one.
fn holes(outer: &ExPolygon, inner: &ExPolygon) -> Option<Vec<usize>> {
    if outer.holes.len() != inner.holes.len() {
        return None;
    }
    let mut taken = vec![false; inner.holes.len()];
    (outer.holes.iter())
        .map(|hole| {
            let own = *hole.points.first()?;
            let round = (inner.holes.iter().enumerate())
                .position(|(index, ring)| !taken[index] && rounds(ring, own))?;
            taken[round] = true;
            Some(round)
        })
        .collect()
}
