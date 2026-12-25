//! Measuring on the model and putting parts together: what a line of
//! sight meets, the feature of the part there, and the moves that bring
//! one part to another (GLGizmoMeasure.cpp, GLGizmoAssembly.cpp;
//! `edge_measure` does the geometry).
//!
//! What was picked is kept as an [`Anchor`]: a point on a triangle of a
//! part. Its feature is worked out anew whenever it is asked for, so it
//! goes with the part through a move, a turn, a scaling or an undo.

use std::sync::{Arc, Mutex, PoisonError, Weak};

pub use edge_measure::{FaceKind, Feature, Pick, Span, distance, in_front, measure, parallel};
use edge_measure::{Surface, fit, mate, stretch};
use edge_mesh::{Mesh, Transform};

use super::{Bed, Model, Part, refused};
use crate::Failure;

type Vec3 = [f64; 3];

/// What of the feature is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Feature,
    /// The point of it that was pointed at ([Shift]).
    Point,
    /// A circle's or a polygon's centre.
    Centre,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub copy: u64,
    pub part: u64,
    pub triangle: u32,
    /// Where on the triangle, by how much of each corner.
    pub weights: Vec3,
    /// How near a corner or an edge counts as pointed at, as a part of the
    /// longest side of the part's box.
    pub snap: f64,
    pub what: Pick,
    pub take: Take,
    /// The triangles of the mesh it was picked on: another mesh has other
    /// features.
    pub triangles: usize,
}

/// The features of the meshes looked at last, for the next look.
#[derive(Default)]
pub struct Surfaces(Mutex<Vec<Known>>);

struct Known {
    mesh: Weak<Mesh>,
    stretch: Option<Transform>,
    surface: Arc<Surface>,
}

/// The most meshes kept.
const KEPT: usize = 16;

impl Surfaces {
    fn of(&self, mesh: &Arc<Mesh>, stretch: Option<Transform>) -> Arc<Surface> {
        let known = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |a: &Option<Transform>| match (a, &stretch) {
            (None, None) => true,
            // A turn of the part leaves its stretch the same but for
            // rounding.
            (Some(a), Some(b)) => (a.rows.iter().flatten())
                .zip(b.rows.iter().flatten())
                .all(|(a, b)| (a - b).abs() < 1e-9),
            _ => false,
        };
        let found = known()
            .iter()
            .find(|held| std::ptr::eq(held.mesh.as_ptr(), Arc::as_ptr(mesh)) && same(&held.stretch))
            .map(|held| held.surface.clone());
        if let Some(found) = found {
            return found;
        }
        let surface = Arc::new(Surface::new(mesh, stretch.as_ref()));
        let mut list = known();
        list.retain(|held| held.mesh.strong_count() > 0);
        if list.len() >= KEPT {
            list.remove(0);
        }
        list.push(Known {
            mesh: Arc::downgrade(mesh),
            stretch,
            surface: surface.clone(),
        });
        surface
    }
}

/// How one part of a pair is put to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    /// "Parallel".
    Parallel,
    /// "Center coincidence".
    Centres,
    /// "Auto-fit": as the centres, then turned to where the two fit best.
    Fit,
    /// "Flip by Face 2".
    Flip,
    /// "Coincide points".
    Points,
    /// The second turned about its own face's normal, in radians.
    Spin(f64),
    /// The second carried round the first's middle, in radians.
    Orbit(f64),
    /// "Offset": moved along the first's normal, in mm.
    Along(f64),
    /// "Parallel distance": in front of the first's face, in mm.
    Apart(f64),
    /// "X:", "Y:", "Z:": from the first to the second along the axes.
    Axes(Vec3),
}

impl Model {
    /// The nearest printed part a line of sight meets, and what is picked
    /// there: the anchor and its feature in the scene. `snap` is how near
    /// a corner or an edge counts, in mm in the scene, at a distance along
    /// the line in its direction's lengths.
    #[allow(clippy::too_many_arguments)]
    pub fn measure_hit(
        &self,
        bed: Option<&Bed>,
        surfaces: &Surfaces,
        origin: Vec3,
        direction: Vec3,
        snap: &dyn Fn(f64) -> f64,
        what: Pick,
        take: Take,
    ) -> Option<(Anchor, Feature)> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.measure_hit(bed, surfaces, origin, direction, snap, what, take);
        }
        let mut best: Option<(f64, u64, usize, usize, usize, Vec3)> = None;
        for (o, object) in self.objects.iter().enumerate() {
            for copy in &object.copies {
                let Some((scene, _)) = self.in_scene(bed, copy.id) else {
                    continue;
                };
                for (p, tree) in object.shape.trees().iter().enumerate() {
                    let Some(tree) = tree else { continue };
                    let world = object.shape.parts[p].transform.then(&scene);
                    let Some(back) = world.inverse() else {
                        continue;
                    };
                    let from = back.apply(origin);
                    let to = back.apply(std::array::from_fn(|k| origin[k] + direction[k]));
                    let way = std::array::from_fn(|k| to[k] - from[k]);
                    let range = (0.0, best.map_or(f64::INFINITY, |best| best.0));
                    if let Some(hit) = tree.hit(from, way, range, &|_| true)
                        && best.is_none_or(|best| hit.t < best.0)
                    {
                        best = Some((hit.t, copy.id, o, p, hit.triangle, hit.point));
                    }
                }
            }
        }
        let (t, copy, o, p, triangle, point) = best?;
        let shape = &self.objects[o].shape;
        let mesh = &shape.parts[p].mesh;
        let world = shape.parts[p].transform.then(&self.in_scene(bed, copy)?.0);
        let anchor = Anchor {
            copy,
            part: shape.ids[p],
            triangle: triangle as u32,
            weights: weights(mesh.triangle(triangle).map(|v| v.map(f64::from)), point),
            snap: snap(t) / long(mesh, &world),
            what,
            take,
            triangles: mesh.triangles.len(),
        };
        let feature = self.measure_feature(bed, surfaces, &anchor).ok()?;
        Some((anchor, feature))
    }

    /// What an anchor stands for where its part is now.
    pub fn measure_feature(
        &self,
        bed: Option<&Bed>,
        surfaces: &Surfaces,
        anchor: &Anchor,
    ) -> Result<Feature, Failure> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.measure_feature(bed, surfaces, anchor);
        }
        let gone = || refused("what was picked is not there any more");
        let (part, world) = self.measure_part(bed, anchor)?;
        if part.mesh.triangles.len() != anchor.triangles
            || anchor.triangle as usize >= anchor.triangles
        {
            return Err(gone());
        }
        let first = stretch(&world);
        let rest = match first.as_ref().map(Transform::inverse) {
            Some(back) => back.ok_or_else(gone)?.then(&world),
            None => world,
        };
        let corners = part.mesh.triangle(anchor.triangle as usize);
        let on: Vec3 = std::array::from_fn(|k| {
            (0..3)
                .map(|c| anchor.weights[c] * f64::from(corners[c][k]))
                .sum()
        });
        let stretched = first.as_ref().map_or(on, |first| first.apply(on));
        // The rest scales evenly: from the scene into the mesh.
        let even = rest.determinant().abs().cbrt();
        let snap = anchor.snap * long(&part.mesh, &world) / even;
        let feature = (surfaces.of(&part.mesh, first))
            .pick(anchor.triangle, stretched, snap, anchor.what)
            .ok_or_else(gone)?
            .moved(&rest);
        Ok(match anchor.take {
            Take::Feature => feature,
            Take::Point => Feature::Point(feature.nearest(world.apply(on))),
            Take::Centre => feature.centre().map_or(feature, Feature::Point),
        })
    }

    /// Triangles of the part an anchor is on, corner after corner, as they
    /// stand in the scene.
    pub fn measure_triangles(
        &self,
        bed: Option<&Bed>,
        anchor: &Anchor,
        triangles: &[u32],
    ) -> Result<Vec<Vec3>, Failure> {
        let (part, world) = self.measure_part(bed, anchor)?;
        Ok((triangles.iter())
            .filter(|t| (**t as usize) < part.mesh.triangles.len())
            .flat_map(|t| part.mesh.triangle(*t as usize))
            .map(|corner| world.apply(corner.map(f64::from)))
            .collect())
    }

    /// Puts the second of two picked parts to the first. Parts of one copy
    /// are moved within their object, else the second's copy is moved, and
    /// its "Auto-Drop" goes off when that lifts it off the bed. Answers
    /// whether it did.
    pub fn measure_join(
        &mut self,
        bed: Option<&Bed>,
        surfaces: &Surfaces,
        first: &Anchor,
        second: &Anchor,
        how: Join,
    ) -> Result<bool, Failure> {
        if (first.copy, first.part) == (second.copy, second.part) {
            return Err(refused("both are on one part"));
        }
        self.settle(bed);
        let fixed = self.measure_feature(bed, surfaces, first)?;
        let moving = self.measure_feature(bed, surfaces, second)?;
        let faces = || {
            (fixed.facing().zip(moving.facing()))
                .ok_or_else(|| refused("two faces or circles are needed"))
        };
        let points = || {
            (fixed.point().zip(moving.point()))
                .ok_or_else(|| refused("two points or circles are needed"))
        };
        let (at, _) = self.copy_at(second.copy)?;
        let index = self.part_at(at, second.part)?;
        let within = first.copy == second.copy;
        let gone = || refused("the object is squashed flat");
        let (scene, _) = self.in_scene(bed, second.copy).ok_or_else(gone)?;
        let part = self.objects[at].shape.parts[index].transform;
        let stands = if within { part.then(&scene) } else { scene };
        let to = match how {
            Join::Parallel => {
                let (fixed, moving) = faces()?;
                match mate::parallel(fixed.0, moving.0, stands.rows[3]) {
                    Some(to) => to,
                    None => return Ok(false),
                }
            }
            Join::Centres => {
                let (fixed, moving) = faces()?;
                mate::face_to_face(fixed, moving)
            }
            Join::Fit => {
                let (on, against) = faces()?;
                let met = mate::face_to_face(on, against);
                let outline = |feature: &Feature| match feature {
                    Feature::Face(face) => face.edges.iter().flatten().copied().collect(),
                    _ => Vec::new(),
                };
                let moved: Vec<Vec3> = (outline(&moving).into_iter())
                    .map(|p| met.apply(p))
                    .collect();
                let roll = fit::roll_to_outline(on, &outline(&fixed), &moved).unwrap_or(0.0);
                let met = met.then(&mate::spin(on, roll));
                let (_, world) = self.measure_part(bed, first)?;
                let back = world.inverse().ok_or_else(gone)?;
                let (moving, stood) = self.measure_part(bed, second)?;
                let stood = stood.then(&met);
                let corners: Vec<Vec3> = (moving.mesh.vertices.iter())
                    .map(|p| stood.apply(p.map(f64::from)))
                    .collect();
                let (o, _) = self.copy_at(first.copy)?;
                let p = self.part_at(o, first.part)?;
                let tree = &self.objects[o].shape.trees()[p];
                let roll = (tree.as_ref())
                    .and_then(|tree| fit::roll_out_of(on, tree, &back, &corners))
                    .unwrap_or(0.0);
                met.then(&mate::spin(on, roll))
            }
            Join::Flip => mate::flip(faces()?.1),
            Join::Points => {
                let (fixed, moving) = points()?;
                Transform::translation(std::array::from_fn(|k| fixed[k] - moving[k]))
            }
            Join::Spin(angle) => mate::spin(faces()?.1, angle),
            Join::Orbit(angle) => {
                let (fixed, _) = faces()?;
                mate::spin((fixed.0, self.part_middle(bed, first)?), angle)
            }
            Join::Along(by) => Transform::translation(faces()?.0.0.map(|c| c * by)),
            Join::Apart(wanted) => {
                let (fixed, moving) = faces()?;
                mate::apart(fixed, moving.1, wanted)
            }
            Join::Axes(wanted) => {
                let (fixed, moving) = points()?;
                Transform::translation(std::array::from_fn(|k| fixed[k] + wanted[k] - moving[k]))
            }
        };
        let stands = stands.then(&to);
        if within {
            let back = scene.inverse().ok_or_else(gone)?;
            let object = self.objects[at].id;
            self.set_part_transforms(bed, object, &[(second.part, stands.then(&back))])?;
            Ok(false)
        } else {
            // A turn alone leaves on the bed what stood on it, as every
            // turn does (GLCanvas3D.cpp `do_rotate`).
            if matches!(how, Join::Parallel | Join::Flip) {
                self.set_transforms(bed, &[(second.copy, stands)])?;
                return Ok(false);
            }
            self.stand_lifted(bed, second.copy, stands)
        }
    }

    /// "Edit to scale": the copy an anchor is on made larger or smaller by
    /// `by` the same way all round, about the middle of the foot of its box.
    pub fn measure_scale(&mut self, bed: Option<&Bed>, copy: u64, by: f64) -> Result<(), Failure> {
        if !by.is_finite() || by <= 0.0 {
            return Err(refused("that would squash the object to nothing"));
        }
        self.settle(bed);
        let gone = || refused(format!("there is no copy {copy}"));
        let (scene, reach) = self.in_scene(bed, copy).ok_or_else(gone)?;
        let [low, high] = reach.ok_or_else(gone)?;
        let about = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]];
        let to = Transform::translation(about.map(|c| -c))
            .then(&Transform::scaling(by))
            .then(&Transform::translation(about));
        self.set_transforms(bed, &[(copy, scene.then(&to))])
    }

    /// The part an anchor is on and where it stands in the scene.
    pub(super) fn measure_part(
        &self,
        bed: Option<&Bed>,
        anchor: &Anchor,
    ) -> Result<(&Part, Transform), Failure> {
        self.part_in(bed, anchor.copy, anchor.part)
    }

    /// A part, and where it stands in the scene with a copy of its object.
    pub(super) fn part_in(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        part: u64,
    ) -> Result<(&Part, Transform), Failure> {
        let (at, _) = self.copy_at(copy)?;
        let part = &self.objects[at].shape.parts[self.part_at(at, part)?];
        let (scene, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        Ok((part, part.transform.then(&scene)))
    }

    /// The middle of a part's box as it stands in the scene.
    fn part_middle(&self, bed: Option<&Bed>, anchor: &Anchor) -> Result<Vec3, Failure> {
        let (part, world) = self.measure_part(bed, anchor)?;
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for corner in &part.mesh.vertices {
            let at = world.apply(corner.map(f64::from));
            for k in 0..3 {
                low[k] = low[k].min(at[k]);
                high[k] = high[k].max(at[k]);
            }
        }
        Ok(std::array::from_fn(|k| (low[k] + high[k]) / 2.0))
    }
}

/// The longest side of a mesh's box, as large as it stands in the scene.
fn long(mesh: &Mesh, world: &Transform) -> f64 {
    let side = mesh.bounds().map_or(0.0, |(low, high)| {
        (0..3)
            .map(|k| f64::from(high[k]) - f64::from(low[k]))
            .fold(0.0, f64::max)
    });
    (side * world.determinant().abs().cbrt()).max(1e-9)
}

/// A point of a triangle by how much of each corner it is.
fn weights([a, b, c]: [Vec3; 3], p: Vec3) -> Vec3 {
    let sub = |a: Vec3, b: Vec3| -> Vec3 { std::array::from_fn(|k| a[k] - b[k]) };
    let dot = |a: Vec3, b: Vec3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (u, v, w) = (sub(b, a), sub(c, a), sub(p, a));
    let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
    let (wu, wv) = (dot(w, u), dot(w, v));
    let below = uu * vv - uv * uv;
    if below <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let s = (vv * wu - uv * wv) / below;
    let t = (uu * wv - uv * wu) / below;
    [1.0 - s - t, s, t]
}
