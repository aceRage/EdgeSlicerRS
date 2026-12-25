//! "Spread": paint that grows over the surface from where the pointer was
//! pressed, for as long as it is held, and stops at an edge sharper than a
//! limit. A port of EdgeSlicer's libslic3r/SpreadPaint.cpp, .hpp.
//!
//! The distance is measured over the surface: a front goes over the mesh's
//! corners in order of their distance, each triangle's found by unfolding
//! its neighbour into its plane, and each triangle entered carries the
//! point pressed, unfolded into its own plane, with the part of the side it
//! was entered by that sees it. On what is flat it is exact, however large
//! the triangles are, and it goes round a slot rather than across it. Left
//! out: `DistanceMode::Euclidean`, which only the reference's tests use.

#[cfg(test)]
mod tests;

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

use super::{
    Affine, Clip, Selector, Taking, Topology, V3, add, cross, dot, length, normalize, scale, sub,
};

/// What a spread is started with (`SpreadParams`).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Where it starts, in the mesh's coordinates, and on which triangle.
    pub hit: V3,
    pub facet: usize,
    /// The map from the mesh to the world.
    pub world: Affine,
    pub clip: Option<Clip>,
    pub state: u8,
    /// The sharpest edge it goes over, in degrees; below zero, any.
    pub angle_deg: f32,
    /// The angle is measured against the triangle pressed, not each
    /// against the one before it ("Relative to seed").
    pub from_seed: bool,
    /// Above zero, only what faces down more steeply is painted.
    pub highlight_deg: f32,
    /// Other paint stays, and a triangle painted whole stops the spread
    /// ("Keep existing paint").
    pub keep: bool,
    /// The shortest side cut along the edge of the paint, in millimetres of
    /// the world.
    pub edge_limit: f32,
}

/// A point the paint came from, in a triangle's own plane: the distance to
/// `p` is `|p - from|` for every `p` seen from there through the part `t0`
/// to `t1` of the side the triangle was entered by; `full`, for every `p`.
#[derive(Clone, Copy, Debug)]
struct Source {
    full: bool,
    side: [usize; 2],
    t0: f32,
    t1: f32,
    from: V3,
}

#[derive(Clone, Copy, Debug)]
struct Entered {
    facet: usize,
    source: Option<Source>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A corner's distance is settled.
    Corner(usize),
    /// The paint reaches a triangle from the one beside it.
    Window(usize, usize),
}

/// What happens at a distance: the nearest first, corners before
/// triangles, then in the order they came.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Event {
    key: f32,
    order: (u8, usize),
    what: What,
}

impl Eq for Event {}
impl Ord for Event {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.key.total_cmp(&other.key)).then(self.order.cmp(&other.order))
    }
}
impl PartialOrd for Event {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A spread under way (`SpreadSession`). It is grown on the selector it was
/// started on, which nothing else may change meanwhile.
#[derive(Debug)]
pub struct Spread {
    params: Params,
    topology: Arc<Topology>,
    triangles: Arc<Vec<[u32; 3]>>,
    /// The mesh's corners in the world, without its place there.
    corners: Vec<V3>,
    linear: Affine,
    normal_matrix: [V3; 3],
    /// How much larger the world is, where it is so alike on every axis.
    uniform: Option<f32>,
    cos_limit: Option<f64>,
    highlight_limit: f32,
    distance: Vec<f32>,
    settled: Vec<bool>,
    /// Of each triangle, its place in `entered`.
    slot: Vec<Option<usize>>,
    entered: Vec<Entered>,
    around: HashMap<usize, Vec<usize>>,
    queue: BinaryHeap<Reverse<Event>>,
    windows: usize,
    work: Vec<usize>,
    /// The triangles entered that are not painted whole yet.
    active: Vec<usize>,
    radius: Option<f32>,
    reached: f32,
    /// The triangle pressed may not be painted itself.
    dead: bool,
}

fn norm_sqr(a: V3) -> f32 {
    dot(a, a)
}

fn segment_distance(p: V3, a: V3, b: V3) -> f32 {
    let ab = sub(b, a);
    let len = norm_sqr(ab);
    let t = if len > 0.0 {
        dot(sub(p, a), ab) / len
    } else {
        0.0
    };
    length(sub(add(a, scale(ab, t.clamp(0.0, 1.0))), p))
}

/// Along `ab`, and across it towards `other` in their plane, each of length
/// one, with the length of `ab`; none where the three are in a line
/// (`in_plane_perpendicular`).
fn frame(a: V3, b: V3, other: V3) -> Option<(V3, V3, f32)> {
    let ab = sub(b, a);
    let len = length(ab);
    if len <= 0.0 {
        return None;
    }
    let along = scale(ab, 1.0 / len);
    let out = sub(other, a);
    let across = sub(out, scale(along, dot(out, along)));
    let height = length(across);
    (height > 1e-12 * len.max(1.0)).then(|| (along, scale(across, 1.0 / height), len))
}

/// The point as far from `a` and from `b` as they are from the start, in
/// the plane of the three and away from `c`, with their frame
/// (`unfolded_source`).
fn unfolded(a: V3, da: f32, b: V3, db: f32, c: V3) -> Option<(V3, V3, V3, f32)> {
    let (along, across, len) = frame(a, b, c)?;
    let x = (da * da - db * db + len * len) / (2.0 * len);
    let y2 = da * da - x * x;
    (y2 >= 0.0).then(|| {
        let from = sub(add(a, scale(along, x)), scale(across, y2.sqrt()));
        (from, along, across, len)
    })
}

/// Where on the line of `ab`, measured from `a`, the straight way from
/// `from` to `p` crosses it.
fn crossing(from: V3, p: V3, a: V3, along: V3, across: V3) -> f32 {
    let (fx, fy) = (dot(sub(from, a), along), dot(sub(from, a), across).min(0.0));
    let (px, py) = (dot(sub(p, a), along), dot(sub(p, a), across).max(0.0));
    if py - fy <= 0.0 {
        fx
    } else {
        fx + (px - fx) * (-fy / (py - fy))
    }
}

/// From there to `p`, where the straight way crosses `ab`
/// (`unfolded_edge_distance`).
fn through_side(a: V3, da: f32, b: V3, db: f32, c: V3, p: V3) -> f32 {
    let Some((from, along, across, len)) = unfolded(a, da, b, db, c) else {
        return f32::INFINITY;
    };
    let x = crossing(from, p, a, along, across);
    let slack = 1e-4 * len;
    if x < -slack || x > len + slack {
        return f32::INFINITY;
    }
    length(sub(p, from))
}

impl Spread {
    pub fn new(selector: &Selector, params: Params) -> Spread {
        let mut params = params;
        // What is erased cannot be kept.
        params.keep &= params.state != 0;
        let linear = Affine {
            t: [0.0; 3],
            ..params.world
        };
        let factors = linear.scaling_factors();
        let alike = |a: f64, b: f64| (a - b).abs() < 1e-4;
        let mut spread = Spread {
            topology: selector.topology.clone(),
            triangles: selector.mesh_triangles.clone(),
            corners: (selector.mesh_vertices.iter())
                .map(|&at| linear.apply(at))
                .collect(),
            linear,
            normal_matrix: linear.normal_matrix(),
            uniform: (alike(factors[0], factors[1]) && alike(factors[1], factors[2]))
                .then_some(factors[0] as f32),
            cos_limit: (params.angle_deg >= 0.0)
                .then(|| f64::from(params.angle_deg).to_radians().cos() - 1e-4),
            highlight_limit: -(f64::from(params.highlight_deg).to_radians().cos()) as f32,
            distance: vec![f32::INFINITY; selector.mesh_vertices.len()],
            settled: vec![false; selector.mesh_vertices.len()],
            slot: vec![None; selector.mesh_triangles.len()],
            entered: Vec::new(),
            around: HashMap::new(),
            queue: BinaryHeap::new(),
            windows: 0,
            work: Vec::new(),
            active: Vec::new(),
            radius: None,
            reached: 0.0,
            dead: false,
            params,
        };
        let facet = params.facet;
        spread.dead = facet >= spread.slot.len()
            || !spread.faces_down(facet)
            || (params.keep && painted_otherwise(selector, facet as i32, params.state));
        if !spread.dead {
            let start = Source {
                full: true,
                side: [0; 2],
                t0: 0.0,
                t1: 1.0,
                from: linear.apply(params.hit),
            };
            spread.enter(facet, Some(start));
            spread.drain(selector);
        }
        spread
    }

    /// Grows the paint to `radius` millimetres over the surface. In several
    /// steps it paints just what one step to the last does (`grow_to`).
    pub fn grow(&mut self, selector: &mut Selector, radius: f32) {
        if self.dead || self.radius.is_some_and(|before| radius <= before) || radius.is_nan() {
            return;
        }
        let radius = radius.max(0.0);
        self.radius = Some(radius);
        while let Some(&Reverse(event)) = self.queue.peek() {
            if event.key > radius {
                break;
            }
            self.queue.pop();
            match event.what {
                // One found nearer since.
                What::Corner(at) if self.settled[at] || event.key != self.distance[at] => continue,
                What::Corner(at) => self.settle(at),
                What::Window(to, from) => self.try_enter(selector, to, from),
            }
            self.drain(selector);
        }
        let limit = self.params.edge_limit / self.uniform.filter(|by| *by > 0.0).unwrap_or(1.0);
        let front = Front {
            spread: self,
            radius,
        };
        let Params { state, keep, .. } = self.params;
        let whole = selector.select_each(&self.active, &front, state, limit, keep);
        // The distances only shrink and the radius only grows: what is
        // painted whole is done with.
        let mut whole = whole.into_iter();
        self.active.retain(|_| !whole.next().unwrap_or(false));
    }

    /// Nothing is left it could reach (`exhausted`).
    pub fn done(&self) -> bool {
        self.dead || (self.active.is_empty() && self.queue.is_empty())
    }

    /// The farthest corner reached (`max_reached`).
    pub fn reached(&self) -> f32 {
        self.reached
    }

    fn faces_down(&self, facet: usize) -> bool {
        let normal = self.topology.normals[facet];
        self.params.highlight_deg == 0.0
            || normalize(self.normal_matrix.map(|row| dot(row, normal)))[2] < self.highlight_limit
    }

    fn verts(&self, facet: usize) -> [usize; 3] {
        self.triangles[facet].map(|at| at as usize)
    }

    /// The triangles beside one.
    fn beside(&self, facet: usize) -> impl Iterator<Item = usize> + use<> {
        self.topology.neighbors[facet]
            .into_iter()
            .filter_map(|at| usize::try_from(at).ok())
    }

    fn allowed(&self, selector: &Selector, facet: usize, from: usize) -> bool {
        if selector.facet_clipped(facet, self.params.clip) || !self.faces_down(facet) {
            return false;
        }
        let against = if self.params.from_seed {
            self.params.facet
        } else {
            from
        };
        let normals = &self.topology.normals;
        let turned = f64::from(dot(normals[facet], normals[against]).clamp(0.0, 1.0));
        self.cos_limit.is_none_or(|limit| turned >= limit)
            && !(self.params.keep && painted_otherwise(selector, facet as i32, self.params.state))
    }

    /// Whether `p` is seen from a triangle's source (`source_visible`).
    fn sees(&self, facet: usize, source: &Source, p: V3) -> bool {
        if source.full {
            return true;
        }
        let Some(third) = (self.verts(facet).into_iter()).find(|at| !source.side.contains(at))
        else {
            return false;
        };
        let [a, b] = source.side.map(|at| self.corners[at]);
        frame(a, b, self.corners[third]).is_some_and(|(along, across, len)| {
            let t = crossing(source.from, p, a, along, across) / len;
            t >= source.t0 - 1e-4 && t <= source.t1 + 1e-4
        })
    }

    /// How far a point of the world on a triangle is from the start, over
    /// the surface; endless on a triangle not entered (`field`).
    fn field(&self, facet: usize, p: V3) -> f32 {
        let Some(at) = self.slot.get(facet).copied().flatten() else {
            return f32::INFINITY;
        };
        let mut best = f32::INFINITY;
        if let Some(source) = &self.entered[at].source {
            if self.sees(facet, source, p) {
                best = length(sub(p, source.from));
            }
            if !source.full {
                // By an end of the part of the side it is seen through: a
                // way there is, so never too short.
                let [a, b] = source.side.map(|at| self.corners[at]);
                for t in [source.t0, source.t1] {
                    let end = add(a, scale(sub(b, a), t));
                    best = best.min(length(sub(end, source.from)) + length(sub(p, end)));
                }
            }
        }
        let verts = self.verts(facet);
        for k in 0..3 {
            let [a, b, c] = [verts[k], verts[(k + 1) % 3], verts[(k + 2) % 3]];
            if !self.settled[a] {
                continue;
            }
            let (pa, da) = (self.corners[a], self.distance[a]);
            best = best.min(da + length(sub(p, pa)));
            if self.settled[b] {
                let (pb, db) = (self.corners[b], self.distance[b]);
                best = best.min(through_side(pa, da, pb, db, self.corners[c], p));
            }
        }
        best
    }

    /// No point between `a` and `b` is nearer than this
    /// (`field_lower_bound`).
    fn field_at_least(&self, facet: usize, a: V3, b: V3) -> f32 {
        let Some(at) = self.slot.get(facet).copied().flatten() else {
            return f32::INFINITY;
        };
        let mut best = (self.entered[at].source)
            .map_or(f32::INFINITY, |source| segment_distance(source.from, a, b));
        let verts = self.verts(facet);
        for k in 0..3 {
            let [i, j, third] = [verts[k], verts[(k + 1) % 3], verts[(k + 2) % 3]];
            if !self.settled[i] {
                continue;
            }
            let (pi, di) = (self.corners[i], self.distance[i]);
            best = best.min(di + segment_distance(pi, a, b));
            if self.settled[j] {
                let (pj, dj) = (self.corners[j], self.distance[j]);
                if let Some((from, ..)) = unfolded(pi, di, pj, dj, self.corners[third]) {
                    best = best.min(segment_distance(from, a, b));
                }
            }
        }
        best
    }

    /// A triangle's source carried over the side it shares with `to`: what
    /// of the side it sees, and itself turned into the other's plane
    /// (`propagate`).
    fn carried(&self, from: Entered, to: usize) -> Option<Source> {
        let source = from.source?;
        let (here, there) = (self.verts(from.facet), self.verts(to));
        let k = (0..3)
            .rev()
            .find(|&k| there.contains(&here[k]) && there.contains(&here[(k + 1) % 3]))?;
        let side = [here[k], here[(k + 1) % 3]];
        let beyond = there.into_iter().rfind(|at| !side.contains(at))?;
        let [a, b] = side.map(|at| self.corners[at]);
        let third = self.corners[here[(k + 2) % 3]];
        let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
        if !source.full {
            // What of the side is between the ways through the two ends.
            let [fa, fb] = source.side.map(|at| self.corners[at]);
            let end = |t: f32| sub(add(fa, scale(sub(fb, fa), t)), source.from);
            let (d0, d1) = (end(source.t0), end(source.t1));
            let n = cross(sub(b, a), sub(third, a));
            let turn = dot(n, cross(d0, d1));
            if turn.abs() <= 1e-12 * length(n) * length(d0) * length(d1) {
                return None;
            }
            let sign = if turn > 0.0 { 1.0 } else { -1.0 };
            let (e, m) = (sub(b, a), sub(a, source.from));
            // Each is `at + by * t >= 0`.
            for (at, by) in [
                (sign * dot(n, cross(d0, m)), sign * dot(n, cross(d0, e))),
                (sign * dot(n, cross(m, d1)), sign * dot(n, cross(e, d1))),
            ] {
                if by > 0.0 {
                    t0 = t0.max(-at / by);
                } else if by < 0.0 {
                    t1 = t1.min(-at / by);
                } else if at < 0.0 {
                    t1 = -1.0;
                }
            }
            if t1 - t0 <= 1e-6 {
                return None;
            }
        }
        let (along, across, len) = frame(a, b, third)?;
        let (_, over, _) = frame(a, b, self.corners[beyond])?;
        let x = dot(sub(source.from, a), along);
        let off = dot(sub(source.from, a), across);
        if off < -1e-5 * len {
            return None;
        }
        let t = x / len;
        Some(Source {
            // From a point of the side itself all of the triangle is seen.
            full: off <= 1e-5 * len && t >= t0 && t <= t1,
            side,
            t0,
            t1,
            from: sub(add(a, scale(along, x)), scale(over, off.max(0.0))),
        })
    }

    /// Takes a triangle in (`add_facet`).
    fn enter(&mut self, facet: usize, source: Option<Source>) {
        let entered = Entered { facet, source };
        self.slot[facet] = Some(self.entered.len());
        self.entered.push(entered);
        self.active.push(facet);
        for at in self.verts(facet) {
            self.around.entry(at).or_default().push(facet);
        }
        self.relax(facet);
        for to in self.beside(facet) {
            if self.slot[to].is_some() {
                continue;
            }
            if let Some(next) = self.carried(entered, to) {
                let [a, b] = next.side.map(|at| self.corners[at]);
                let end = |t: f32| add(a, scale(sub(b, a), t));
                let key = segment_distance(next.from, end(next.t0), end(next.t1));
                self.queue.push(Reverse(Event {
                    key,
                    order: (1, self.windows),
                    what: What::Window(to, facet),
                }));
                self.windows += 1;
            }
        }
        self.work.push(facet);
    }

    fn try_enter(&mut self, selector: &Selector, facet: usize, from: usize) {
        if self.slot[facet].is_some() || !self.allowed(selector, facet, from) {
            return;
        }
        let source = (self.slot[from]).and_then(|at| self.carried(self.entered[at], facet));
        self.enter(facet, source);
    }

    /// The distances of a triangle's corners, as they are known now
    /// (`relax_facet`).
    fn relax(&mut self, facet: usize) {
        for at in self.verts(facet) {
            if self.settled[at] {
                continue;
            }
            let key = self.field(facet, self.corners[at]);
            if key < self.distance[at] {
                self.distance[at] = key;
                self.queue.push(Reverse(Event {
                    key,
                    order: (0, at),
                    what: What::Corner(at),
                }));
            }
        }
    }

    fn settle(&mut self, corner: usize) {
        self.settled[corner] = true;
        self.reached = self.reached.max(self.distance[corner]);
        for facet in self.around.get(&corner).cloned().unwrap_or_default() {
            self.relax(facet);
            self.work.push(facet);
        }
    }

    /// Enters what is beside the triangles in `work`, over the sides the
    /// front has reached an end of.
    fn drain(&mut self, selector: &Selector) {
        let mut head = 0;
        while head < self.work.len() {
            let facet = self.work[head];
            head += 1;
            let verts = self.verts(facet);
            for to in self.beside(facet) {
                let there = self.verts(to);
                let reached = |at: &usize| self.settled[*at] && there.contains(at);
                if self.slot[to].is_none() && verts.iter().any(reached) {
                    self.try_enter(selector, to, facet);
                }
            }
        }
        self.work.clear();
    }
}

/// Whether all of a triangle is painted, and nothing of it in `state`
/// (`fully_other_state`).
fn painted_otherwise(selector: &Selector, at: i32, state: u8) -> bool {
    let t = &selector.triangles[at as usize];
    if !t.is_split() {
        return t.state != 0 && t.state != state;
    }
    (t.children[..=usize::from(t.splits)].iter())
        .all(|&child| painted_otherwise(selector, child, state))
}

/// What is within a distance of the start (`GeodesicCursor`).
struct Front<'a> {
    spread: &'a Spread,
    radius: f32,
}

impl Taking for Front<'_> {
    fn corners_inside(&self, source: usize, corners: [V3; 3]) -> usize {
        (corners.iter())
            .filter(|&&at| self.spread.field(source, self.spread.linear.apply(at)) <= self.radius)
            .count()
    }

    fn touches(&self, source: usize, corners: [V3; 3]) -> bool {
        // Where it starts is painted before the distance reaches a corner.
        let Params { facet, hit, .. } = self.spread.params;
        if source == facet && holds(corners, hit) {
            return true;
        }
        let at = corners.map(|corner| self.spread.linear.apply(corner));
        (0..3).any(|k| self.spread.field_at_least(source, at[k], at[(k + 1) % 3]) <= self.radius)
    }

    fn uneven(&self) -> Option<&Affine> {
        self.spread.uniform.is_none().then_some(&self.spread.linear)
    }
}

fn holds([p1, p2, p3]: [V3; 3], p: V3) -> bool {
    let (v0, v1, v2) = (sub(p2, p1), sub(p3, p1), sub(p, p1));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let den = d00 * d11 - d01 * d01;
    if den.abs() <= 0.0 {
        return false;
    }
    let b = (d11 * d20 - d01 * d21) / den;
    let c = (d00 * d21 - d01 * d20) / den;
    b >= -1e-5 && c >= -1e-5 && 1.0 - b - c >= -1e-5
}
