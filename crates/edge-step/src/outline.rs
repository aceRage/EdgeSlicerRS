//! The outline of a face in the parameter plane of its surface.
//!
//! Each loop is followed around the surface without jumping back at a seam,
//! so on a cylinder one that goes round it ends a whole turn from where it
//! started. From such a pair, or from one and a pole, and from the holes, one
//! closed polygon is made by cutting the face open along bridges. A corner
//! holds the number of its point in space: the two sides of a bridge, and of
//! a seam, are the same points.

use std::sync::Arc;

use crate::Fineness;
use crate::curve::Curve;
use crate::math::{P2, P3, distance};
use crate::shape::{Face, Loop, Shape, Use};
use crate::surface::{Pole, Surface};

/// Points that belong to one face only are counted from here until the faces
/// are put together.
pub const OWN: u32 = 1 << 31;

/// How close to a pole a point is the pole, in mm.
const AT_POLE: f64 = 1e-5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// Along an edge of the shape, whose points stay as they are.
    Edge,
    /// Along a pole: no length in space.
    Pole,
    /// Cut through the face; its other side has the same number.
    Bridge(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub id: u32,
    pub at: P2,
    /// Which parameter means nothing here, the point being a pole.
    pub pole: Option<usize>,
    /// What leads to the next corner.
    pub side: Side,
}

pub type Polygon = Vec<Corner>;

/// A loop that has been followed around.
struct Ring {
    corners: Vec<Corner>,
    /// How many whole turns it makes along each parameter.
    turns: [i64; 2],
}

/// The points along each edge of a shape.
pub struct Lines {
    pub points: Vec<P3>,
    /// The points of each edge, ends included.
    pub along: Vec<Vec<u32>>,
}

pub struct Outline {
    pub polygons: Vec<Polygon>,
    /// Points only this face has, by their numbers from [`OWN`] on.
    pub own: Vec<P3>,
    /// Whether the parameters were turned by a quarter, `(u, v)` to `(v, -u)`.
    pub quarter: bool,
}

struct Maker<'a> {
    surface: &'a Arc<Surface>,
    fine: Fineness,
    periods: [Option<f64>; 2],
    poles: Vec<Pole>,
    own: Vec<P3>,
    bridges: u32,
}

/// Opens a face into polygons whose inside lies to the left. What cannot be
/// opened is said in words.
pub fn outline(
    shape: &Shape,
    face: &Face,
    lines: &Lines,
    fine: Fineness,
) -> Result<Outline, String> {
    let mut maker = Maker {
        surface: &face.surface,
        fine,
        periods: face.surface.periods(),
        poles: face.surface.poles(),
        own: vec![],
        bridges: 0,
    };
    let mut rings = Vec::new();
    for bound in &face.loops {
        // A loop that is a single point is a pole, which is found without it.
        if let Loop::Edges(uses) = bound {
            rings.extend(maker.ring(shape, lines, uses, face.outward)?);
        }
    }
    let around = [0, 1].map(|axis| rings.iter().any(|ring| ring.turns[axis] != 0));
    if around[0] && around[1] {
        return Err("a loop that winds around the surface both ways is not read yet".into());
    }
    let quarter = around[1];
    if quarter {
        for ring in &mut rings {
            for corner in &mut ring.corners {
                corner.at = [corner.at[1], -corner.at[0]];
                corner.pole = corner.pole.map(|free| 1 - free);
            }
            ring.turns = [ring.turns[1], -ring.turns[0]];
        }
        maker.periods.swap(0, 1);
        for pole in &mut maker.poles {
            if pole.fixed == 0 {
                pole.at = -pole.at;
            }
            pole.fixed = 1 - pole.fixed;
        }
    }
    let polygons = maker.polygons(rings, quarter)?;
    Ok(Outline {
        polygons,
        own: maker.own,
        quarter,
    })
}

/// Twice the area to the left of a run of corners, closed by its ends.
fn area(corners: &[Corner]) -> f64 {
    let origin = corners[0].at;
    (0..corners.len())
        .map(|k| {
            let a = corners[k].at;
            let b = corners[(k + 1) % corners.len()].at;
            (a[0] - origin[0]) * (b[1] - origin[1]) - (b[0] - origin[0]) * (a[1] - origin[1])
        })
        .sum()
}

/// Turns a closed run of corners around, each side staying where it is.
fn reversed(corners: &[Corner]) -> Vec<Corner> {
    let count = corners.len();
    (0..count)
        .map(|k| Corner {
            side: corners[(2 * count - 2 - k) % count].side,
            ..corners[count - 1 - k]
        })
        .collect()
}

fn moved(corner: Corner, by: P2) -> Corner {
    Corner {
        at: [corner.at[0] + by[0], corner.at[1] + by[1]],
        ..corner
    }
}

fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// Whether `to` lies on the inner side of the corner between two others.
fn opens_to(before: P2, corner: P2, after: P2, to: P2) -> bool {
    if turn(before, corner, after) >= 0.0 {
        turn(before, corner, to) >= 0.0 && turn(corner, after, to) >= 0.0
    } else {
        !(turn(before, corner, to) < 0.0 && turn(corner, after, to) < 0.0)
    }
}

fn holds_point(corners: &[Corner], [x, y]: P2) -> bool {
    let mut inside = false;
    for k in 0..corners.len() {
        let (a, b) = (corners[k].at, corners[(k + 1) % corners.len()].at);
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
    }
    inside
}

impl Maker<'_> {
    fn pole_at(&self, point: P3) -> Option<Pole> {
        (self.poles.iter().copied()).find(|pole| distance(pole.point, point) < AT_POLE)
    }

    /// The parameters of a point, a whole number of turns from where the
    /// surface gives them, so that they are next to `near`.
    fn placed(&self, point: P3, near: Option<P2>) -> (P2, f64) {
        let (mut place, off) = self.surface.place(point, near);
        if let Some(near) = near {
            for axis in 0..2 {
                if let Some(period) = self.periods[axis] {
                    place[axis] += ((near[axis] - place[axis]) / period).round() * period;
                }
            }
        }
        (place, off)
    }

    /// Follows a loop. `None` for one that comes to nothing.
    fn ring(
        &self,
        shape: &Shape,
        lines: &Lines,
        uses: &[Use],
        outward: bool,
    ) -> Result<Option<Ring>, String> {
        // With the outside against the surface's normal, a loop runs the
        // other way around in the parameter plane.
        let mut uses = uses.to_vec();
        if !outward {
            uses.reverse();
            for used in &mut uses {
                used.forward = !used.forward;
            }
        }
        // Every point with where it is come to and where it is left from,
        // which differ at a pole only.
        let mut run: Vec<(u32, P2, P2, Option<Pole>)> = Vec::new();
        let mut last: Option<P2> = None;
        let mut beside_by = 0.0f64;
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for used in &uses {
            let edge = &shape.edges[used.edge];
            let ids = &lines.along[used.edge];
            let count = ids.len();
            let id = |k: usize| ids[if used.forward { k } else { count - 1 - k }];
            // A point of the edge a little way from one of its points.
            let beside = |k: usize, to: usize| -> P3 {
                let (from, to) = (lines.points[id(k) as usize], lines.points[id(to) as usize]);
                let step = |t: f64| [0, 1, 2].map(|c| from[c] + (to[c] - from[c]) * t);
                let Some(curve) = &edge.curve else {
                    return step(0.01);
                };
                let [a, b] = edge.span;
                let (a, b) = if used.forward { (a, b) } else { (b, a) };
                match (k, to) {
                    _ if matches!(**curve, Curve::Line { .. }) => step(0.01),
                    (0, _) => curve.at(a + (b - a) * 1e-4).0,
                    (k, _) if k + 1 == count => curve.at(b + (a - b) * 1e-4).0,
                    _ => step(0.05),
                }
            };
            for k in 0..count {
                let point = lines.points[id(k) as usize];
                for c in 0..3 {
                    low[c] = low[c].min(point[c]);
                    high[c] = high[c].max(point[c]);
                }
                let (come, left) = match self.pole_at(point) {
                    None => {
                        let (place, off) = self.placed(point, last);
                        beside_by = beside_by.max(off);
                        if !(place[0].is_finite() && place[1].is_finite()) {
                            return Err("a point that has no place on its surface".into());
                        }
                        last = Some(place);
                        run.push((id(k), place, place, None));
                        continue;
                    }
                    Some(pole) => {
                        let mut ends = [None; 2];
                        if k > 0 {
                            ends[0] = Some(self.placed(beside(k, k - 1), last).0);
                        }
                        if k + 1 < count {
                            ends[1] = Some(self.placed(beside(k, k + 1), None).0);
                        }
                        for end in ends.iter_mut().flatten() {
                            end[pole.fixed] = pole.at;
                        }
                        let come = ends[0].or(ends[1]).unwrap_or([0.0; 2]);
                        (come, ends[1].unwrap_or(come))
                    }
                };
                last = Some(left);
                run.push((id(k), come, left, self.pole_at(point)));
            }
        }
        // As for the ends of an edge and its curve: programs differ by some
        // hundredths, more is a face whose parts do not belong together.
        if beside_by > 0.05 && beside_by > 0.05 * distance(low, high) {
            return Err(format!(
                "its edges lie up to {beside_by:.2} mm beside its surface"
            ));
        }
        // Two runs share the point where one ends and the next starts.
        let mut joined: Vec<(u32, P2, P2, Option<Pole>)> = Vec::with_capacity(run.len());
        for item in run {
            match joined.last_mut() {
                Some(held) if held.0 == item.0 => {
                    if held.3.is_some() {
                        held.2 = item.2;
                    }
                }
                _ => joined.push(item),
            }
        }
        let mut turns = [0; 2];
        if joined.len() > 1 && joined[0].0 == joined[joined.len() - 1].0 {
            let end = joined.pop().expect("more than one");
            if joined[0].3.is_some() {
                joined[0].1 = end.1;
            } else {
                for (axis, turns) in turns.iter_mut().enumerate() {
                    if let Some(period) = self.periods[axis] {
                        *turns = ((end.1[axis] - joined[0].1[axis]) / period).round() as i64;
                    }
                }
            }
        }
        if joined.len() < 2 {
            return Ok(None);
        }
        // Along a pole the inside has to stay to the left.
        let mut corners: Vec<Corner> = Vec::with_capacity(joined.len() + 2);
        let mut shift = [0.0; 2];
        let count = joined.len();
        let start_come = joined[0].1;
        for (k, &(id, come, left, pole)) in joined.iter().enumerate() {
            let place = |at: P2| [at[0] + shift[0], at[1] + shift[1]];
            let Some(pole) = pole else {
                corners.push(Corner {
                    id,
                    at: place(come),
                    pole: None,
                    side: Side::Edge,
                });
                continue;
            };
            let free = 1 - pole.fixed;
            let before = joined[(k + count - 1) % count].2[pole.fixed];
            let after = joined[(k + 1) % count].1[pole.fixed];
            let below = 0.5 * (before + after) < pole.at;
            // Along the top of the plane the way is back, along its bottom
            // on; for the sides it is the other way about.
            let rises = below != (pole.fixed == 1);
            let mut way = left[free] - come[free];
            if let Some(period) = self.periods[free] {
                let small = 1e-6 * period;
                way = way.rem_euclid(period);
                if rises {
                    if way < small {
                        way += period;
                    }
                } else {
                    way -= period;
                    if way > -small {
                        way -= period;
                    }
                }
            }
            // Where the loop starts at a pole, it is come to only at its end.
            let mut at = if k == 0 {
                let mut at = left;
                at[free] -= way;
                at
            } else {
                place(come)
            };
            let corner = |at: P2, side: Side| Corner {
                id,
                at,
                pole: Some(free),
                side,
            };
            if way.abs() > 1e-12 {
                corners.push(corner(at, Side::Pole));
                at[free] += way;
            }
            corners.push(corner(at, Side::Edge));
            for axis in 0..2 {
                shift[axis] = at[axis] - left[axis];
            }
        }
        if joined[0].3.is_some() {
            let first = corners[0].at;
            for axis in 0..2 {
                if let Some(period) = self.periods[axis] {
                    let end = start_come[axis] + shift[axis];
                    turns[axis] = ((end - first[axis]) / period).round() as i64;
                }
            }
        } else {
            for axis in 0..2 {
                if let Some(period) = self.periods[axis] {
                    turns[axis] += (shift[axis] / period).round() as i64;
                }
            }
        }
        if turns.iter().any(|by| by.abs() > 1) {
            return Err("a loop that winds around the surface more than once".into());
        }
        Ok(Some(Ring { corners, turns }))
    }

    fn polygons(&mut self, rings: Vec<Ring>, quarter: bool) -> Result<Vec<Polygon>, String> {
        let (mut round, mut flat): (Vec<Ring>, Vec<Ring>) =
            rings.into_iter().partition(|ring| ring.turns[0] != 0);
        flat.retain(|ring| ring.corners.len() > 2);
        let poles = self.poles.clone();
        let pole = |above: bool, of: f64| {
            (poles.iter())
                .filter(|pole| pole.fixed == 1 && (pole.at > of) == above)
                .min_by(|a, b| (a.at - of).abs().total_cmp(&(b.at - of).abs()))
                .copied()
        };
        let ends = |axis: usize| poles.iter().filter(|pole| pole.fixed == axis).count() >= 2;
        // A surface without an end can be all outside of a loop.
        let endless = ends(1) || self.periods.iter().all(Option::is_some);
        let largest = (0..flat.len())
            .max_by(|&a, &b| {
                let size = |k: usize| area(&flat[k].corners).abs();
                size(a).total_cmp(&size(b)).then(b.cmp(&a))
            })
            .filter(|_| round.is_empty());
        if let Some(largest) = largest {
            let bounded = self.periods == [None, None];
            let any = flat.iter().any(|ring| area(&ring.corners) > 0.0);
            // Where nothing goes around, the largest loop is the outer one,
            // whichever way the file has it run.
            if bounded || (!any && !endless) {
                for (k, ring) in flat.iter_mut().enumerate() {
                    if (area(&ring.corners) > 0.0) != (k == largest) {
                        ring.corners = reversed(&ring.corners);
                    }
                }
            }
        }
        let (outer, mut holes): (Vec<Ring>, Vec<Ring>) =
            flat.into_iter().partition(|ring| area(&ring.corners) > 0.0);
        let mut polygons: Vec<Polygon> = Vec::new();
        for ring in outer {
            let mut inside = Vec::new();
            let mut others = Vec::new();
            for hole in holes {
                match self.shift_into(&ring.corners, &hole.corners) {
                    Some(by) => inside.push(
                        (hole.corners.iter())
                            .map(|&corner| moved(corner, by))
                            .collect::<Vec<_>>(),
                    ),
                    None => others.push(hole),
                }
            }
            holes = others;
            let mut polygon = ring.corners;
            self.take_in(&mut polygon, inside, None)?;
            polygons.push(polygon);
        }
        if round.is_empty() && !polygons.is_empty() {
            // Loops in no other one: each a piece of the face by itself.
            for hole in holes {
                polygons.push(reversed(&hole.corners));
            }
            return Ok(polygons);
        }
        let Some(period) = self.periods[0] else {
            return Err("a face without an outline".into());
        };
        // Bands between one loop that goes on and one that comes back.
        let height = |corners: &[Corner]| {
            corners.iter().map(|c| c.at[1]).sum::<f64>() / corners.len() as f64
        };
        if round.is_empty() {
            if !endless {
                return Err("a face without an outline".into());
            }
            return self.endless(holes, period, quarter);
        }
        round.sort_by(|a, b| height(&a.corners).total_cmp(&height(&b.corners)));
        if let [only] = &mut round[..] {
            let own = height(&only.corners);
            let above = only.turns[0] > 0;
            if self.periods[1].is_some() {
                return Err("a loop around the surface without its other end".into());
            }
            let found = pole(above, own).or_else(|| {
                // The loop runs the wrong way around: only the other side
                // has an end.
                let other = pole(!above, own)?;
                only.corners = reversed(&only.corners);
                only.turns[0] = -only.turns[0];
                Some(other)
            });
            let found = found.ok_or("a face that has no end on one side")?;
            let id = self.new_point(found.point);
            let ring = Ring {
                corners: vec![Corner {
                    id,
                    at: [0.0, found.at],
                    pole: Some(0),
                    side: Side::Pole,
                }],
                turns: [-only.turns[0], 0],
            };
            round.push(ring);
        }
        let (mut lower, mut upper): (Vec<Ring>, Vec<Ring>) =
            round.into_iter().partition(|ring| ring.turns[0] > 0);
        if lower.len() != upper.len() {
            return Err("loops around the surface that do not pair up".into());
        }
        lower.sort_by(|a, b| height(&a.corners).total_cmp(&height(&b.corners)));
        upper.sort_by(|a, b| height(&a.corners).total_cmp(&height(&b.corners)));
        let bands = lower.len();
        for (k, (low, high)) in lower.into_iter().zip(upper).enumerate() {
            let own = if k + 1 == bands {
                std::mem::take(&mut holes)
            } else {
                let top = height(&high.corners);
                let (own, others) =
                    (holes.into_iter()).partition(|hole| height(&hole.corners) < top);
                holes = others;
                own
            };
            polygons.push(self.band(low.corners, high.corners, own, period)?);
        }
        Ok(polygons)
    }

    fn new_point(&mut self, point: P3) -> u32 {
        self.own.push(point);
        OWN + self.own.len() as u32 - 1
    }

    /// By how many turns a hole has to move to lie in an outline.
    fn shift_into(&self, outer: &[Corner], hole: &[Corner]) -> Option<P2> {
        let turns = |axis: usize| -> Vec<f64> {
            match self.periods[axis] {
                Some(period) => (-2..=2).map(|k| f64::from(k) * period).collect(),
                None => vec![0.0],
            }
        };
        let mut shifts: Vec<P2> = Vec::new();
        for &u in &turns(0) {
            shifts.extend(turns(1).iter().map(|&v| [u, v]));
        }
        shifts.sort_by(|a, b| (a[0].abs() + a[1].abs()).total_cmp(&(b[0].abs() + b[1].abs())));
        // Any three of its corners: one alone may touch the outline.
        let few = [0, hole.len() / 3, 2 * hole.len() / 3];
        shifts.into_iter().find(|by| {
            few.iter()
                .filter(|&&k| holds_point(outer, moved(hole[k], *by).at))
                .count()
                >= 2
        })
    }

    /// Joins holes to an outline, each by a bridge straight down from its
    /// lowest corner to what is under it. `around` is a period when the
    /// outline is a chain whose ends are one turn apart.
    fn take_in(
        &mut self,
        outline: &mut Vec<Corner>,
        mut holes: Vec<Vec<Corner>>,
        around: Option<f64>,
    ) -> Result<(), String> {
        for hole in &mut holes {
            let low = lowest(hole);
            hole.rotate_left(low);
        }
        holes.sort_by(|a, b| {
            (a[0].at[1].total_cmp(&b[0].at[1])).then(a[0].at[0].total_cmp(&b[0].at[0]))
        });
        for hole in holes {
            let (at, by) = under(outline, hole[0].at, around)?;
            self.bridges += 1;
            let bridge = Side::Bridge(self.bridges);
            let mut added = Vec::with_capacity(hole.len() + 2);
            added.extend(hole.iter().map(|&corner| moved(corner, [-by, 0.0])));
            added.push(Corner {
                side: bridge,
                ..added[0]
            });
            let from = outline[at];
            added.push(from);
            outline[at].side = bridge;
            outline.splice(at + 1..at + 1, added);
        }
        Ok(())
    }

    /// One polygon from a loop that goes on around, one above it that comes
    /// back, and the holes between.
    fn band(
        &mut self,
        mut low: Vec<Corner>,
        mut high: Vec<Corner>,
        holes: Vec<Ring>,
        period: f64,
    ) -> Result<Polygon, String> {
        let close = |ring: &mut Vec<Corner>, by: f64| {
            let first = moved(ring[0], [by, 0.0]);
            ring.push(first);
        };
        close(&mut low, period);
        let mut holes: Vec<Vec<Corner>> = holes.into_iter().map(|hole| hole.corners).collect();
        // A loop of the file is wherever its first point was found; one of
        // these rings lies where it is put.
        if let Some(over) = self.periods[1] {
            // What lies above the lower loop by less than a turn.
            for ring in holes.iter_mut().chain([&mut high]) {
                let at = ring[lowest(ring)].at;
                let floor = height_under(&low, at[0], period).unwrap_or(low[0].at[1]);
                let by = -((at[1] - floor) / over).floor() * over;
                for corner in ring.iter_mut() {
                    corner.at[1] += by;
                }
            }
        }
        self.take_in(&mut low, holes, Some(period))?;
        self.bridges += 1;
        let bridge = Side::Bridge(self.bridges);
        // The corner under the bridge, first and last of the lower side.
        let start;
        if high.len() == 1 && high[0].pole.is_some() {
            // Straight up to the pole from the highest corner.
            start = (0..low.len())
                .max_by(|&a, &b| low[a].at[1].total_cmp(&low[b].at[1]).then(b.cmp(&a)))
                .unwrap_or(0);
            let at = low[start].at[0];
            high = vec![
                Corner {
                    at: [at + period, high[0].at[1]],
                    ..high[0]
                },
                Corner {
                    at: [at, high[0].at[1]],
                    side: bridge,
                    ..high[0]
                },
            ];
        } else {
            let first = lowest(&high);
            high.rotate_left(first);
            // What went to the back comes a turn later, and this loop
            // comes back.
            let count = high.len();
            for corner in &mut high[count - first..] {
                corner.at[0] -= period;
            }
            let (at, by) = under(&mut low, high[0].at, Some(period))?;
            start = at;
            for corner in &mut high {
                corner.at[0] += period - by;
            }
            close(&mut high, -period);
            let last = high.len() - 1;
            high[last].side = bridge;
        }
        let mut polygon: Polygon = low[start..].to_vec();
        if start > 0 {
            polygon.pop();
            polygon.extend(low[..=start].iter().map(|&c| moved(c, [period, 0.0])));
        }
        let last = polygon.len() - 1;
        polygon[last].side = bridge;
        polygon.extend(high);
        Ok(polygon)
    }

    /// Points of this face alone on a line around it, which its triangles
    /// keep.
    fn ring_at(&mut self, at: f64, period: f64, quarter: bool) -> Result<Vec<Corner>, String> {
        let place = |along: f64| if quarter { [-at, along] } else { [along, at] };
        let (from, to) = (place(0.0), place(period));
        let curve = Curve::Upon {
            surface: self.surface.clone(),
            curve: Arc::new(Curve::Line {
                origin: [from[0], from[1], 0.0],
                along: [to[0] - from[0], to[1] - from[1], 0.0],
            }),
        };
        let cuts = Curve::Part {
            curve: Arc::new(curve),
            from: 0.0,
            to: 1.0,
        }
        .cut(0.0, 1.0, self.fine)
        .map_err(|error| error.to_string())?;
        Ok(cuts[..cuts.len() - 1]
            .iter()
            .map(|&part| {
                let place = place(part * period);
                Corner {
                    id: self.new_point(self.surface.at(place[0], place[1]).0),
                    at: [part * period, at],
                    pole: None,
                    side: Side::Edge,
                }
            })
            .collect())
    }

    /// All of a closed surface but its holes: cut along a line around it
    /// that touches none of them.
    fn endless(
        &mut self,
        holes: Vec<Ring>,
        period: f64,
        quarter: bool,
    ) -> Result<Vec<Polygon>, String> {
        let mut poles: Vec<Pole> = (self.poles.iter().copied())
            .filter(|pole| pole.fixed == 1)
            .collect();
        poles.sort_by(|a, b| a.at.total_cmp(&b.at));
        let turns = self.periods[1];
        let (bottom, top) = match (turns, &poles[..]) {
            (Some(period), _) => (0.0, period),
            (None, [low, .., high]) => (low.at, high.at),
            _ => return Err("a face without an outline".into()),
        };
        // The middle of the widest stretch without a hole.
        let mut taken: Vec<(f64, f64)> = vec![];
        for hole in &holes {
            let (low, high) = hole
                .corners
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), corner| {
                    (low.min(corner.at[1]), high.max(corner.at[1]))
                });
            match turns {
                Some(over) => {
                    let by = -((low - bottom) / over).floor() * over;
                    taken.push((low + by, high + by));
                    taken.push((low + by - over, high + by - over));
                }
                None => taken.push((low, high)),
            }
        }
        taken.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = (0.0, 0.5 * (bottom + top));
        let mut free = bottom;
        for &(low, high) in taken.iter().chain([&(top, top)]) {
            if low - free > best.0 {
                best = (low - free, 0.5 * (low + free));
            }
            free = free.max(high);
        }
        if best.0 <= 1e-6 * (top - bottom) {
            return Err("a closed surface with holes all along it is not read yet".into());
        }
        let at = best.1;
        let ring = self.ring_at(at, period, quarter)?;
        if let Some(over) = turns {
            // A tube closed into a ring: cut twice more, so that no side of
            // a triangle reaches around it.
            let mut rings = vec![ring];
            for third in [1.0, 2.0] {
                let height = at + over * third / 3.0;
                rings.push(self.ring_at(height, period, quarter)?);
            }
            let above = rings[0].iter().map(|&c| moved(c, [0.0, over])).collect();
            rings.push(above);
            // Holes stand where the free stretch is not, wholly in a band or
            // across one of the added rings, which then have to go.
            let across = |height: f64| {
                holes.iter().any(|hole| {
                    let low = hole
                        .corners
                        .iter()
                        .map(|c| c.at[1])
                        .fold(f64::INFINITY, f64::min);
                    let high = hole
                        .corners
                        .iter()
                        .map(|c| c.at[1])
                        .fold(f64::NEG_INFINITY, f64::max);
                    let by = -((low - at) / over).floor() * over;
                    low + by <= height && height <= high + by
                })
            };
            let mut heights = vec![at, at + over / 3.0, at + over * 2.0 / 3.0, at + over];
            for k in [2, 1] {
                if across(heights[k]) {
                    heights.remove(k);
                    rings.remove(k);
                }
            }
            let mut left = holes;
            let mut polygons = Vec::new();
            for k in 1..rings.len() {
                let (own, others): (Vec<Ring>, Vec<Ring>) = left.into_iter().partition(|hole| {
                    let low = hole
                        .corners
                        .iter()
                        .map(|c| c.at[1])
                        .fold(f64::INFINITY, f64::min);
                    low - ((low - at) / over).floor() * over < heights[k]
                });
                left = others;
                polygons.push(self.band(rings[k - 1].clone(), reversed(&rings[k]), own, period)?);
            }
            return Ok(polygons);
        }
        let end = |maker: &mut Self, pole: Pole| {
            vec![Corner {
                id: maker.new_point(pole.point),
                at: [0.0, pole.at],
                pole: Some(0),
                side: Side::Pole,
            }]
        };
        let (over, below): (Vec<Ring>, Vec<Ring>) =
            (holes.into_iter()).partition(|hole| hole.corners[0].at[1] > at);
        let south = end(self, poles[0]);
        let north = end(self, poles[poles.len() - 1]);
        Ok(vec![
            self.band(south, reversed(&ring), below, period)?,
            self.band(ring, north, over, period)?,
        ])
    }
}

fn lowest(corners: &[Corner]) -> usize {
    (0..corners.len())
        .min_by(|&a, &b| {
            let key = |k: usize| (corners[k].at[1], corners[k].at[0]);
            let (a, b) = (key(a), key(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
        .unwrap_or(0)
}

/// The sides of an outline that pass under or over a place, with by how much
/// they had to be moved along: side, move and height.
fn passing(
    outline: &[Corner],
    x: f64,
    around: Option<f64>,
) -> impl Iterator<Item = (usize, f64, f64)> {
    let count = outline.len();
    let sides = if around.is_some() { count - 1 } else { count };
    (0..sides).flat_map(move |k| {
        let (a, b) = (outline[k].at, outline[(k + 1) % count].at);
        let first = match around {
            Some(period) => ((x - a[0]) / period).ceil() as i64 - 1,
            None => 0,
        };
        let steps = if around.is_some() { 0..3 } else { 0..1 };
        steps.filter_map(move |step| {
            let by = around.map_or(0.0, |period| (first + step) as f64 * period);
            let (low, high) = (a[0] + by, b[0] + by);
            // The inside is over a side that runs on.
            (low <= x && x < high).then(|| (k, by, a[1] + (x - low) / (high - low) * (b[1] - a[1])))
        })
    })
}

fn height_under(outline: &[Corner], x: f64, period: f64) -> Option<f64> {
    passing(outline, x, Some(period))
        .map(|(_, _, y)| y)
        .reduce(f64::max)
}

/// The corner of an outline that a bridge from `from` can go down to, and by
/// how much the outline is moved along for it.
fn under(outline: &mut Vec<Corner>, from: P2, around: Option<f64>) -> Result<(usize, f64), String> {
    let slack = {
        let (low, high) = (outline.iter()).fold((f64::INFINITY, f64::NEG_INFINITY), |held, c| {
            (held.0.min(c.at[1]), held.1.max(c.at[1]))
        });
        1e-9 * (high - low)
            .max((from[1] - low).abs())
            .max(around.unwrap_or(0.0))
    };
    let hit = passing(outline, from[0], around)
        .filter(|&(_, _, y)| y <= from[1] + slack)
        .reduce(|best, next| if next.2 > best.2 { next } else { best });
    let Some((side, by, y)) = hit else {
        // Nothing under it can only be a hole that touches the outline or
        // crosses it; the nearest corner will do.
        let nearest = (0..outline.len()).min_by(|&a, &b| {
            let off = |k: usize| {
                (outline[k].at[0] - from[0]).powi(2) + (outline[k].at[1] - from[1]).powi(2)
            };
            off(a).total_cmp(&off(b))
        });
        return nearest
            .map(|at| (at, 0.0))
            .ok_or_else(|| "a hole outside of the face".to_owned());
    };
    let count = outline.len();
    if outline[side].side == Side::Pole {
        // A pole is met wherever it is.
        let next = (side + 1) % count;
        for (at, by) in [(side, by), (next, by)] {
            if (outline[at].at[0] + by - from[0]).abs() <= slack {
                return Ok(match around {
                    Some(period) if at + 1 == count => (0, by + period),
                    _ => (at, by),
                });
            }
        }
        let corner = Corner {
            at: [from[0] - by, outline[side].at[1]],
            ..outline[side]
        };
        outline.insert(side + 1, corner);
        return Ok((side + 1, by));
    }
    let next = (side + 1) % count;
    let foot = [from[0], y];
    let place = |k: usize, by: f64| [outline[k].at[0] + by, outline[k].at[1]];
    // The end of the side that turns least from straight down, or another
    // corner that stands in the way of it. Never the nearer end as such: a
    // bridge that runs level can lie on the lowest side of its own hole.
    let (start, end) = (place(side, by), place(next, by));
    let ends = if slant(from, start) <= slant(from, end) {
        [(side, start), (next, end)]
    } else {
        [(next, end), (side, start)]
    };
    let mut best = None;
    for (at, tip) in ends {
        let (a, b, c) = if tip[0] < from[0] {
            (from, tip, foot)
        } else {
            (from, foot, tip)
        };
        let mut chosen = (at, by, slant(from, tip), distance2(from, tip));
        let copies: &[f64] = if around.is_some() {
            &[-1.0, 0.0, 1.0]
        } else {
            &[0.0]
        };
        for &copy in copies {
            let by = by + copy * around.unwrap_or(0.0);
            for k in 0..count {
                let p = place(k, by);
                if p == tip || p == from {
                    continue;
                }
                let inside = turn(a, b, p) >= 0.0 && turn(b, c, p) >= 0.0 && turn(c, a, p) >= 0.0;
                if !inside || p[1] >= from[1] {
                    continue;
                }
                let (steep, far) = (slant(from, p), distance2(from, p));
                if steep < chosen.2 || (steep == chosen.2 && far < chosen.3) {
                    chosen = (k, by, steep, far);
                }
            }
        }
        best = Some(chosen);
        if chosen.0 == at {
            break;
        }
    }
    let (at, by, _, _) = best.expect("a side has ends");
    // A corner that bridges start from is there more than once; the one that
    // opens towards the hole is meant.
    let tip = place(at, by);
    let chain = around.is_some();
    let opens = |k: usize| {
        let before = match (k, around) {
            (0, Some(period)) => {
                let last = outline[count - 2].at;
                [last[0] - period, last[1]]
            }
            (0, None) => outline[count - 1].at,
            _ => outline[k - 1].at,
        };
        let after = match (k + 1 == count, around) {
            (true, Some(period)) => [outline[1].at[0] + period, outline[1].at[1]],
            (true, None) => outline[0].at,
            _ => outline[k + 1].at,
        };
        let shift = |p: P2| [p[0] + by, p[1]];
        opens_to(shift(before), tip, shift(after), from)
    };
    let same = (0..count)
        .filter(|&k| outline[k].id == outline[at].id && place(k, by) == tip)
        .find(|&k| opens(k));
    let mut at = same.unwrap_or(at);
    let mut by = by;
    if chain && at + 1 == count {
        // The end of a chain is its start one turn on.
        at = 0;
        by += around.unwrap_or(0.0);
    }
    Ok((at, by))
}

/// How far from straight down a place is seen; endless for one not below.
fn slant(from: P2, to: P2) -> f64 {
    if to[1] >= from[1] {
        return f64::INFINITY;
    }
    (to[0] - from[0]).abs() / (from[1] - to[1])
}

fn distance2(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maker(surface: &Arc<Surface>) -> Maker<'_> {
        Maker {
            surface,
            fine: Fineness::default(),
            periods: [None; 2],
            poles: vec![],
            own: vec![],
            bridges: 0,
        }
    }

    /// Two sides that cross away from their ends.
    fn crossing(outline: &[Corner]) -> Option<(P2, P2, P2, P2)> {
        let count = outline.len();
        let side = |k: usize| (outline[k].at, outline[(k + 1) % count].at);
        for i in 0..count {
            for j in i + 1..count {
                let ((a, b), (c, d)) = (side(i), side(j));
                let small = 1e-9;
                if turn(a, b, c) * turn(a, b, d) < -small && turn(c, d, a) * turn(c, d, b) < -small
                {
                    return Some((a, b, c, d));
                }
            }
        }
        None
    }

    #[test]
    fn many_holes_in_a_grid_are_joined_without_crossing() {
        let plane = Arc::new(Surface::Plane(crate::math::Frame::new(
            [0.0; 3], None, None,
        )));
        for (n, count) in [
            (3usize, 84u32),
            (6, 81),
            (7, 82),
            (8, 83),
            (9, 84),
            (12, 115),
            (6, 13),
            (6, 14),
        ] {
            let wide = 5.0 * n as f64 + 1.0;
            let mut id = 0;
            let mut corner = |at: P2| {
                id += 1;
                Corner {
                    id,
                    at,
                    pole: None,
                    side: Side::Edge,
                }
            };
            let mut outline: Vec<Corner> = [[0.0, 0.0], [wide, 0.0], [wide, wide], [0.0, wide]]
                .map(&mut corner)
                .to_vec();
            let holes: Vec<Vec<Corner>> = (0..n * n)
                .map(|k| {
                    let (x, y) = (3.0 + 5.0 * (k / n) as f64, 3.0 + 5.0 * (k % n) as f64);
                    (0..count)
                        .map(|k| {
                            let turn = -std::f64::consts::TAU * f64::from(k) / f64::from(count);
                            corner([x + 2.0 * turn.cos(), y + 2.0 * turn.sin()])
                        })
                        .collect()
                })
                .collect();
            let mut maker = maker(&plane);
            maker.take_in(&mut outline, holes, None).unwrap();
            assert_eq!(crossing(&outline), None, "{n} {count}");
            assert_eq!(
                crate::clip::clip(&outline, [1.0, 1.0]).forced,
                0,
                "{n} {count}"
            );
        }
    }
}
