//! Branches drawn as the reference's organic trees are
//! (TreeSupport3D.cpp `organic_draw_branches`): the branch centres are
//! smoothed and pushed clear of the part as balls
//! (`organic_smooth_branches_avoid_collisions`), each stretch of branch
//! between two forks is built as a tube of circles strung along it with a
//! round cap at either end (`extrude_branch`), and the tubes are sliced
//! at the middle of every layer. A branch standing on the part is
//! carried down to it where it rests on nothing, and leaves its foot as
//! a contact for the dense layers above.

use std::f64::consts::PI;

use edge_geom::{Coord, ExPolygon, Point2, unscaled};
use edge_mesh::Mesh;
use rayon::prelude::*;

use super::config::{EPSILON, TreeConfig};
use super::element::Element;
use super::geometry::{
    Polys, area, diff_safe, extent, intersection, remove_small, tiny_area, union,
};
use super::volumes::Volumes;
use crate::{Job, SupportError};

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
/// A point or direction of a branch's mesh, in floats as the reference has
/// them (`Vec3f`): which triangle a point of a slice comes from, and so the
/// corners of the slice, go by their rounding.
type F3 = [f32; 3];

fn floats(a: V3) -> F3 {
    a.map(|x| x as f32)
}
/// Eigen's sum of three, unrolled as `x0 + (x1 + x2)`.
fn square(a: F3) -> f32 {
    a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])
}
/// Eigen's `cross` as the reference is built: the first product of each
/// is fused into the subtraction.
fn cross(a: F3, b: F3) -> F3 {
    [
        a[1].mul_add(b[2], -(a[2] * b[1])),
        a[2].mul_add(b[0], -(a[0] * b[2])),
        a[0].mul_add(b[1], -(a[1] * b[0])),
    ]
}
fn normalized(a: V3) -> V3 {
    let n = (a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])).sqrt();
    if n > 0.0 { a.map(|x| x / n) } else { a }
}
fn unit(a: F3) -> F3 {
    let n = square(a).sqrt();
    if n > 0.0 { a.map(|x| x / n) } else { a }
}

/// Heights of the layers, in mm: the top of each and the bottom of the
/// first (`layer_z`).
struct Heights {
    /// The tops of the layers that are not of the part's layer height: the
    /// first layer, or all those under a part on a raft.
    under: Vec<f64>,
    /// The height of all the layers over them.
    layer: f64,
}

impl Heights {
    /// The last of the layers `under`, and its top.
    fn last(&self) -> (usize, f64) {
        let last = self.under.len() - 1;
        (last, self.under[last])
    }
    fn top(&self, layer: usize) -> f64 {
        let (last, top) = self.last();
        match self.under.get(layer) {
            Some(top) => *top,
            None => top + (layer - last) as f64 * self.layer,
        }
    }
    fn bottom(&self, layer: usize) -> f64 {
        if layer == 0 { 0.0 } else { self.top(layer - 1) }
    }
    /// From the top of layer `from` up to that of `to`.
    fn between(&self, from: usize, to: usize) -> f64 {
        let (last, _) = self.last();
        if from >= last && to >= last {
            (to as f64 - from as f64) * self.layer
        } else {
            self.top(to) - self.top(from)
        }
    }
    /// `layer_idx_ceil` and `layer_idx_floor`.
    fn ceil(&self, z: f64) -> usize {
        let (last, top) = self.last();
        if z <= top {
            return self.under.partition_point(|under| *under < z);
        }
        last + ((z - top) / self.layer).ceil() as usize
    }
    fn floor(&self, z: f64) -> usize {
        let (last, top) = self.last();
        if z < top {
            let over = self.under.partition_point(|under| *under <= z);
            return over.saturating_sub(1);
        }
        last + ((z - top) / self.layer).floor() as usize
    }
}

/// The outline of the part on one layer as segments, binned on a grid so
/// that the nearest segment to a point within some distance is found
/// quickly (the reference keeps a tree of them per layer).
struct Lines {
    segments: Vec<([f64; 2], [f64; 2])>,
    cell: f64,
    origin: [f64; 2],
    columns: usize,
    rows: usize,
    bins: Vec<Vec<u32>>,
}

impl Lines {
    fn new(regions: &[ExPolygon]) -> Self {
        let mut segments = Vec::new();
        for ring in regions.iter().flat_map(ExPolygon::rings) {
            let points = &ring.points;
            for index in 0..points.len() {
                let (a, b) = (points[index], points[(index + 1) % points.len()]);
                segments.push((
                    [unscaled(a.x), unscaled(a.y)],
                    [unscaled(b.x), unscaled(b.y)],
                ));
            }
        }
        let cell = 1.0;
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (a, b) in &segments {
            for p in [a, b] {
                (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
            }
        }
        if segments.is_empty() {
            return Self {
                segments,
                cell,
                origin: [0.0, 0.0],
                columns: 0,
                rows: 0,
                bins: Vec::new(),
            };
        }
        let columns = ((x1 - x0) / cell) as usize + 1;
        let rows = ((y1 - y0) / cell) as usize + 1;
        let mut bins = vec![Vec::new(); columns * rows];
        for (index, (a, b)) in segments.iter().enumerate() {
            let cx0 = ((a[0].min(b[0]) - x0) / cell) as usize;
            let cx1 = ((a[0].max(b[0]) - x0) / cell) as usize;
            let cy0 = ((a[1].min(b[1]) - y0) / cell) as usize;
            let cy1 = ((a[1].max(b[1]) - y0) / cell) as usize;
            for cy in cy0..=cy1.min(rows - 1) {
                for cx in cx0..=cx1.min(columns - 1) {
                    bins[cy * columns + cx].push(index as u32);
                }
            }
        }
        Self {
            segments,
            cell,
            origin: [x0, y0],
            columns,
            rows,
            bins,
        }
    }

    /// The segments that may come within `reach` of `p`, each once.
    fn candidates(&self, p: [f64; 2], reach: f64) -> Vec<u32> {
        if self.segments.is_empty() {
            return Vec::new();
        }
        let lo_x = ((p[0] - reach - self.origin[0]) / self.cell).floor();
        let hi_x = ((p[0] + reach - self.origin[0]) / self.cell).floor();
        let lo_y = ((p[1] - reach - self.origin[1]) / self.cell).floor();
        let hi_y = ((p[1] + reach - self.origin[1]) / self.cell).floor();
        if hi_x < 0.0 || hi_y < 0.0 || lo_x >= self.columns as f64 || lo_y >= self.rows as f64 {
            return Vec::new();
        }
        let (cx0, cx1) = (
            lo_x.max(0.0) as usize,
            (hi_x as usize).min(self.columns - 1),
        );
        let (cy0, cy1) = (lo_y.max(0.0) as usize, (hi_y as usize).min(self.rows - 1));
        let mut out = Vec::new();
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                out.extend_from_slice(&self.bins[cy * self.columns + cx]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The nearest point to `p` of some of the segments, closer than
    /// `sqrt(limit2)`, with its squared distance.
    fn nearest_among(&self, ids: &[u32], p: [f64; 2], limit2: f64) -> Option<(f64, [f64; 2])> {
        let mut best: Option<(f64, [f64; 2])> = None;
        for &index in ids {
            let (a, b) = self.segments[index as usize];
            let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = vx * vx + vy * vy;
            let t = if l2 > 0.0 {
                (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = [a[0] + t * vx, a[1] + t * vy];
            let (dx, dy) = (t * vx - (p[0] - a[0]), t * vy - (p[1] - a[1]));
            let d2 = dx * dx + dy * dy;
            // Lowest index on ties, as ids are in order.
            if d2 < limit2 && best.is_none_or(|(least, _)| d2 < least) {
                best = Some((d2, q));
            }
        }
        best
    }
}

/// The length of a vector, as the reference takes it (`hypot` can differ in
/// the last bit).
fn length(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// A branch centre as a ball, for smoothing. Its place is held in floats, as
/// in the reference (`Vec3f`): over a hundred rounds the rounding of it moves
/// a branch by microns.
struct Sphere {
    layer: usize,
    index: usize,
    below: Option<usize>,
    parents: Vec<usize>,
    locked: bool,
    radius: f32,
    radius_scaled: Coord,
    position: [f32; 3],
    previous: [f32; 3],
    layer_begin: usize,
    layer_end: usize,
}

/// `organic_smooth_branches_avoid_collisions`: each unlocked centre is
/// pushed out of the part where its ball reaches into it, and drawn
/// towards the average of its neighbours above and below, a little at a
/// time, until nothing reaches into the part.
fn smooth(volumes: &Volumes, config: &TreeConfig, heights: &Heights, layers: &mut [Vec<Element>]) {
    // Every element in one list, layer by layer, with the one below it.
    let mut offsets = vec![0usize];
    for elements in layers.iter() {
        offsets.push(offsets.last().unwrap() + elements.len());
    }
    let mut below_of: Vec<Vec<Option<usize>>> =
        layers.iter().map(|l| vec![None; l.len()]).collect();
    for layer in 0..layers.len().saturating_sub(1) {
        for (index, element) in layers[layer].iter().enumerate() {
            for &parent in &element.parents {
                below_of[layer + 1][parent as usize] = Some(index);
            }
        }
    }
    let mut spheres: Vec<Sphere> = Vec::with_capacity(*offsets.last().unwrap());
    let mut min_z: Vec<f32> = Vec::new();
    // `scaled` and `unscaled` of the reference, in floats.
    const UNIT: f32 = 0.000_001;
    for (layer, elements) in layers.iter().enumerate() {
        for (index, element) in elements.iter().enumerate() {
            let at = element.state.result.unwrap_or_default();
            let below = below_of[layer][index];
            let position = [
                at.x as f32 * UNIT,
                at.y as f32 * UNIT,
                heights.top(layer) as f32,
            ];
            let radius_scaled = element.state.radius(config);
            spheres.push(Sphere {
                layer,
                index,
                below: below.map(|b| offsets[layer - 1] + b),
                parents: element
                    .parents
                    .iter()
                    .map(|p| offsets[layer + 1] + *p as usize)
                    .collect(),
                locked: element.parents.is_empty() || (below.is_none() && layer > 0),
                radius: radius_scaled as f32 * UNIT,
                radius_scaled,
                position,
                previous: position,
                layer_begin: 0,
                layer_end: 0,
            });
            min_z.push(match below {
                Some(b) => min_z[offsets[layer - 1] + b],
                None => position[2],
            });
        }
    }
    let mut max_z = vec![f32::MAX; spheres.len()];
    for id in (0..spheres.len()).rev() {
        if spheres[id].parents.is_empty() {
            max_z[id] = spheres[id].position[2];
        } else {
            for &parent in &spheres[id].parents {
                max_z[id] = max_z[id].min(max_z[parent]);
            }
        }
    }
    let count = layers.len();
    let mut collision_layers: Vec<bool> = vec![false; count];
    for (id, sphere) in spheres.iter_mut().enumerate() {
        let lo = min_z[id].max(sphere.position[2] - sphere.radius);
        let hi = max_z[id].min(sphere.position[2] + sphere.radius);
        sphere.layer_begin = sphere.layer.min(heights.ceil(f64::from(lo)));
        sphere.layer_end = count.min(sphere.layer.max(heights.floor(f64::from(hi))) + 1);
        collision_layers[sphere.layer] = true;
    }
    let lines: Vec<Option<Lines>> = (0..count)
        .into_par_iter()
        .map(|layer| collision_layers[layer].then(|| Lines::new(volumes.collision(0, layer, true))))
        .collect();
    let slow = unscaled(config.max_move_slow);
    const COLLISION_EXTRA_GAP: f64 = 0.1;
    const MAX_NUDGE_COLLISION_AVOIDANCE: f64 = 0.5;
    const MAX_NUDGE_SMOOTHING: f64 = 0.2;
    // Segments near each ball, and where it was when they were gathered.
    #[derive(Default)]
    struct Cache {
        anchor: Option<[f64; 2]>,
        layers: Vec<Vec<u32>>,
    }
    const CACHE_MARGIN: f64 = 1.0;
    let wide = |p: [f32; 3]| [f64::from(p[0]), f64::from(p[1])];
    let narrow = |p: [f64; 2]| [f64::from(p[0] as f32), f64::from(p[1] as f32)];
    let mut caches: Vec<Cache> = spheres.iter().map(|_| Cache::default()).collect();
    let mut active = vec![true; spheres.len()];
    for _ in 0..100 {
        for sphere in &mut spheres {
            sphere.previous = sphere.position;
        }
        let snapshot: Vec<([f64; 2], Coord)> = spheres
            .iter()
            .map(|s| (wide(s.previous), s.radius_scaled))
            .collect();
        let moved: Vec<(Option<[f64; 2]>, bool)> = spheres
            .par_iter()
            .zip(caches.par_iter_mut())
            .zip(active.par_iter())
            .map(|((sphere, cache), active)| {
                if sphere.locked || !active {
                    return (None, false);
                }
                // Keeps a step within reach of the neighbours above and
                // below as they were (Orca's `limit_candidate_to_linked_layers`).
                let limit = |mut candidate: [f64; 2], current: [f64; 2]| {
                    let mut constrain = |anchor: [f64; 2], allowed: f64| {
                        let delta = [candidate[0] - anchor[0], candidate[1] - anchor[1]];
                        let dist = length(delta);
                        let now = length([current[0] - anchor[0], current[1] - anchor[1]]);
                        let allowed = allowed.max(now);
                        if dist > allowed && dist > EPSILON {
                            candidate = [
                                anchor[0] + delta[0] * (allowed / dist),
                                anchor[1] + delta[1] * (allowed / dist),
                            ];
                        }
                    };
                    if let Some(below) = sphere.below {
                        let (p, r) = snapshot[below];
                        constrain(p, unscaled((r - sphere.radius_scaled).max(0)) + slow);
                    }
                    for &parent in &sphere.parents {
                        let (p, r) = snapshot[parent];
                        constrain(p, unscaled((sphere.radius_scaled - r).max(0)) + slow);
                    }
                    candidate
                };
                let mut position = wide(sphere.position);
                let radius = f64::from(sphere.radius);
                let mut depth = f64::MIN;
                let mut hit = [0.0, 0.0];
                // The segments near the ball, gathered again once it has
                // moved far enough that one it now reaches might be missing.
                if cache
                    .anchor
                    .is_none_or(|a| (a[0] - position[0]).hypot(a[1] - position[1]) > CACHE_MARGIN)
                {
                    cache.anchor = Some(position);
                    cache.layers = (sphere.layer_begin..sphere.layer_end)
                        .map(|layer| match lines.get(layer) {
                            Some(Some(lines)) => lines.candidates(position, radius + CACHE_MARGIN),
                            _ => Vec::new(),
                        })
                        .collect();
                }
                for layer in sphere.layer_begin..sphere.layer_end {
                    let dz = heights.between(sphere.layer, layer);
                    let r2 = f64::from(sphere.radius * sphere.radius) - dz * dz;
                    if r2 <= 0.0 {
                        continue;
                    }
                    let Some(Some(lines)) = lines.get(layer) else {
                        continue;
                    };
                    let ids = &cache.layers[layer - sphere.layer_begin];
                    if ids.is_empty() {
                        continue;
                    }
                    if let Some((d2, q)) = lines.nearest_among(ids, position, r2) {
                        let collision_depth = r2.sqrt() - d2.sqrt();
                        if collision_depth > depth {
                            depth = collision_depth;
                            hit = narrow(q);
                        }
                    }
                }
                let mut colliding = false;
                if depth > 0.0 {
                    colliding = depth > EPSILON;
                    let nudge =
                        (depth + COLLISION_EXTRA_GAP).clamp(0.0, MAX_NUDGE_COLLISION_AVOIDANCE);
                    let away = narrow([position[0] - hit[0], position[1] - hit[1]]);
                    let far = length(away);
                    if far > 0.0 {
                        // As the reference (TreeSupport3D.cpp
                        // `organic_smooth_branches_avoid_collisions`):
                        // `nudge_vector * nudge_dist` of a vector already
                        // `nudge_dist` long, so a ball moves the square of
                        // the distance (0.09 mm for 0.3). It looks like a
                        // slip, but it is what settles. Measured 2026-11-12
                        // (colliding balls in the last of the 100 rounds,
                        // and summed movement per round at the end), on
                        // the 3DBenchy and the owner's figurine: moved the
                        // distance itself, 86 and 3389 colliding, the
                        // counts swinging from round to round (80 to 96),
                        // 6.8 and 67.4 mm a round; squared, 162 and 4459,
                        // steady, 3.3 and 13.6 mm; half the distance, in
                        // between (103 and 3720, 4.8 and 32.8 mm). The
                        // single step oscillates rather than settles, and
                        // the support it gives is no clearer of the part
                        // (lines within 0.25 mm of an outer wall: 391 and
                        // 2776 pixels against 434 and 3260 squared; the
                        // reference's own 254 and 5143). The C++ fix to a
                        // single step was closed for the same (EdgeSlicer
                        // PR #985).
                        let candidate = [
                            position[0] + away[0] / far * nudge * nudge,
                            position[1] + away[1] / far * nudge * nudge,
                        ];
                        position = narrow(limit(candidate, position));
                    }
                }
                // Drawn towards its neighbours.
                let (mut avg, mut weight) = ([0.0, 0.0], 0.0);
                for &parent in &sphere.parents {
                    let w = radius;
                    avg[0] += w * snapshot[parent].0[0];
                    avg[1] += w * snapshot[parent].0[1];
                    weight += w;
                }
                if let Some(below) = sphere.below {
                    let w = weight;
                    avg[0] += w * snapshot[below].0[0];
                    avg[1] += w * snapshot[below].0[1];
                    weight += w;
                }
                if weight > 0.0 {
                    let target = [
                        0.5 * position[0] + 0.5 * (avg[0] / weight),
                        0.5 * position[1] + 0.5 * (avg[1] / weight),
                    ];
                    let shift = [target[0] - position[0], target[1] - position[1]];
                    let far = length(shift);
                    let nudge = far.min(MAX_NUDGE_SMOOTHING);
                    if nudge > 0.0 {
                        let candidate = [
                            position[0] + shift[0] * (nudge / far),
                            position[1] + shift[1] * (nudge / far),
                        ];
                        position = narrow(limit(candidate, position));
                    }
                }
                (Some(position), colliding)
            })
            .collect();
        let mut any = false;
        let mut stirred = vec![false; spheres.len()];
        for (id, (sphere, (position, colliding))) in spheres.iter_mut().zip(moved).enumerate() {
            if let Some(p) = position {
                let p = [p[0] as f32, p[1] as f32];
                stirred[id] = p != [sphere.position[0], sphere.position[1]];
                sphere.position[0] = p[0];
                sphere.position[1] = p[1];
            }
            stirred[id] |= colliding;
            any |= colliding;
        }
        // A ball goes on being worked out while it or a neighbour still
        // moves; one whose neighbourhood has come to rest would only be
        // set where it is again. The reference works every ball out every
        // round, to the same positions.
        for (id, sphere) in spheres.iter().enumerate() {
            active[id] = stirred[id]
                || sphere.below.is_some_and(|below| stirred[below])
                || sphere.parents.iter().any(|parent| stirred[*parent]);
        }
        if !any {
            break;
        }
    }
    for sphere in &spheres {
        layers[sphere.layer][sphere.index].state.result = Some(Point2 {
            x: (sphere.position[0] / UNIT) as Coord,
            y: (sphere.position[1] / UNIT) as Coord,
        });
    }
}

/// A stretch of tree from a fork to the next, or to a tip.
struct Branch {
    path: Vec<(usize, usize)>,
    has_root: bool,
    has_tip: bool,
}

/// The branches of every tree (`TreeVisitor::visit_recursive`).
fn trees(layers: &[Vec<Element>]) -> Vec<Vec<Branch>> {
    let mut marked: Vec<Vec<bool>> = layers.iter().map(|l| vec![false; l.len()]).collect();
    let mut trees = Vec::new();
    for layer in 0..layers.len().saturating_sub(1) {
        for index in 0..layers[layer].len() {
            if marked[layer][index] || layers[layer][index].parents.is_empty() {
                continue;
            }
            let mut branches: Vec<Branch> = Vec::new();
            let mut stack = vec![(layer, index)];
            while let Some((l, i)) = stack.pop() {
                marked[l][i] = true;
                let root = branches.is_empty();
                let mut forks = Vec::new();
                for &parent in &layers[l][i].parents {
                    let mut path = vec![(l, i), (l + 1, parent as usize)];
                    let (mut pl, mut pi) = (l + 1, parent as usize);
                    let mut next_fork = None;
                    loop {
                        let element = &layers[pl][pi];
                        if element.parents.len() > 1 {
                            next_fork = Some((pl, pi));
                            break;
                        }
                        marked[pl][pi] = true;
                        if element.parents.is_empty() {
                            break;
                        }
                        pi = element.parents[0] as usize;
                        pl += 1;
                        path.push((pl, pi));
                    }
                    branches.push(Branch {
                        path,
                        has_root: root,
                        has_tip: next_fork.is_none(),
                    });
                    if let Some(fork) = next_fork {
                        forks.push(fork);
                    }
                }
                // Depth first, the forks in order.
                stack.extend(forks.into_iter().rev());
            }
            trees.push(branches);
        }
    }
    trees
}

/// How far from round a circle of a branch may be, in mm.
const EPS: f32 = 0.015;

/// The angle between two corners of a circle of `radius`, within [`EPS`] of
/// round.
fn corner_angle(radius: f32) -> f64 {
    let angle = 2.0 * (1.0 - f64::from(EPS / radius)).clamp(-1.0, 1.0).acos();
    f64::from(angle as f32).max(1e-3)
}

/// Circle of `radius` round `centre` in the plane square to `normal`
/// (`discretize_circle`).
fn discretize_circle(centre: F3, normal: F3, radius: f32, out: &mut Vec<F3>) -> (u32, u32) {
    let steps = ((2.0 * PI / corner_angle(radius)).ceil() as usize).max(3);
    let step = (2.0 * PI / steps as f64) as f32;
    let x = unit(cross(normal, [0.0, -1.0, 0.0]));
    let y = unit(cross(normal, x)).map(|y| y * radius);
    let x = x.map(|x| x * radius);
    let begin = out.len() as u32;
    let mut angle = 0.0f32;
    for _ in 0..steps {
        let (sin, cos) = (angle.sin(), angle.cos());
        out.push([0, 1, 2].map(|i| centre[i] + x[i] * cos + y[i] * sin));
        angle += step;
    }
    (begin, out.len() as u32)
}

fn fan(mesh: &mut Mesh, centre: u32, (begin, end): (u32, u32), flip: bool) {
    let mut u = end - 1;
    for v in begin..end {
        mesh.triangles
            .push(if flip { [centre, u, v] } else { [centre, v, u] });
        u = v;
    }
}

/// `triangulate_strip`: two rings joined zig-zag, the shorter diagonal
/// first.
fn strip(mesh: &mut Mesh, (b1, e1): (u32, u32), (b2, e2): (u32, u32)) {
    let apart = |i: u32, j: u32, m: &Mesh| {
        let (p, q) = (m.vertices[i as usize], m.vertices[j as usize]);
        square([q[0] - p[0], q[1] - p[1], q[2] - p[2]])
    };
    let (mut n1, mut n2) = (e1 - b1, e2 - b2);
    let mut start2 = b2;
    let mut least = f32::MAX;
    for i in b2..e2 {
        let d2 = apart(b1, i, mesh);
        if d2 < least {
            (least, start2) = (d2, i);
        }
    }
    let (mut u, mut v) = (b1, start2);
    while n1 > 0 || n2 > 0 {
        let next = |x: u32, b: u32, e: u32| if x + 1 == e { b } else { x + 1 };
        let take_first = if n1 == 0 {
            false
        } else if n2 == 0 {
            true
        } else {
            let (u2, v2) = (next(u, b1, e1), next(v, b2, e2));
            apart(v, u2, mesh) < apart(u, v2, mesh)
        };
        if take_first {
            let u2 = next(u, b1, e1);
            mesh.triangles.push([u, u2, v]);
            n1 -= 1;
            u = u2;
        } else {
            let v2 = next(v, b2, e2);
            mesh.triangles.push([u, v2, v]);
            n2 -= 1;
            v = v2;
        }
    }
}

/// A branch as a closed tube (`extrude_branch`): a half ball at its lower
/// end (a flat foot on the bed), a circle square to the branch at every
/// centre, and a half ball at its upper end. `path` is the centres, in mm,
/// with the radius at each. Returns the mesh and the heights it spans.
fn extrude_branch(path: &[(V3, f32)], on_bed: bool) -> (Mesh, f64, f64) {
    let mut mesh = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    let mut previous_strip = (0, 0);
    let (mut zmin, mut zmax) = (0.0f32, 0.0f32);
    for ipath in 1..path.len() {
        let (prev, current) = (path[ipath - 1], path[ipath]);
        let (p1, p2) = (prev.0, current.0);
        let v1 = normalized(sub(p2, p1));
        if ipath == 1 {
            let r = prev.1;
            if on_bed {
                // A trunk on the bed gets a flat foot: a rounded one would
                // reach below the bed (Orca).
                let normal = [0.0, 0.0, 1.0];
                let bottom = floats([p1[0], p1[1], 0.0]);
                let centre = mesh.vertices.len() as u32;
                mesh.vertices.push(bottom);
                let ring = discretize_circle(bottom, normal, r, &mut mesh.vertices);
                fan(&mut mesh, centre, ring, false);
                previous_strip = discretize_circle(floats(p1), normal, r, &mut mesh.vertices);
                strip(&mut mesh, ring, previous_strip);
                zmin = 0.0;
            } else {
                let step = corner_angle(r);
                let steps = ((PI / (2.0 * step)).ceil() as usize).max(1);
                let step = (PI / (2.0 * steps as f64)) as f32;
                let centre = mesh.vertices.len() as u32;
                let tip = floats(sub(p1, mul(v1, f64::from(r))));
                mesh.vertices.push(tip);
                zmin = tip[2];
                let along = |angle: f32| mul(mul(v1, f64::from(r)), f64::from(angle.cos()));
                let mut angle = step;
                for i in 1..steps {
                    let ring = discretize_circle(
                        floats(sub(p1, along(angle))),
                        floats(v1),
                        r * angle.sin(),
                        &mut mesh.vertices,
                    );
                    if i == 1 {
                        fan(&mut mesh, centre, ring, false);
                    } else {
                        strip(&mut mesh, previous_strip, ring);
                    }
                    previous_strip = ring;
                    angle += step;
                }
                if steps == 1 {
                    // Too small a ball for rings between its pole and its
                    // middle: a cone to the first ring.
                    previous_strip = (centre, centre);
                }
            }
        }
        if ipath + 1 == path.len() {
            // The upper end.
            let r = current.1;
            let step = corner_angle(r);
            let steps = ((PI / (2.0 * step)).ceil() as usize).max(1);
            let step = (PI / (2.0 * steps as f64)) as f32;
            let along = |angle: f32| mul(mul(v1, f64::from(r)), f64::from(angle.cos()));
            let mut angle = (PI / 2.0) as f32;
            for _ in 0..steps {
                let ring = discretize_circle(
                    floats(add(p2, along(angle))),
                    floats(v1),
                    r * angle.sin(),
                    &mut mesh.vertices,
                );
                connect(&mut mesh, previous_strip, ring);
                previous_strip = ring;
                angle -= step;
            }
            let centre = mesh.vertices.len() as u32;
            let top = floats(add(p2, mul(v1, f64::from(r))));
            mesh.vertices.push(top);
            zmax = top[2];
            fan(&mut mesh, centre, previous_strip, true);
        } else {
            let p3 = path[ipath + 1].0;
            let v2 = normalized(sub(p3, p2));
            let normal = floats(normalized(add(v1, v2)));
            let ring = discretize_circle(floats(p2), normal, current.1, &mut mesh.vertices);
            connect(&mut mesh, previous_strip, ring);
            previous_strip = ring;
        }
    }
    (mesh, f64::from(zmin), f64::from(zmax))
}

/// A strip, or a fan when the first "ring" is a single pole.
fn connect(mesh: &mut Mesh, from: (u32, u32), to: (u32, u32)) {
    if from.0 == from.1 {
        fan(mesh, from.0, to, false);
    } else {
        strip(mesh, from, to);
    }
}

/// The support's body on each layer, and the places it stands on the part.
pub(crate) struct Drawn {
    pub base: Vec<Polys>,
    pub bottom_contacts: Vec<Polys>,
    /// Tops of branches that are dense layers, each with its layer and how
    /// many dense ones are over it.
    pub roofs: Vec<(Polys, usize, usize)>,
}

/// One branch: its first layer, its body on each layer from there, where it
/// stands on the part, and the dense layers at its top.
struct DrawnBranch {
    first: usize,
    slices: Vec<Polys>,
    foot: Polys,
    roofs: Vec<(Polys, usize, usize)>,
}

/// Cuts a branch's closed tube at each plane (`slice_mesh`): every
/// triangle the plane crosses gives a segment from the edge it enters by
/// to the edge it leaves by, solid on the left, and segments chain into
/// loops by the edges they share. Where the plane crosses the diagonal of a
/// flat side, as on a branch that runs straight, is no corner of the loop
/// (TriangleMeshSlicer.cpp `coplanar_edges`): how notches between branches
/// are filled goes by the corners beside them. Every loop is solid, one that
/// runs the other way too (`SlicingMode::Positive`): where a branch leans its
/// circles reach through one another. A lean version of
/// `edge_slice::slice` for these small meshes, which have no flat faces at
/// a plane.
///
/// The loops are left as they are, not united: they are cut clear of the part
/// that way.
fn slice_tube(mesh: &Mesh, planes: &[f64]) -> Vec<Polys> {
    let vertex = |i: u32| {
        let p = mesh.vertices[i as usize];
        [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
    };
    // Whole units across in floats, as `transform_mesh_vertices_for_slicing`
    // leaves them, and a point between two of them as `slice_facet` puts it.
    let scaled_up = |i: u32| {
        let p = mesh.vertices[i as usize];
        [p[0] * 1_000_000.0f32, p[1] * 1_000_000.0f32, p[2]].map(f64::from)
    };
    let crossing = |a: u32, b: u32, z: f64| {
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        let (pl, ph) = (scaled_up(low), scaled_up(high));
        let t = (z - ph[2]) / (pl[2] - ph[2]);
        let at = |c: usize| (ph[c] + (pl[c] - ph[c]) * t + 0.5).floor() as Coord;
        (
            u64::from(low) << 32 | u64::from(high),
            Point2 { x: at(0), y: at(1) },
        )
    };
    // Triangles by the planes they cross.
    let mut by_plane: Vec<Vec<u32>> = vec![Vec::new(); planes.len()];
    for (index, ids) in mesh.triangles.iter().enumerate() {
        let zs = ids.map(|v| vertex(v)[2]);
        let (lo, hi) = (zs[0].min(zs[1]).min(zs[2]), zs[0].max(zs[1]).max(zs[2]));
        let first = planes.partition_point(|&p| p <= lo);
        let end = planes.partition_point(|&p| p <= hi);
        for plane in &mut by_plane[first..end] {
            plane.push(index as u32);
        }
    }
    let mut out = Vec::with_capacity(planes.len());
    let mut next: rustc_hash::FxHashMap<u64, usize> = Default::default();
    for (plane, triangles) in by_plane.iter().enumerate() {
        let z = planes[plane];
        next.clear();
        // From edge, to edge, point at the from edge, triangle.
        let mut segments: Vec<(u64, u64, Point2, u32)> = Vec::with_capacity(triangles.len());
        // Whether the edge between two segments' triangles is in a flat side.
        let flat = |edge: u64, one: u32, two: u32| {
            let side = |triangle: u32| {
                let ids = mesh.triangles[triangle as usize];
                let off = (ids.into_iter())
                    .find(|&id| u64::from(id) != edge >> 32 && u64::from(id) != edge & 0xffff_ffff)
                    .unwrap_or(ids[0]);
                (ids.map(vertex), vertex(off))
            };
            edge_slice::one_face(side(one), side(two))
        };
        for &triangle in triangles {
            let ids = mesh.triangles[triangle as usize];
            let above = ids.map(|v| vertex(v)[2] >= z);
            let lone = if above[0] == above[1] {
                2
            } else if above[0] == above[2] {
                1
            } else {
                0
            };
            let (after, before) = ((lone + 1) % 3, (lone + 2) % 3);
            let leaving = crossing(ids[lone], ids[after], z);
            let entering = crossing(ids[before], ids[lone], z);
            let ((from, point), (to, _)) = if above[lone] {
                (leaving, entering)
            } else {
                (entering, leaving)
            };
            segments.push((from, to, point, triangle));
        }
        // By their edges, as `slice_make_lines` sorts them and
        // `its_face_edge_ids_impl` numbers those: which corner a loop begins
        // at goes by it, and by that how the loops are united.
        segments.sort_unstable_by_key(|&(from, to, ..)| (from, to));
        for (index, segment) in segments.iter().enumerate() {
            next.insert(segment.0, index);
        }
        let mut used = vec![false; segments.len()];
        let mut loops = Polys::new();
        for start in 0..segments.len() {
            if used[start] {
                continue;
            }
            let mut points = vec![segments[start].2];
            let mut at = start;
            loop {
                used[at] = true;
                let to = segments[at].1;
                let Some(&following) = next.get(&to) else {
                    break;
                };
                let corner = !flat(to, segments[at].3, segments[following].3);
                if used[following] {
                    // Round once: whether it began at a corner is known now.
                    if following == start && !corner {
                        points.remove(0);
                    }
                    break;
                }
                if corner {
                    points.push(segments[following].2);
                }
                at = following;
            }
            if points.len() >= 3 {
                let mut outline = edge_geom::Polygon { points };
                if outline.signed_area_mm2() < 0.0 {
                    outline.points.reverse();
                }
                loops.push(ExPolygon {
                    contour: outline,
                    holes: Vec::new(),
                });
            }
        }
        out.push(loops);
    }
    out
}

/// Whether a box lies wholly inside a convex outline (and so needs no
/// clipping to it); `false` for an outline that is not convex.
fn inside_convex(outline: &ExPolygon, [x0, y0, x1, y1]: [Coord; 4]) -> bool {
    let points = &outline.contour.points;
    if points.len() < 3 || !outline.holes.is_empty() {
        return false;
    }
    let cross = |a: Point2, b: Point2, p: Point2| {
        i128::from(b.x - a.x) * i128::from(p.y - a.y)
            - i128::from(b.y - a.y) * i128::from(p.x - a.x)
    };
    let n = points.len();
    let sign = (0..n)
        .map(|i| cross(points[i], points[(i + 1) % n], points[(i + 2) % n]).signum())
        .find(|s| *s != 0)
        .unwrap_or(0);
    if sign == 0 {
        return false;
    }
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Point2 { x, y });
    (0..n).all(|i| {
        let (a, b) = (points[i], points[(i + 1) % n]);
        cross(a, b, points[(i + 2) % n]).signum() * sign >= 0
            && corners.iter().all(|c| cross(a, b, *c).signum() * sign > 0)
    })
}

/// Draws every branch (`organic_draw_branches`).
pub(crate) fn draw(
    job: &Job<'_>,
    volumes: &Volumes,
    config: &TreeConfig,
    layers: &mut [Vec<Element>],
) -> Result<Drawn, SupportError> {
    let heights = Heights {
        under: match job.raft {
            Some(raft) => raft.tops(),
            None => vec![job.first_layer_height],
        },
        layer: job.layer_height,
    };
    smooth(volumes, config, &heights, layers);
    let layers: &[Vec<Element>] = layers;
    let trees = trees(layers);
    let tiny = tiny_area();
    let bed = job.bed.as_ref();
    // Each layer's collision as islands with their extents, so that a
    // branch's slice is cut only by what is near it.
    let top_layer = trees
        .iter()
        .flatten()
        .map(|branch| branch.path[branch.path.len() - 1].0 + 1)
        .max()
        .unwrap_or(0)
        + (config.branch_radius / config.layer_height.max(1)) as usize * 4
        + 8;
    let near_index: Vec<Vec<([Coord; 4], &ExPolygon)>> = (0..top_layer)
        .into_par_iter()
        .map(|l| {
            volumes
                .collision(0, l, true)
                .iter()
                .filter_map(|region| extent(std::slice::from_ref(region)).map(|e| (e, region)))
                .collect()
        })
        .collect();
    let cut_clear = |polys: Polys, l: usize| -> Result<Polys, SupportError> {
        let Some([x0, y0, x1, y1]) = extent(&polys) else {
            return Ok(polys);
        };
        let m = 4 * super::geometry::SAFETY;
        let near: Polys = match near_index.get(l) {
            Some(index) => index
                .iter()
                .filter(|([a, b, c, d], _)| {
                    *a <= x1 + m && *c >= x0 - m && *b <= y1 + m && *d >= y0 - m
                })
                .map(|(_, region)| (*region).clone())
                .collect(),
            None => volumes.collision(0, l, true).to_vec(),
        };
        let mut polys = if near.is_empty() {
            union(&polys)?
        } else {
            diff_safe(&polys, &near)?
        };
        if let Some(bed) = bed
            && !inside_convex(bed, [x0, y0, x1, y1])
        {
            polys = intersection(&polys, std::slice::from_ref(bed))?;
        }
        Ok(polys)
    };
    // Every branch on its own, in parallel; the reference goes tree by
    // tree, which leaves a few large trees to a few threads.
    let all: Vec<&Branch> = trees.iter().flatten().collect();
    let tree_of = (trees.iter().enumerate())
        .flat_map(|(tree, branches)| std::iter::repeat_n(tree, branches.len()));
    let drawn_branches: Vec<Option<DrawnBranch>> = all
        .par_iter()
        .map(|branch| -> Result<Option<DrawnBranch>, SupportError> {
            {
                let (front, back) = (branch.path[0].0, branch.path[branch.path.len() - 1].0);
                let path: Vec<(V3, f32)> = (branch.path.iter())
                    .map(|&(l, i)| {
                        let state = &layers[l][i].state;
                        let at = state.result.unwrap_or_default();
                        let units = |c: Coord| c as f64 * 0.000_001;
                        (
                            [units(at.x), units(at.y), heights.top(l)],
                            state.radius(config) as f32 * 0.000_001,
                        )
                    })
                    .collect();
                let (mesh, zmin, zmax) = extrude_branch(&path, branch.has_root && front == 0);
                let mut layer_begin = if branch.has_root {
                    front
                } else {
                    front.min(heights.ceil(zmin))
                };
                let layer_end = if branch.has_tip {
                    back
                } else {
                    back.max(heights.floor(zmax))
                } + 1;
                let planes: Vec<f64> = (layer_begin..layer_end)
                    .map(|l| f64::from((0.5 * (heights.bottom(l) + heights.top(l))) as f32))
                    .collect();
                let cut = slice_tube(&mesh, &planes);
                let mut slices: Vec<Polys> = Vec::with_capacity(cut.len());
                for (i, polys) in cut.into_iter().enumerate() {
                    let mut polys = cut_clear(polys, layer_begin + i)?;
                    remove_small(&mut polys, tiny);
                    slices.push(polys);
                }
                let empty = slices.iter().take_while(|s| s.is_empty()).count();
                if empty >= slices.len() {
                    return Ok(None);
                }
                slices.drain(..empty);
                layer_begin += empty;
                let front_contact = slices[0].clone();
                let mut bottom_contacts: Vec<Polys> = Vec::new();
                if branch.has_root {
                    let root = &layers[branch.path[0].0][branch.path[0].1];
                    if root.state.to_model_gracious {
                        if config.floor_layers > 0 {
                            let mut contacts = if config.rests_on_model
                                && config.z_distance_bottom_layers > 0
                                && layer_begin > 0
                            {
                                front_contact.clone()
                            } else {
                                intersection(&front_contact, volumes.placeable(0, layer_begin))?
                            };
                            remove_small(&mut contacts, tiny);
                            if contacts.is_empty() && config.rests_on_model && layer_begin > 0 {
                                contacts = front_contact.clone();
                            }
                            if !contacts.is_empty() {
                                bottom_contacts.push(contacts);
                            }
                        }
                    } else if layer_begin > 0 {
                        // Resting on the part where there is no flat top:
                        // carried on down until it meets the part, or less
                        // of it is left than is worth it.
                        let bottom_radius = root.state.radius(config);
                        let propagate = (5 * bottom_radius / config.layer_height) as usize;
                        let bottommost = if root.state.verylost {
                            0
                        } else {
                            layer_begin.saturating_sub(propagate)
                        };
                        let min_area = PI * (config.branch_radius as f64).powi(2);
                        let stop = (0.2 * PI * (bottom_radius as f64).powi(2)).max(0.5 * min_area);
                        let mut extra: Vec<Polys> = Vec::new();
                        let mut rest: Polys = Vec::new();
                        let mut l = layer_begin;
                        while l > bottommost {
                            l -= 1;
                            // Each layer is cut by its own layer's
                            // collision, which takes in the part on the
                            // `z_distance_bottom_layers` under it, so no
                            // layer comes nearer the part than the bottom
                            // gap; and the foot this leaves is printed
                            // (`finish` in mod.rs), so none is further
                            // either. The reference does the same since
                            // EdgeSlicer #1003 and #1431: it puts the
                            // seed of the dense layers one layer under
                            // the foot.
                            let collision = volumes.collision(0, l, false);
                            rest = diff_safe(
                                if rest.is_empty() {
                                    &front_contact
                                } else {
                                    &rest
                                },
                                collision,
                            )?;
                            remove_small(&mut rest, tiny);
                            if area(&rest) < stop {
                                break;
                            }
                            extra.push(rest.clone());
                        }
                        if config.floor_layers > 0 {
                            let source = extra.last().unwrap_or(&front_contact);
                            let mut contacts =
                                if config.rests_on_model && config.z_distance_bottom_layers > 0 {
                                    match (extra.last(), bed) {
                                        (Some(last), Some(bed)) => {
                                            intersection(last, std::slice::from_ref(bed))?
                                        }
                                        _ => source.clone(),
                                    }
                                } else {
                                    intersection(source, volumes.placeable(0, layer_begin))?
                                };
                            remove_small(&mut contacts, tiny);
                            if !contacts.is_empty() {
                                bottom_contacts.push(contacts);
                            }
                            if bottom_contacts.is_empty() && config.rests_on_model {
                                bottom_contacts.push(front_contact.clone());
                            }
                        }
                        layer_begin -= extra.len();
                        let mut moved: Vec<Polys> = extra.into_iter().rev().collect();
                        moved.extend(slices);
                        slices = moved;
                    }
                    if config.rests_on_model
                        && branch.path[0].0 > 0
                        && config.floor_layers > 0
                        && config.z_distance_bottom_layers > 0
                        && bottom_contacts.is_empty()
                        && !front_contact.is_empty()
                    {
                        bottom_contacts.push(front_contact.clone());
                    }
                }
                // A tip as wide as the smallest roof is to have all its
                // dense layers. Those the tip itself had no room for,
                // beside the part, are its branch's topmost ones
                // (`recover_pending_branch_roofs`).
                let mut roofs = Vec::new();
                for &(layer, index) in branch.path.iter().rev() {
                    let state = &layers[layer][index].state;
                    if state.roofs_to_come == 0 {
                        break;
                    }
                    if state.roofs_above <= config.roof_layers
                        && let Some(slice) =
                            (layer.checked_sub(layer_begin)).and_then(|at| slices.get_mut(at))
                        && !slice.is_empty()
                    {
                        roofs.push((std::mem::take(slice), layer, state.roofs_above));
                    }
                }
                while slices.last().is_some_and(Vec::is_empty) {
                    slices.pop();
                }
                let foot = if slices.is_empty() {
                    Polys::new()
                } else {
                    bottom_contacts.into_iter().next().unwrap_or_default()
                };
                Ok(Some(DrawnBranch {
                    first: layer_begin,
                    slices,
                    foot,
                    roofs,
                }))
            }
        })
        .collect::<Result<_, _>>()?;
    let count = drawn_branches
        .iter()
        .flatten()
        .map(|branch| branch.first + branch.slices.len())
        .max()
        .unwrap_or(0);
    // What each tree has on a layer is united, and then the trees: where
    // outlines cross, the corners go by what they were united with.
    type ByTree = Vec<(usize, Vec<Polys>)>;
    let add = |to: &mut ByTree, tree: usize, polys: Polys| match to.last_mut() {
        Some((last, all)) if *last == tree => all.push(polys),
        _ => to.push((tree, vec![polys])),
    };
    let mut base: Vec<ByTree> = vec![Vec::new(); count];
    let mut bottom_contacts: Vec<ByTree> = vec![Vec::new(); count];
    let mut roofs = Vec::new();
    for (tree, branch) in tree_of.zip(drawn_branches) {
        let Some(branch) = branch else {
            continue;
        };
        if !branch.foot.is_empty() {
            add(&mut bottom_contacts[branch.first], tree, branch.foot);
        }
        for (j, polys) in branch.slices.into_iter().enumerate() {
            if !polys.is_empty() {
                add(&mut base[branch.first + j], tree, polys);
            }
        }
        roofs.extend(branch.roofs);
    }
    let united = |mut parts: Vec<Polys>| match parts.len() {
        0 | 1 => Ok(parts.pop().unwrap_or_default()),
        _ => union(&parts.concat()),
    };
    let united_by_tree = |layer: ByTree| -> Result<Polys, SupportError> {
        united(
            (layer.into_iter())
                .map(|(_, branches)| united(branches))
                .collect::<Result<_, _>>()?,
        )
    };
    // The body once more, before the notches in it are filled.
    let base = base
        .into_par_iter()
        .map(|layer| union(&united_by_tree(layer)?))
        .collect::<Result<Vec<_>, _>>()?;
    let bottom_contacts = bottom_contacts
        .into_par_iter()
        .map(united_by_tree)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Drawn {
        base,
        bottom_contacts,
        roofs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_are_found_over_and_in_a_raft() {
        let plain = Heights {
            under: vec![0.25],
            layer: 0.2,
        };
        assert_eq!((plain.ceil(0.1), plain.floor(0.1)), (0, 0));
        assert_eq!((plain.ceil(0.5), plain.floor(0.5)), (2, 1));
        assert!((plain.top(3) - 0.85).abs() < 1e-9);
        assert!((plain.between(1, 3) - 0.4).abs() < 1e-9);
        // Three layers of raft, a gap layer, and the part from 1.05.
        let raft = Heights {
            under: vec![0.25, 0.55, 0.85, 1.05],
            layer: 0.2,
        };
        assert!((raft.bottom(4) - 1.05).abs() < 1e-9);
        assert!((raft.top(5) - 1.45).abs() < 1e-9);
        assert_eq!((raft.ceil(0.6), raft.floor(0.6)), (2, 1));
        assert_eq!((raft.ceil(1.1), raft.floor(1.1)), (4, 3));
        assert_eq!((raft.ceil(1.3), raft.floor(1.3)), (5, 4));
        assert!((raft.between(1, 4) - 0.7).abs() < 1e-9);
    }

    #[test]
    fn a_tube_slices_into_its_circles() {
        let config_heights = Heights {
            under: vec![0.2],
            layer: 0.2,
        };
        // A straight upright tube of radius 1 mm from layer 5 to layer 15.
        let mut mesh = Mesh {
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        let a = discretize_circle([0.0, 0.0, 1.2], [0.0, 0.0, 1.0], 1.0, &mut mesh.vertices);
        let b = discretize_circle([0.0, 0.0, 3.2], [0.0, 0.0, 1.0], 1.0, &mut mesh.vertices);
        let c0 = mesh.vertices.len() as u32;
        mesh.vertices.push([0.0, 0.0, 0.2]);
        fan(&mut mesh, c0, a, false);
        strip(&mut mesh, a, b);
        let c1 = mesh.vertices.len() as u32;
        mesh.vertices.push([0.0, 0.0, 4.2]);
        fan(&mut mesh, c1, b, true);
        let planes: Vec<f64> = (8..12)
            .map(|l| 0.5 * (config_heights.bottom(l) + config_heights.top(l)))
            .collect();
        for (polys, theirs) in slice_tube(&mesh, &planes)
            .iter()
            .zip(edge_slice::slice(&mesh, &planes))
        {
            // Its corners are the circle's, not where the plane crosses the
            // diagonals of its sides.
            assert_eq!(polys.len(), 1);
            assert_eq!(polys[0].contour.points.len(), (a.1 - a.0) as usize);
            // The same as the general slicer's.
            let general = edge_clip::union_positive(&theirs.polygons).unwrap();
            let area_general: f64 = general.iter().map(ExPolygon::area_mm2).sum();
            // A full circle, wound the right way.
            let area_mm2: f64 = polys.iter().map(ExPolygon::area_mm2).sum();
            // Within 0.015 mm of round, so a little short of pi.
            assert!((area_mm2 - PI).abs() < 0.1, "{area_mm2}");
            assert!(
                (area_mm2 - area_general).abs() < 1e-4,
                "{area_mm2} {area_general}"
            );
        }
    }

    #[test]
    fn a_leaning_branch_leaves_no_slit_in_its_foot() {
        let mut mesh = Mesh {
            vertices: vec![[0.0; 3]],
            triangles: Vec::new(),
        };
        // A foot of 2 mm on the bed, and the circle over it, square to a
        // branch that goes 0.5 mm aside for 0.2 up: its low side reaches
        // through the foot.
        let up = [0.0, 0.0, 1.0];
        let along = normalized([0.5, 0.0, 0.2]);
        let mut ring = |at: F3, normal: F3| discretize_circle(at, normal, 2.0, &mut mesh.vertices);
        let foot = ring([0.0; 3], up);
        let over = ring([0.0, 0.0, 0.2], up);
        let next = ring([0.5, 0.0, 0.4], floats(along));
        let end = mesh.vertices.len() as u32;
        mesh.vertices
            .push(add([0.5, 0.0, 0.4], mul(along, 2.0)).map(|v| v as f32));
        fan(&mut mesh, 0, foot, false);
        strip(&mut mesh, foot, over);
        strip(&mut mesh, over, next);
        fan(&mut mesh, end, next, true);
        let cut = union(&slice_tube(&mesh, &[0.1]).remove(0)).unwrap();
        assert_eq!(cut.len(), 1);
        assert_eq!(cut[0].holes.len(), 0);
        // The whole foot is there, and what reaches out of it.
        let circle = edge_geom::Polygon {
            points: (mesh.vertices[foot.0 as usize..foot.1 as usize].iter())
                .map(|p| Point2::from_mm(f64::from(p[0]), f64::from(p[1])))
                .collect(),
        };
        let circle = edge_clip::union([&circle]).unwrap();
        let missing = edge_clip::difference(&circle, &cut).unwrap();
        let missing: f64 = missing.iter().map(ExPolygon::area_mm2).sum();
        assert!(missing < 1e-4, "{missing}");
    }

    /// A tree of a cone's support on the U1, three layers high, as the
    /// reference's slicer cuts it through its first and second layer: every
    /// corner where it is there, to the unit, and from the same one on.
    #[test]
    fn a_short_tree_has_the_corners_of_the_references() {
        let path = [
            (
                [9.972_529_999_999_999, -16.848_357_999_999_998, 0.25],
                3.695_323_f32,
            ),
            ([9.972_403, -16.848_741_999_999_998, 0.45], 3.526_866),
            ([9.972_021_999_999_999, -16.849_866, 0.65], 3.358_408),
        ];
        let (mesh, _, _) = extrude_branch(&path, true);
        let cut = slice_tube(&mesh, &[0.125, 0.35]);
        let corners = |polys: &Polys| -> Vec<(i64, i64)> {
            assert_eq!((polys.len(), polys[0].holes.len()), (1, 0));
            (polys[0].contour.points.iter())
                .map(|p| (p.x, p.y))
                .collect()
        };
        assert_eq!(
            corners(&cut[0]),
            [
                (13667853, -16848358),
                (13608468, -16188532),
                (13432220, -15549914),
                (13144775, -14953030),
                (12755373, -14417062),
                (12276526, -13959238),
                (11723628, -13594274),
                (11114449, -13333898),
                (10468566, -13186479),
                (9806741, -13156755),
                (9150245, -13245685),
                (8520177, -13450405),
                (7936789, -13764339),
                (7418832, -14177397),
                (6982952, -14676302),
                (6643160, -15245017),
                (6410377, -15865266),
                (6292084, -16517113),
                (6292084, -17179606),
                (6410377, -17831452),
                (6643160, -18451700),
                (6982952, -19020416),
                (7418832, -19519320),
                (7936789, -19932376),
                (8520177, -20246312),
                (9150245, -20451032),
                (9806742, -20539960),
                (10468568, -20510236),
                (11114450, -20362818),
                (11723630, -20102442),
                (12276529, -19737476),
                (12755375, -19279652),
                (13144777, -18743682),
                (13432222, -18146800),
                (13608469, -17508180),
            ]
        );
        assert_eq!(
            corners(&cut[1]),
            [
                (13585406, -16848546),
                (13558913, -16543999),
                (13528246, -16203266),
                (13448509, -15911304),
                (13356645, -15578441),
                (13227063, -15307782),
                (13076064, -14994232),
                (12901327, -14752798),
                (12695501, -14469501),
                (12442396, -14227508),
                (12227192, -14021206),
                (11933642, -13827436),
                (11686229, -13663837),
                (11361938, -13525228),
                (11090059, -13408943),
                (10745949, -13330402),
                (10457920, -13264757),
                (10105682, -13248937),
                (9810220, -13235925),
                (9461820, -13283120),
                (9167861, -13323358),
                (8835043, -13431497),
                (8551567, -13524198),
                (8245368, -13688970),
                (7981203, -13831921),
                (7711513, -14046992),
                (7475135, -14236551),
                (7250320, -14493873),
                (7049629, -14724989),
                (6876245, -15015183),
                (6718329, -15281444),
                (6600937, -15594233),
                (6491823, -15887958),
                (6432908, -16212604),
                (6377303, -16524984),
                (6377303, -16850726),
                (6378349, -17172032),
                (6435775, -17488475),
                (6494826, -17808324),
                (6606460, -18105770),
                (6722897, -18413466),
                (6884035, -18683165),
                (7055167, -18968100),
                (7259886, -19202419),
                (7480927, -19454504),
                (7722337, -19647022),
                (7986506, -19857161),
                (8256978, -20002709),
                (8555710, -20163231),
                (8847056, -20257894),
                (9170334, -20362947),
                (9473953, -20404075),
                (9810735, -20449926),
                (10117725, -20436138),
                (10456444, -20421362),
                (10757718, -20352598),
                (11086810, -20278122),
                (11392392, -20148360),
                (11681648, -20024726),
                (11956352, -19844482),
                (12221878, -19669210),
                (12457321, -19445484),
                (12690132, -19222894),
                (12879557, -18963958),
                (13071318, -18700019),
                (13209735, -18415046),
                (13353113, -18117320),
                (13437355, -17816003),
                (13526365, -17493479),
                (13555064, -17185683),
            ]
        );
    }
}
