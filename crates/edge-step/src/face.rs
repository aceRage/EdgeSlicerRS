//! Triangles for one face: its outline is cut into triangles in the
//! parameter plane, and those are divided until they lie as close to the
//! surface as asked. The points along the edges are given and stay.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::Fineness;
use crate::clip::{Clipped, Cut, NOBODY, clip};
use crate::curve::off_segment;
use crate::math::{P2, P3, angle, cross, distance, dot, length, sub, unit};
use crate::outline::{Corner, Lines, OWN, Outline, outline};
use crate::shape::{Face, Shape};
use crate::surface::Surface;

/// The most triangles of one face.
const MOST: usize = 1_000_000;

pub struct FaceMesh {
    /// Points only this face has; numbers from [`OWN`] on count in them.
    pub own: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    /// Whether the outline crossed itself.
    pub crossed: bool,
}

/// `stop` ends it early with what is there, which nobody then looks at.
pub fn mesh(
    shape: &Shape,
    face: &Face,
    lines: &Lines,
    fine: Fineness,
    stop: &AtomicBool,
) -> Result<FaceMesh, String> {
    let Outline {
        polygons,
        own,
        quarter,
    } = outline(shape, face, lines, fine)?;
    let mut whole = FaceMesh {
        own,
        triangles: vec![],
        crossed: false,
    };
    for polygon in polygons {
        let scale = scale_of(&face.surface, &polygon, quarter);
        let clipped = clip(&polygon, scale);
        whole.crossed |= clipped.forced > 0;
        let mut work = Work {
            surface: &face.surface,
            quarter,
            scale,
            lines,
            own: std::mem::take(&mut whole.own),
            fine,
            stop,
            triangles: vec![],
            round: 0,
        };
        work.start(&polygon, &clipped);
        work.refine()?;
        whole.own = work.own;
        whole.triangles.extend(
            (work.triangles.iter())
                .filter(|triangle| !triangle.gone)
                .map(|triangle| triangle.corners.map(|corner| corner.id))
                .filter(|[a, b, c]| a != b && b != c && c != a),
        );
    }
    if !face.outward {
        for triangle in &mut whole.triangles {
            triangle.swap(1, 2);
        }
    }
    Ok(whole)
}

/// How long a unit of each parameter is on this part of the surface.
fn scale_of(surface: &Surface, polygon: &[Corner], quarter: bool) -> P2 {
    let mut sum = [0.0; 2];
    let step = (polygon.len() / 16).max(1);
    let mut count = 0.0;
    for corner in polygon.iter().step_by(step) {
        let (_, by_u, by_v) = at(surface, corner.at, quarter);
        sum[0] += length(by_u);
        sum[1] += length(by_v);
        count += 1.0;
    }
    let size = sum.map(|sum| sum / count);
    let most = size[0].max(size[1]).max(1e-300);
    size.map(|size| size.max(1e-6 * most))
}

/// The surface at a place of the outline's plane.
fn at(surface: &Surface, place: P2, quarter: bool) -> (P3, P3, P3) {
    if quarter {
        let (point, by_u, by_v) = surface.at(-place[1], place[0]);
        (point, by_v, by_u.map(|c| -c))
    } else {
        surface.at(place[0], place[1])
    }
}

#[derive(Clone, Copy)]
struct Triangle {
    corners: [Corner; 3],
    over: [u32; 3],
    fixed: [bool; 3],
    gone: bool,
    /// When it was made.
    round: u32,
}

struct Work<'a> {
    surface: &'a Surface,
    quarter: bool,
    scale: P2,
    lines: &'a Lines,
    own: Vec<P3>,
    fine: Fineness,
    stop: &'a AtomicBool,
    triangles: Vec<Triangle>,
    round: u32,
}

/// Twice the area of a triangle in the parameter plane; the place of a pole
/// along itself is taken from the other two corners.
fn spread([a, b, c]: [&Corner; 3]) -> f64 {
    let place = |own: &Corner, others: [&Corner; 2]| {
        let mut at = own.at;
        if let Some(free) = own.pole {
            at[free] = 0.5 * (others[0].at[free] + others[1].at[free]);
        }
        at
    };
    let (a, b, c) = (place(a, [b, c]), place(b, [c, a]), place(c, [a, b]));
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

impl Work<'_> {
    fn point(&self, id: u32) -> P3 {
        if id >= OWN {
            self.own[(id - OWN) as usize]
        } else {
            self.lines.points[id as usize]
        }
    }

    fn start(&mut self, polygon: &[Corner], clipped: &Clipped) {
        // At first in the parameter plane alone, where a pole is a line and
        // its ends are corners like others.
        self.triangles = (clipped.cuts.iter())
            .map(
                |&Cut {
                     corners,
                     over,
                     fixed,
                 }| Triangle {
                    corners: corners.map(|k| Corner {
                        pole: None,
                        ..polygon[k as usize]
                    }),
                    over,
                    fixed,
                    gone: false,
                    round: 0,
                },
            )
            .collect();
        self.sow(polygon);
        let mut queue: Vec<u32> = (0..3 * self.triangles.len() as u32).collect();
        self.flip(&mut queue);
        self.round = 1;
        let poles: Vec<(u32, usize)> = (polygon.iter())
            .filter_map(|corner| Some((corner.id, corner.pole?)))
            .collect();
        if poles.is_empty() {
            return;
        }
        for corner in self.triangles.iter_mut().flat_map(|t| &mut t.corners) {
            corner.pole = (poles.iter().find(|pole| pole.0 == corner.id)).map(|pole| pole.1);
        }
        // One with two corners at one pole is no triangle in space; what is
        // over its other two sides meets there.
        for t in 0..self.triangles.len() {
            let held = self.triangles[t];
            let Some(flat) = (0..3).find(|&k| {
                let (a, b) = (held.corners[k], held.corners[(k + 1) % 3]);
                a.id == b.id && a.pole.is_some() && b.pole.is_some()
            }) else {
                continue;
            };
            let sides = [(flat + 1) % 3, (flat + 2) % 3];
            let over = sides.map(|side| held.over[side]);
            for (one, other, side) in [(over[0], over[1], sides[1]), (over[1], over[0], sides[0])] {
                if one != NOBODY {
                    let there = &mut self.triangles[one as usize / 3];
                    there.over[one as usize % 3] = other;
                    // Along an edge into the pole the other half keeps it.
                    there.fixed[one as usize % 3] |= held.fixed[side];
                }
            }
            self.triangles[t].gone = true;
        }
    }

    /// Puts points on a coarse grid into a face that reaches around a good
    /// part of its surface. With corners at its rim only, a sphere whose rim
    /// is a seam would start from triangles that are all flat in space, and
    /// nothing could be told from their sides.
    fn sow(&mut self, polygon: &[Corner]) {
        if matches!(
            self.surface,
            Surface::Plane(_)
                | Surface::Cylinder { .. }
                | Surface::Cone { .. }
                | Surface::Extrusion { .. }
        ) {
            return;
        }
        let mut periods = self.surface.periods();
        if self.quarter {
            periods.swap(0, 1);
        }
        let reach = [0, 1].map(|axis| {
            (polygon.iter().map(|corner| corner.at[axis]))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |held, at| {
                    (held.0.min(at), held.1.max(at))
                })
        });
        let wide = (0..2).any(|axis| {
            periods[axis].is_some_and(|period| reach[axis].1 - reach[axis].0 > period / 6.0)
        });
        if !wide {
            return;
        }
        let counts = [0, 1].map(|axis| match periods[axis] {
            Some(period) => ((reach[axis].1 - reach[axis].0) / (period / 8.0))
                .ceil()
                .clamp(1.0, 16.0) as usize,
            None => 4,
        });
        let line = |axis: usize, k: usize| {
            let (from, to) = reach[axis];
            from + (to - from) * (k as f64 + 0.5) / counts[axis] as f64
        };
        for i in 0..counts[0] {
            for j in 0..counts[1] {
                self.plant([line(0, i), line(1, j)]);
            }
        }
    }

    /// Puts a point into the triangle it lies in, when it is well inside.
    fn plant(&mut self, place: P2) {
        let turn =
            |a: P2, b: P2, c: P2| (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        let found = self.triangles.iter().position(|triangle| {
            let [a, b, c] = triangle.corners.map(|corner| corner.at);
            let whole = turn(a, b, c);
            let parts = [turn(a, b, place), turn(b, c, place), turn(c, a, place)];
            whole > 0.0
                && (parts.iter().zip(triangle.over))
                    .all(|(&part, over)| part > whole * if over == NOBODY { 0.02 } else { 1e-6 })
        });
        if let Some(t) = found {
            self.divide(t as u32, place);
        }
    }

    /// The place between two corners, `part` of the way along.
    fn between(a: &Corner, b: &Corner, part: f64) -> P2 {
        let mut from = a.at;
        let mut to = b.at;
        match (a.pole, b.pole) {
            (Some(free), None) => from[free] = to[free],
            (None, Some(free)) => to[free] = from[free],
            _ => {}
        }
        [
            from[0] + (to[0] - from[0]) * part,
            from[1] + (to[1] - from[1]) * part,
        ]
    }

    /// How far the surface is from a side, in parts of what is allowed.
    fn off(&self, a: &Corner, b: &Corner) -> f64 {
        // A point of an edge may lie beside the surface by more than what is
        // asked for, and no number of triangles would help that: the
        // surface is held against itself.
        let foot = |corner: &Corner| {
            if corner.id >= OWN {
                self.point(corner.id)
            } else {
                at(self.surface, corner.at, self.quarter).0
            }
        };
        let (from, to) = (foot(a), foot(b));
        let far = |part: f64| {
            let (point, _, _) = at(self.surface, Self::between(a, b, part), self.quarter);
            off_segment(point, from, to)
        };
        let mut off = far(0.5);
        if matches!(
            self.surface,
            Surface::Spline(_)
                | Surface::Extrusion { .. }
                | Surface::Revolution { .. }
                | Surface::Offset { .. }
        ) {
            off = off.max(far(0.25)).max(far(0.75));
        }
        let mut most = off / (1.05 * self.fine.linear);
        if !off.is_finite() {
            return 0.0;
        }
        let long = distance(from, to).min(self.apart(a, b));
        if long > self.fine.least() && a.pole.is_none() && b.pole.is_none() {
            let normal = |corner: &Corner| {
                let (_, by_u, by_v) = at(self.surface, corner.at, self.quarter);
                unit(cross(by_u, by_v))
            };
            // Inside a face Open CASCADE lets the surface turn by twice as
            // much as along an edge.
            if let (Some(a), Some(b)) = (normal(a), normal(b)) {
                most = most.max(angle(a, b) / (2.0 * self.fine.angular));
            }
        }
        most
    }

    fn refine(&mut self) -> Result<(), String> {
        if matches!(self.surface, Surface::Plane(_)) {
            return Ok(());
        }
        // Each side once with how far off it is; those that are too far are
        // halved, the worst first, until none is.
        let mut look: Vec<u32> = (0..3 * self.triangles.len() as u32).collect();
        for round in 2..=200 {
            if self.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            self.round = round;
            let mut worst: Vec<(f64, u32)> = Vec::new();
            for &side in &look {
                let (t, k) = (side as usize / 3, side as usize % 3);
                let held = &self.triangles[t];
                let over = held.over[k];
                if held.gone || held.fixed[k] || over == NOBODY {
                    continue;
                }
                let off = self.off(&held.corners[k], &held.corners[(k + 1) % 3]);
                if off > 1.0 {
                    if self.torn(&held.corners[k], &held.corners[(k + 1) % 3]) {
                        return Err("its surface is torn or folded".into());
                    }
                    worst.push((off, side.min(over)));
                }
            }
            worst.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            worst.dedup_by_key(|item| item.1);
            let mut touched = Vec::new();
            for &(_, side) in &worst {
                let (t, k) = (side as usize / 3, side as usize % 3);
                // A triangle that was cut in this round waits for the next.
                let over = self.triangles[t].over[k];
                if self.is_new(t) || self.is_new(over as usize / 3) {
                    continue;
                }
                self.halve(side, &mut touched);
            }
            if worst.is_empty() {
                self.middles(&look, &mut touched);
                if touched.is_empty() {
                    return Ok(());
                }
            }
            if self.triangles.len() > MOST {
                return Err("it takes too many triangles at this fineness".into());
            }
            let mut queue: Vec<u32> = touched
                .iter()
                .flat_map(|&t| [3 * t, 3 * t + 1, 3 * t + 2])
                .collect();
            let turned = self.flip(&mut queue);
            look = touched
                .into_iter()
                .chain(turned)
                .flat_map(|t| [3 * t, 3 * t + 1, 3 * t + 2])
                .chain(worst.iter().map(|item| item.1))
                .collect();
            look.sort_unstable();
            look.dedup();
        }
        Ok(())
    }

    /// How long a side is by its parameters.
    fn apart(&self, a: &Corner, b: &Corner) -> f64 {
        let along = |axis: usize| {
            if a.pole == Some(axis) || b.pole == Some(axis) {
                0.0
            } else {
                (a.at[axis] - b.at[axis]) * self.scale[axis]
            }
        };
        along(0).hypot(along(1))
    }

    /// Whether the surface turns right back over a short side, as one put too
    /// far beside a tighter bend does.
    fn folded(&self, a: &Corner, b: &Corner) -> bool {
        if a.pole.is_some() || b.pole.is_some() {
            return false;
        }
        let [from, to] = [a, b].map(|corner| at(self.surface, corner.at, self.quarter));
        if distance(from.0, to.0) > self.fine.linear {
            return false;
        }
        let normal = |(_, by_u, by_v): (P3, P3, P3)| {
            let normal = cross(by_u, by_v);
            let long = length(normal);
            (long > 1e-3 * length(by_u) * length(by_v) && length(by_u) * length(by_v) > 1e-12)
                .then(|| normal.map(|c| c / long))
        };
        matches!((normal(from), normal(to)), (Some(a), Some(b)) if dot(a, b) < -0.95)
    }

    /// Whether a side goes over a tear, which no cut closes: next to nothing
    /// by its parameters, and its middle many times that off. The slopes of
    /// the surface there are no help, being endless.
    fn torn(&self, a: &Corner, b: &Corner) -> bool {
        let long = self.apart(a, b);
        if self.folded(a, b) {
            return true;
        }
        if long > 0.1 * self.fine.linear {
            return false;
        }
        let point = |part: f64| at(self.surface, Self::between(a, b, part), self.quarter).0;
        let (from, to) = (point(0.0), point(1.0));
        [0.25, 0.5, 0.75]
            .iter()
            .any(|&part| off_segment(point(part), from, to) > self.fine.linear.max(10.0 * long))
    }

    /// Whether a triangle was made in this round.
    fn is_new(&self, t: usize) -> bool {
        self.triangles[t].round == self.round
    }

    fn add(&mut self, place: P2) -> Corner {
        let (point, _, _) = at(self.surface, place, self.quarter);
        self.own.push(point);
        Corner {
            id: OWN + self.own.len() as u32 - 1,
            at: place,
            pole: None,
            side: crate::outline::Side::Edge,
        }
    }

    /// Gives a triangle's side what is over it, both ways.
    fn join(&mut self, side: u32, over: u32) {
        self.triangles[side as usize / 3].over[side as usize % 3] = over;
        if over != NOBODY {
            self.triangles[over as usize / 3].over[over as usize % 3] = side;
        }
    }

    /// Puts a point in the middle of a side and cuts both triangles there.
    fn halve(&mut self, side: u32, touched: &mut Vec<u32>) {
        let over = self.triangles[side as usize / 3].over[side as usize % 3];
        let (t, k) = (side as usize / 3, side as usize % 3);
        let (s, j) = (over as usize / 3, over as usize % 3);
        if t == s {
            return;
        }
        let one = self.triangles[t];
        let two = self.triangles[s];
        let [a, b, c] = [0, 1, 2].map(|n| one.corners[(k + n) % 3]);
        let [b2, a2, d] = [0, 1, 2].map(|n| two.corners[(j + n) % 3]);
        let place = Self::between(&a, &b, 0.5);
        let middle = self.add(place);
        // The same point as the other side counts its turns.
        let other = Corner {
            at: Self::between(&b2, &a2, 0.5),
            ..middle
        };
        let (t2, s2) = (self.triangles.len() as u32, self.triangles.len() as u32 + 1);
        let (t, s) = (t as u32, s as u32);
        let round = self.round;
        let make = |corners, fixed| Triangle {
            corners,
            over: [NOBODY; 3],
            fixed,
            gone: false,
            round,
        };
        let (bc, ca) = ((k + 1) % 3, (k + 2) % 3);
        let (ad, db) = ((j + 1) % 3, (j + 2) % 3);
        self.triangles[t as usize] = make([a, middle, c], [false, false, one.fixed[ca]]);
        self.triangles[s as usize] = make([b2, other, d], [false, false, two.fixed[db]]);
        self.triangles
            .push(make([middle, b, c], [false, one.fixed[bc], false]));
        self.triangles
            .push(make([other, a2, d], [false, two.fixed[ad], false]));
        // What was over the four outer sides; one of them may be a side of
        // these two triangles themselves.
        let moved = |over: u32| match over {
            _ if over == NOBODY => NOBODY,
            _ if over / 3 == t && over as usize % 3 == ca => 3 * t + 2,
            _ if over / 3 == t && over as usize % 3 == bc => 3 * t2 + 1,
            _ if over / 3 == s && over as usize % 3 == db => 3 * s + 2,
            _ if over / 3 == s && over as usize % 3 == ad => 3 * s2 + 1,
            _ => over,
        };
        self.join(3 * t + 2, moved(one.over[ca]));
        self.join(3 * t2 + 1, moved(one.over[bc]));
        self.join(3 * s + 2, moved(two.over[db]));
        self.join(3 * s2 + 1, moved(two.over[ad]));
        self.join(3 * t + 1, 3 * t2 + 2);
        self.join(3 * s + 1, 3 * s2 + 2);
        self.join(3 * t, 3 * s2);
        self.join(3 * t2, 3 * s);
        touched.extend([t, s, t2, s2]);
    }

    /// Cuts a triangle into three around a point in it.
    fn divide(&mut self, t: u32, place: P2) -> [u32; 3] {
        let held = self.triangles[t as usize];
        let corners = held.corners;
        let middle = self.add(place);
        let first = self.triangles.len() as u32;
        let numbers = [t, first, first + 1];
        for k in 0..3 {
            let part = Triangle {
                corners: [corners[k], corners[(k + 1) % 3], middle],
                over: [NOBODY; 3],
                fixed: [held.fixed[k], false, false],
                gone: false,
                round: self.round,
            };
            if k == 0 {
                self.triangles[t as usize] = part;
            } else {
                self.triangles.push(part);
            }
        }
        for k in 0..3 {
            let mut over = held.over[k];
            if over != NOBODY && over / 3 == t {
                over = 3 * numbers[over as usize % 3];
            }
            self.join(3 * numbers[k], over);
            self.join(3 * numbers[k] + 1, 3 * numbers[(k + 1) % 3] + 2);
        }
        numbers
    }

    /// Looks at the middle of triangles whose sides are all close enough,
    /// and puts a point where the surface is still too far off: a dome over
    /// three straight edges.
    fn middles(&mut self, look: &[u32], touched: &mut Vec<u32>) {
        let mut seen: Vec<u32> = look.iter().map(|side| side / 3).collect();
        seen.dedup();
        for t in seen {
            let held = self.triangles[t as usize];
            if held.gone || self.is_new(t as usize) {
                continue;
            }
            let corners = held.corners;
            let mut place = [0.0; 2];
            let free = |axis: usize| {
                (corners.iter().filter(|corner| corner.pole != Some(axis))).count() as f64
            };
            let free = [free(0), free(1)];
            for corner in &corners {
                for axis in 0..2 {
                    if corner.pole != Some(axis) {
                        place[axis] += corner.at[axis] / free[axis];
                    }
                }
            }
            let [a, b, c] = corners.map(|corner| at(self.surface, corner.at, self.quarter).0);
            let Some(normal) = unit(cross(sub(b, a), sub(c, a))) else {
                continue;
            };
            let (point, _, _) = at(self.surface, place, self.quarter);
            // Only a triangle that is wide enough for the distance to say
            // anything.
            let off = dot(sub(point, a), normal).abs();
            if off.is_nan() || off <= 1.3 * self.fine.linear {
                continue;
            }
            touched.extend(self.divide(t, place));
        }
    }

    /// Turns sides whose two triangles are better cut the other way, until
    /// none is left; gives back which triangles changed.
    fn flip(&mut self, queue: &mut Vec<u32>) -> Vec<u32> {
        let mut changed = Vec::new();
        // In a plane this comes to an end by itself, after as many as the
        // square of the corners at worst; in space it is only likely to.
        let count = self.triangles.len();
        let mut left = 40 * count + 1000;
        if self.round == 0 {
            left += (count * count).min(20_000_000);
        }
        queue.reverse();
        while let Some(side) = queue.pop() {
            let (t, k) = (side as usize / 3, side as usize % 3);
            let one = self.triangles[t];
            let over = one.over[k];
            if one.gone || one.fixed[k] || over == NOBODY {
                continue;
            }
            let (s, j) = (over as usize / 3, over as usize % 3);
            let two = self.triangles[s];
            if s == t || two.fixed[j] {
                continue;
            }
            let [a, b, c] = [0, 1, 2].map(|n| one.corners[(k + n) % 3]);
            let [b2, a2, mut d] = [0, 1, 2].map(|n| two.corners[(j + n) % 3]);
            // The far corner as this triangle counts turns.
            let shift = if a.pole.is_none() {
                [a.at[0] - a2.at[0], a.at[1] - a2.at[1]]
            } else {
                [b.at[0] - b2.at[0], b.at[1] - b2.at[1]]
            };
            d.at = [d.at[0] + shift[0], d.at[1] + shift[1]];
            if c.id == d.id || !self.better(&a, &b, &c, &d) {
                continue;
            }
            left -= 1;
            if left == 0 {
                break;
            }
            let (t, s) = (t as u32, s as u32);
            let (bc, ca) = ((k + 1) % 3, (k + 2) % 3);
            let (ad, db) = ((j + 1) % 3, (j + 2) % 3);
            // The one keeps `c a d`, the other gets `d b c`.
            let make = |corners, fixed| Triangle {
                corners,
                over: [NOBODY; 3],
                fixed,
                gone: false,
                round: one.round,
            };
            self.triangles[t as usize] = make([c, a, d], [one.fixed[ca], two.fixed[ad], false]);
            self.triangles[s as usize] = make([d, b, c], [two.fixed[db], one.fixed[bc], false]);
            let moved = |over: u32| match over {
                _ if over == NOBODY => NOBODY,
                _ if over / 3 == t && over as usize % 3 == ca => 3 * t,
                _ if over / 3 == t && over as usize % 3 == bc => 3 * s + 1,
                _ if over / 3 == s && over as usize % 3 == ad => 3 * t + 1,
                _ if over / 3 == s && over as usize % 3 == db => 3 * s,
                _ => over,
            };
            self.join(3 * t, moved(one.over[ca]));
            self.join(3 * t + 1, moved(two.over[ad]));
            self.join(3 * s, moved(two.over[db]));
            self.join(3 * s + 1, moved(one.over[bc]));
            self.join(3 * t + 2, 3 * s + 2);
            queue.extend([3 * t, 3 * t + 1, 3 * s, 3 * s + 1]);
            changed.extend([t, s]);
        }
        changed
    }

    /// Whether the side from `a` to `b`, with `c` to its left and `d` to its
    /// right, is better turned to run from `c` to `d`.
    fn better(&self, a: &Corner, b: &Corner, c: &Corner, d: &Corner) -> bool {
        // Both new triangles have to lie the right way up.
        let old = [spread([a, b, c]), spread([b, a, d])];
        let least = 1e-9 * (old[0] + old[1]).abs();
        if !(spread([c, a, d]) > least && spread([d, b, c]) > least) {
            return false;
        }
        // A corner in a pole can leave a triangle without any width: two
        // points of a seam with the far end of the pole. Nothing is worse.
        if old[0] <= least || old[1] <= least {
            return true;
        }
        // The four corners as they lie on the surface around the side. On a
        // plane and on what is rolled out of one that is exact, and across a
        // good part of a turn distances in space say nothing; elsewhere they
        // are taken.
        let periods = self.surface.periods();
        let wide = (0..2).any(|axis| {
            let Some(period) = periods[if self.quarter { 1 - axis } else { axis }] else {
                return false;
            };
            let places = [a, b, c, d]
                .into_iter()
                .filter(|corner| corner.pole != Some(axis))
                .map(|corner| corner.at[axis]);
            let (low, high) = places.fold((f64::INFINITY, f64::NEG_INFINITY), |held, at| {
                (held.0.min(at), held.1.max(at))
            });
            high - low > period / 6.0
        });
        let flat = wide
            || self.round == 0
            || matches!(
                self.surface,
                Surface::Plane(_) | Surface::Cylinder { .. } | Surface::Extrusion { .. }
            );
        let points: [P3; 4] = if flat {
            let middle = Self::between(a, b, 0.5);
            [a, b, c, d].map(|corner| {
                let mut at = corner.at;
                if let Some(free) = corner.pole {
                    at[free] = middle[free];
                }
                [at[0] * self.scale[0], at[1] * self.scale[1], 0.0]
            })
        } else {
            [a, b, c, d].map(|corner| self.point(corner.id))
        };
        let [pa, pb, pc, pd] = points;
        let seen = |from: P3| angle(sub(pa, from), sub(pb, from));
        if seen(pc) + seen(pd) <= std::f64::consts::PI + 1e-9 {
            return false;
        }
        if flat {
            return self.round == 0 || matches!(self.surface, Surface::Plane(_)) || {
                let new = self.off(c, d);
                new <= 1.0 || new < 0.9 * self.off(a, b)
            };
        }
        // Not when a triangle would lie over another in space, nor when it
        // takes the side away from the surface.
        if !(self.upright([c, a, d]) && self.upright([d, b, c])) {
            return false;
        }
        let new = self.off(c, d);
        new <= 1.0 || new < 0.9 * self.off(a, b)
    }

    /// Whether a triangle looks the way the surface does at its middle.
    fn upright(&self, corners: [&Corner; 3]) -> bool {
        let [a, b, c] = corners.map(|corner| self.point(corner.id));
        let mut place = [0.0; 2];
        for (axis, place) in place.iter_mut().enumerate() {
            let own = corners.iter().filter(|corner| corner.pole != Some(axis));
            *place = own.clone().map(|corner| corner.at[axis]).sum::<f64>() / own.count() as f64;
        }
        let (_, by_u, by_v) = at(self.surface, place, self.quarter);
        dot(cross(sub(b, a), sub(c, a)), cross(by_u, by_v)) > 0.0
    }
}

/// The volume under a triangle, as seen from the origin.
pub fn volume(a: P3, b: P3, c: P3) -> f64 {
    dot(a, cross(b, c)) / 6.0
}
