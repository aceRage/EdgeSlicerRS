//! "Lay on face", "Face under cursor": the flat face of a copy that a line
//! of sight meets, whether the object can rest on it or not
//! (GLGizmoFlatten.cpp `update_face_pick`; LayOnFace.cpp `grow_flat_face`,
//! `flat_face_normal`, `lay_on_face_recess_depth`).

use std::sync::{Arc, Mutex, PoisonError, Weak};

use edge_mesh::Mesh;

use super::{Bed, Failure, Model};
use crate::lay_on_face::linear_of;

type Vec3 = [f64; 3];

/// How far a triangle may be turned from the one pointed at
/// (`FLATTEN_FACE_MAX_ANGLE_DEG`).
const TURN: f64 = 0.5;
/// A larger face is not drawn whole (`FLATTEN_FACE_MAX_DRAWN_FACETS`).
pub(super) const MOST_DRAWN: usize = 200_000;
/// The meshes whose neighbours are kept.
const KEPT: usize = 4;

type Around = Arc<Vec<[Option<u32>; 3]>>;

/// Which triangles touch which, of the meshes pointed at last: the one step
/// that takes longer the larger the mesh is.
#[derive(Default)]
pub struct Neighbours(Mutex<Vec<(Weak<Mesh>, Around)>>);

impl Neighbours {
    pub(super) fn of(&self, mesh: &Arc<Mesh>) -> Around {
        let held = |weak: &Weak<Mesh>| std::ptr::eq(weak.as_ptr(), Arc::as_ptr(mesh));
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|(weak, _)| weak.strong_count() > 0);
        if let Some((_, around)) = known.iter().find(|(weak, _)| held(weak)) {
            return around.clone();
        }
        let around = Arc::new(edge_mesh::split::neighbours(mesh));
        known.truncate(KEPT - 1);
        known.insert(0, (Arc::downgrade(mesh), around.clone()));
        around
    }
}

/// The face, in its object's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceUnder {
    /// The part it is of, and its first triangle: the same face has the
    /// same.
    pub part: u64,
    pub first: u32,
    /// Outward as it is seen, of unit length.
    pub normal: Vec3,
    /// Whether the object, laid on it, rests on other points of it, so that
    /// the face is over the bed.
    pub recessed: bool,
    /// Its triangles, corner after corner.
    pub corners: Vec<Vec3>,
}

pub(super) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

pub(super) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn long(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub(super) fn across([a, b, c]: [Vec3; 3]) -> Vec3 {
    cross(sub(b, a), sub(c, a))
}

/// Whether a triangle is a line or a point, which has no direction.
fn thin(corners: [Vec3; 3]) -> bool {
    let [a, b, c] = corners;
    let side = long(sub(b, a)).max(long(sub(c, a))).max(long(sub(c, b)));
    long(across(corners)) <= 1e-9 * side * side
}

/// The triangles round `seed` that lie as it does, joined to it through
/// others that do; thin ones are taken along.
pub(super) fn flat(mesh: &Mesh, around: &[[Option<u32>; 3]], seed: usize) -> Vec<u32> {
    let corners = |t: usize| mesh.triangle(t).map(|corner| corner.map(f64::from));
    if thin(corners(seed)) {
        return vec![seed as u32];
    }
    let own = across(corners(seed));
    let own = own.map(|value| value / long(own));
    let least = TURN.to_radians().cos();
    let mut seen = vec![false; mesh.triangles.len()];
    seen[seed] = true;
    let (mut stack, mut face) = (vec![seed as u32], Vec::new());
    while let Some(at) = stack.pop() {
        face.push(at);
        for next in around[at as usize].into_iter().flatten() {
            if std::mem::replace(&mut seen[next as usize], true) {
                continue;
            }
            let other = corners(next as usize);
            let way = across(other);
            if thin(other) || dot(way, own) >= least * long(way) {
                stack.push(next);
            }
        }
    }
    face.sort_unstable();
    face
}

impl Model {
    /// The flat face of a copy that the line from `origin` along
    /// `direction`, both in the scene, meets first; none where it passes
    /// the copy by.
    pub fn face_under(
        &self,
        bed: Option<&Bed>,
        known: &Neighbours,
        copy: u64,
        origin: Vec3,
        direction: Vec3,
    ) -> Result<Option<FaceUnder>, Failure> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.face_under(bed, known, copy, origin, direction);
        }
        let (object, _) = self.copy_at(copy)?;
        let shape = &self.objects[object].shape;
        let Some((scene, _)) = self.in_scene(bed, copy) else {
            return Ok(None);
        };
        let mut best: Option<(f64, usize, usize, Vec3)> = None;
        for (at, tree) in shape.trees().iter().enumerate() {
            let Some(tree) = tree else { continue };
            let Some(back) = shape.parts[at].transform.then(&scene).inverse() else {
                continue;
            };
            let from = back.apply(origin);
            let to = back.apply(std::array::from_fn(|k| origin[k] + direction[k]));
            let way = sub(to, from);
            let range = (0.0, best.map_or(f64::INFINITY, |best| best.0));
            if let Some(hit) = tree.hit(from, way, range, &|_| true)
                && best.is_none_or(|best| hit.t < best.0)
            {
                best = Some((hit.t, at, hit.triangle, way));
            }
        }
        let Some((_, at, seed, way)) = best else {
            return Ok(None);
        };
        let part = &shape.parts[at];
        let face = flat(&part.mesh, &known.of(&part.mesh), seed);
        let corners = |t: u32| (part.mesh.triangle(t as usize)).map(|c| c.map(f64::from));
        // The sum of the triangles' own weighs each by its size.
        let sum = |faces: &[u32]| {
            (faces.iter()).fold([0.0; 3], |sum: Vec3, t| {
                let one = across(corners(*t));
                std::array::from_fn(|k| sum[k] + one[k])
            })
        };
        let mut own = sum(&face);
        if long(own) == 0.0 {
            own = sum(&[seed as u32]);
        }
        if long(own) == 0.0 {
            return Ok(None);
        }
        // The side that is seen is the one meant, however the triangle is
        // wound.
        if dot(own, way) > 0.0 {
            own = own.map(|value| -value);
        }
        let Some(back) = part.transform.inverse() else {
            return Ok(None);
        };
        // A normal goes by the inverse turned over.
        let back = linear_of(&back);
        let normal: Vec3 = std::array::from_fn(|k| (0..3).map(|row| back[row][k] * own[row]).sum());
        let normal = normal.map(|value| value / long(normal));
        let points: Vec<Vec3> = (face.iter())
            .flat_map(|t| corners(*t))
            .map(|corner| part.transform.apply(corner))
            .collect();

        let farthest = |points: &[Vec3]| {
            (points.iter()).fold(f64::NEG_INFINITY, |far, p| far.max(dot(*p, normal)))
        };
        let recessed = shape.hull().is_some_and(|hull| {
            let Some(back) = scene.inverse().map(|back| linear_of(&back)) else {
                return false;
            };
            let scale = long(std::array::from_fn(|k| {
                (0..3).map(|row| back[row][k] * normal[row]).sum()
            }));
            let mut linear = scene;
            linear.rows[3] = [0.0; 3];
            let size = (shape.reach(&linear)).map_or(0.0, |[low, high]| long(sub(high, low)));
            let deep = (farthest(&hull.points) - farthest(&points)) / scale;
            deep > (1e-4 * size).max(0.01)
        });
        Ok(Some(FaceUnder {
            part: shape.ids[at],
            first: face[0],
            normal,
            recessed,
            corners: points.into_iter().take(3 * MOST_DRAWN).collect(),
        }))
    }
}
