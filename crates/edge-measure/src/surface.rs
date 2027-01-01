//! The faces, edges, circles and corners of a mesh (`MeasuringImpl`), and
//! which of them a point on it is at (`get_feature`).

use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
use std::sync::{Arc, Mutex, PoisonError};

use edge_mesh::split::neighbours;
use edge_mesh::{Mesh, Transform};

use crate::between::onto_edge;
use crate::feature::{Edge, Face, FaceKind, Feature, same_place};
use crate::vec3::{Vec3, add, along, cross, distance, dot, length, scale, square_to, sub, unit};

/// Triangles whose normals differ by less than this are of one flat face.
const SAME_NORMAL: f64 = 0.001;
/// How far a border may be off a circle to count as one, in mm.
const OFF_CIRCLE: f64 = 0.05;
/// A snap to a corner or an edge takes at most this part of the shortest
/// side of the triangle pointed at, so the middle of a face is the face's
/// however small it is on the screen (`snap_facet_fraction`).
const SNAP: f64 = 0.25;

/// What is looked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Corners, edges, circles and flat faces.
    Any,
    /// The triangle itself ("Triangle and triangle assembly").
    Triangle,
    /// The curved patch round it ("Curve and curve assembly"): grown over
    /// edges that turn by less than `step`, while no triangle is turned by
    /// more than `spread` (if any) from the first, in degrees
    /// (`CurvePickParams`).
    Curve { step: f64, spread: Option<f64> },
}

impl Pick {
    /// The reference's: 8 and 20 degrees.
    pub const CURVE: Pick = Pick::Curve {
        step: 8.0,
        spread: Some(20.0),
    };
}

/// The most triangles a curved patch is grown to.
const MOST_IN_PATCH: usize = 200_000;

/// A mesh made ready to be picked on.
pub struct Surface {
    pub(crate) vertices: Vec<Vec3>,
    pub(crate) triangles: Vec<[u32; 3]>,
    pub(crate) normals: Vec<Vec3>,
    pub(crate) next: Vec<[Option<u32>; 3]>,
    /// The flat face each triangle is of.
    face_of: Vec<u32>,
    pub(crate) faces: Vec<Arc<[u32]>>,
    /// What is round the faces looked at so far.
    known: Mutex<HashMap<u32, Arc<Around>>>,
}

/// The edges and circles round a flat face, and the face.
pub(crate) struct Around {
    pub(crate) features: Vec<Feature>,
    face: Face,
}

impl Surface {
    /// `stretch`: what the mesh is stretched by first (`crate::stretch`).
    /// The triangles are the mesh's own.
    pub fn new(mesh: &Mesh, stretch: Option<&Transform>) -> Self {
        let vertices: Vec<Vec3> = (mesh.vertices.iter())
            .map(|v| {
                let at = v.map(f64::from);
                stretch.map_or(at, |stretch| stretch.apply(at))
            })
            .collect();
        let normals: Vec<Vec3> = (mesh.triangles.iter())
            .map(|t| unit(across(t.map(|v| vertices[v as usize]))).unwrap_or([0.0; 3]))
            .collect();
        let next = neighbours(mesh);
        let mut face_of = vec![u32::MAX; normals.len()];
        let mut faces: Vec<Arc<[u32]>> = Vec::new();
        let mut queue = Vec::new();
        for seed in 0..normals.len() {
            if face_of[seed] != u32::MAX {
                continue;
            }
            let id = faces.len() as u32;
            let normal = normals[seed];
            face_of[seed] = id;
            queue.push(seed as u32);
            let mut face = Vec::new();
            while let Some(at) = queue.pop() {
                face.push(at);
                for other in next[at as usize].into_iter().flatten() {
                    let o = other as usize;
                    if face_of[o] == u32::MAX
                        && (0..3).all(|k| (normals[o][k] - normal[k]).abs() < SAME_NORMAL)
                    {
                        face_of[o] = id;
                        queue.push(other);
                    }
                }
            }
            face.sort_unstable();
            faces.push(face.into());
        }
        Self {
            vertices,
            triangles: mesh.triangles.clone(),
            normals,
            next,
            face_of,
            faces,
            known: Mutex::default(),
        }
    }

    pub(crate) fn corners(&self, triangle: u32) -> [Vec3; 3] {
        self.triangles[triangle as usize].map(|v| self.vertices[v as usize])
    }

    /// The feature `at` (a point on `triangle`, in the stretched mesh) is
    /// at, for corners and edges within `snap` mm; none for a triangle that
    /// is not there. It is where the mesh is; `Feature::moved` puts it in
    /// the scene.
    pub fn pick(&self, triangle: u32, at: Vec3, snap: f64, what: Pick) -> Option<Feature> {
        let corners = (triangle as usize) < self.triangles.len();
        let corners = corners.then(|| self.corners(triangle))?;
        match what {
            Pick::Triangle => Some(Feature::Face(Face {
                kind: FaceKind::Triangle,
                normal: unit(across(corners))?,
                centre: scale(add(add(corners[0], corners[1]), corners[2]), 1.0 / 3.0),
                triangles: Arc::new([triangle]),
                edges: Arc::new([]),
            })),
            Pick::Curve { step, spread } => self.patch(triangle, step, spread),
            Pick::Any => {
                let shortest = (0..3)
                    .map(|k| distance(corners[k], corners[(k + 1) % 3]))
                    .fold(f64::INFINITY, f64::min);
                let snap = snap.max(0.0).min(SNAP * shortest);
                let around = self.around(self.face_of[triangle as usize]);
                let features = &around.features;
                let corner = corners
                    .into_iter()
                    .filter(|corner| distance(*corner, at) < snap)
                    .min_by(|a, b| distance(*a, at).total_cmp(&distance(*b, at)));
                // Not a corner in the middle of a side or of a circle: the
                // reference picks those too, though nothing shows there.
                if let Some(corner) = corner
                    && features.iter().any(|feature| {
                        matches!(feature, Feature::Edge(ends, _)
                            if ends.iter().any(|end| same_place(*end, corner)))
                    })
                {
                    return Some(Feature::Point(corner));
                }
                let near = |feature: &Feature| match feature {
                    Feature::Edge(edge, _) => distance(onto_edge(at, *edge), at),
                    Feature::Circle {
                        centre,
                        normal,
                        radius,
                    } => {
                        let to = sub(at, *centre);
                        let up = dot(to, *normal);
                        (length(along(to, *normal, -up)) - radius).hypot(up)
                    }
                    Feature::Point(_) | Feature::Face(_) => f64::INFINITY,
                };
                (features.iter())
                    .map(|feature| (near(feature), feature))
                    .filter(|(off, _)| *off < snap)
                    .min_by(|(a, _), (b, _)| a.total_cmp(b))
                    .map(|(_, feature)| feature.clone())
                    .or_else(|| Some(Feature::Face(around.face.clone())))
            }
        }
    }

    /// `grow_curve_patch` and what is made of it: the mean of its normals
    /// and its middle, by area.
    fn patch(&self, seed: u32, step: f64, spread: Option<f64>) -> Option<Feature> {
        let least = |degrees: f64| degrees.clamp(0.0, 180.0).to_radians().cos();
        let (step, spread) = (least(step), spread.map(least));
        let first = self.normals[seed as usize];
        let mut seen = vec![false; self.triangles.len()];
        seen[seed as usize] = true;
        let (mut stack, mut patch) = (vec![seed], Vec::new());
        while let Some(at) = stack.pop() {
            patch.push(at);
            if patch.len() + stack.len() >= MOST_IN_PATCH {
                continue;
            }
            let normal = self.normals[at as usize];
            for other in self.next[at as usize].into_iter().flatten() {
                let o = other as usize;
                if !seen[o]
                    && dot(self.normals[o], normal) > step
                    && spread.is_none_or(|spread| dot(self.normals[o], first) > spread)
                {
                    seen[o] = true;
                    stack.push(other);
                }
            }
        }
        patch.sort_unstable();
        let (mut normal, mut centre, mut area) = ([0.0; 3], [0.0; 3], 0.0);
        for &t in &patch {
            let corners = self.corners(t);
            let out = across(corners);
            let size = length(out);
            normal = add(normal, out);
            for corner in corners {
                centre = along(centre, corner, size / 3.0);
            }
            area += size;
        }
        (area > 0.0).then(|| {
            Feature::Face(Face {
                kind: FaceKind::Curve,
                // A closed shell's normals cancel out.
                normal: unit(scale(normal, 1.0 / area))
                    .filter(|_| length(normal) > 1e-9 * area)
                    .unwrap_or(first),
                centre: scale(centre, 1.0 / area),
                triangles: patch.into(),
                edges: Arc::new([]),
            })
        })
    }

    /// The edges and circles round a flat face, and the face itself
    /// (`extract_features`).
    pub(crate) fn around(&self, id: u32) -> Arc<Around> {
        let known = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(around) = known().get(&id) {
            return around.clone();
        }
        let around = Arc::new(self.look_round(id));
        known().insert(id, around.clone());
        around
    }

    fn look_round(&self, id: u32) -> Around {
        let triangles = self.faces[id as usize].clone();
        let normal = self.normals[triangles[0] as usize];
        let mut out = Vec::new();
        let borders = self.borders(id, &triangles);
        for border in &borders {
            round_border(border, normal, &mut out);
        }
        let all: Vec<Vec3> = borders.into_iter().flatten().collect();
        let of = if all.is_empty() {
            triangles.iter().flat_map(|t| self.corners(*t)).collect()
        } else {
            all
        };
        let centre = scale(
            of.iter().fold([0.0; 3], |sum, at| add(sum, *at)),
            1.0 / of.len() as f64,
        );
        let edges = (out.iter())
            .filter_map(|feature| match feature {
                Feature::Edge(edge, _) => Some(*edge),
                _ => None,
            })
            .collect();
        let face = Face {
            kind: FaceKind::Flat,
            normal,
            centre,
            triangles,
            edges,
        };
        Around {
            features: out,
            face,
        }
    }

    /// The corners along each border of a face, in order. A border runs
    /// where the neighbour is of another face, or where there is none (the
    /// reference finds nothing round a face with an open side).
    fn borders(&self, id: u32, triangles: &[u32]) -> Vec<Vec<Vec3>> {
        let inside = |t: u32, k: usize| {
            self.next[t as usize][k].filter(|other| self.face_of[*other as usize] == id)
        };
        let mut left = HashSet::new();
        let mut order = Vec::new();
        for &t in triangles {
            for k in 0..3 {
                if inside(t, k).is_none() {
                    left.insert((t, k));
                    order.push((t, k));
                }
            }
        }
        let mut out = Vec::new();
        for start in order {
            if !left.remove(&start) {
                continue;
            }
            let mut border = vec![self.start_of(start)];
            let mut at = start;
            loop {
                // The next side of the face from the end of this one: round
                // that corner, through the face's triangles.
                let mut on = (at.0, (at.1 + 1) % 3);
                let mut turns = 0;
                while let Some(other) = inside(on.0, on.1) {
                    let corner = self.triangles[on.0 as usize][on.1];
                    let Some(k) =
                        (self.triangles[other as usize].iter()).position(|v| *v == corner)
                    else {
                        break;
                    };
                    on = (other, k);
                    turns += 1;
                    if turns > triangles.len() {
                        break;
                    }
                }
                if !left.remove(&on) {
                    // Back at the start, or a mesh that does not hold
                    // together: what was walked is a border only if closed.
                    if on == start {
                        out.push(border);
                    }
                    break;
                }
                border.push(self.start_of(on));
                at = on;
            }
        }
        out
    }

    fn start_of(&self, (t, k): (u32, usize)) -> Vec3 {
        self.vertices[self.triangles[t as usize][k] as usize]
    }
}

/// Square to a triangle, as long as twice its area.
fn across([a, b, c]: [Vec3; 3]) -> Vec3 {
    cross(sub(b, a), sub(c, a))
}

/// A circle through points in a plane square to `normal`, with how far the
/// farthest is off it (`get_center_and_radius`: the best of circles through
/// three of the points; there drawn by chance, here spread evenly).
fn circle(points: &[Vec3], normal: Vec3) -> Option<(Vec3, f64, f64)> {
    let count = points.len();
    let u = square_to(normal);
    let v = cross(normal, u);
    let flat = |p: Vec3| {
        let to = sub(p, points[0]);
        (dot(to, u), dot(to, v))
    };
    let tries = if count < 10 { 2 } else { 6 };
    let mut best: Option<(Vec3, f64, f64)> = None;
    for from in 0..tries.min(count) {
        let [a, b, c] = [0, 1, 2].map(|k| flat(points[(from + k * count / 3) % count]));
        let (bx, by, cx, cy) = (b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1);
        let twice = 2.0 * (bx * cy - by * cx);
        if twice.abs() < 1e-12 {
            continue;
        }
        let (bb, cc) = (bx * bx + by * by, cx * cx + cy * cy);
        let x = a.0 + (cy * bb - by * cc) / twice;
        let y = a.1 + (bx * cc - cx * bb) / twice;
        let off = |p: &Vec3| {
            let (px, py) = flat(*p);
            (px - x).hypot(py - y)
        };
        let radius = points.iter().map(off).sum::<f64>() / count as f64;
        let error = (points.iter())
            .map(|p| (off(p) - radius).abs())
            .fold(0.0, f64::max);
        if best.is_none_or(|(_, _, least)| error < least) {
            best = Some((along(along(points[0], u, x), v, y), radius, error));
        }
    }
    best.filter(|(centre, radius, _)| centre.iter().all(|c| c.is_finite()) && radius.is_finite())
}

/// The edges and circles along one border of a face.
fn round_border(border: &[Vec3], normal: Vec3, out: &mut Vec<Feature>) {
    let count = border.len();
    if count < 2 {
        return;
    }
    let at = |i: usize| border[i % count];
    let side = |i: usize| distance(at(i), at(i + 1));
    let edge = |i: usize| [at(i), at(i + 1)];
    // The whole border as one circle, or a regular polygon of up to eight
    // sides, whose edges know its centre.
    if count > 4
        && let Some((centre, radius, error)) = circle(border, normal)
        && error < OFF_CIRCLE
        && (1..count).all(|i| (side(i).powi(2) - side(i - 1).powi(2)).abs() < 0.01)
    {
        if count <= 8 {
            out.extend((0..count).map(|i| Feature::Edge(edge(i), Some(centre))));
        } else {
            out.push(Feature::Circle {
                centre,
                normal,
                radius,
            });
        }
        return;
    }
    // Arcs: a run of corners that all turn by the same and sides that are
    // all as long, of 90 degrees or more.
    let bend: Vec<f64> = (0..count)
        .map(|i| {
            let (before, after) = (sub(at(i), at(i + count - 1)), sub(at(i + 1), at(i)));
            dot(normal, cross(before, after)).atan2(dot(before, after))
        })
        .collect();
    let turns = |i: usize| bend[i % count];
    let alike = |i: usize| (turns(i) - turns(i + count - 1)).abs() < 0.01;
    // Which sides (from corner i to i + 1) are of an arc.
    let mut taken = vec![false; count];
    if let Some(first) = (0..count).find(|i| !alike(*i)) {
        let mut i = 0;
        while i < count {
            // Corners first + i ..= first + end - 1 turn alike.
            let mut end = i + 1;
            while end < count
                && alike(first + end)
                && (end == i + 1 || (side(first + end - 1) - side(first + i)).abs() < 0.01)
            {
                end += 1;
            }
            // The sides between them, and the one before and after when
            // those are of the arc too.
            let inner = side(first + i);
            let like = |s: usize| (side(s) - inner).abs() < 0.01;
            let before = first + i + count - 1;
            let after = first + end - 1;
            let from = if like(before) { before } else { first + i };
            let to = if like(after) { after + 1 } else { after };
            let to = if from == before { to + count } else { to };
            let points: Vec<Vec3> = (from..=to.min(from + count)).map(at).collect();
            if end - i >= 3
                && turns(first + i).abs() > 1e-3
                && turns(first + i).abs() < FRAC_PI_4 + 0.01
                && let Some((centre, radius, error)) = circle(&points, normal)
                && error < OFF_CIRCLE
                && inner * (points.len() - 1) as f64 / radius > 0.9 * FRAC_PI_2
            {
                for s in from..from + points.len() - 1 {
                    taken[s % count] = true;
                }
                out.push(Feature::Circle {
                    centre,
                    normal,
                    radius,
                });
            }
            i = end;
        }
    }
    // The rest are edges; those that run on straight are one.
    let straight = |i: usize| {
        let (a, b) = (edge(i + count - 1), edge(i));
        match (unit(sub(a[1], a[0])), unit(sub(b[1], b[0]))) {
            (Some(a), Some(b)) => (dot(a, b) - 1.0).abs() < 1e-4,
            _ => true,
        }
    };
    let joined = |i: usize| !taken[(i + count - 1) % count] && straight(i);
    let starts: Vec<usize> = (0..count).filter(|i| !taken[*i] && !joined(*i)).collect();
    for start in starts {
        let mut end = start + 1;
        while end < start + count && !taken[end % count] && joined(end) {
            end += 1;
        }
        let ends: Edge = [at(start), at(end)];
        if distance(ends[0], ends[1]) > 0.0 {
            out.push(Feature::Edge(ends, None));
        }
    }
}
