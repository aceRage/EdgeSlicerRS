//! "Snap face to surface" of the Move tool (GLGizmoMove.cpp
//! `snap_raycast`, `coplanar_region`, `snap_commit`): the flat face a line
//! of sight meets first, on what is held or on anything else, and a copy
//! stood where its face was put.

use edge_3mf::PartKind;
use edge_mesh::Transform;

use super::face_under::{FaceUnder, Neighbours, across, dot, flat, long, sub};
use super::{Bed, Failure, Model};

type Vec3 = [f64; 3];

/// What reaches further under the bed is sunk into it
/// (`SINKING_Z_THRESHOLD`).
const SUNK: f64 = -0.001;

/// What moves: a copy whole, or one part of its object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapHeld {
    pub copy: u64,
    pub part: Option<u64>,
}

/// A face where it stands in the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceUnder {
    pub copy: u64,
    /// Where the line meets it.
    pub point: Vec3,
    /// Its part, first triangle, direction and triangles, in the scene;
    /// never recessed.
    pub face: FaceUnder,
}

impl Model {
    /// The face that the line from `origin` along `direction` meets first:
    /// of what is `held` where `own`, else of everything but that and the
    /// copies in `unseen`. A modifier is met only when it is held itself.
    #[allow(clippy::too_many_arguments)]
    pub fn surface_under(
        &self,
        bed: Option<&Bed>,
        known: &Neighbours,
        held: SnapHeld,
        own: bool,
        unseen: &[u64],
        origin: Vec3,
        direction: Vec3,
    ) -> Result<Option<SurfaceUnder>, Failure> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.surface_under(bed, known, held, own, unseen, origin, direction);
        }
        self.copy_at(held.copy)?;
        let mut best: Option<(f64, usize, u64, usize, usize, Transform)> = None;
        for (o, object) in self.objects.iter().enumerate() {
            for copy in object.copies.iter().map(|copy| copy.id) {
                if unseen.contains(&copy) || (own && copy != held.copy) {
                    continue;
                }
                let Some((scene, _)) = self.in_scene(bed, copy) else {
                    continue;
                };
                for (at, tree) in object.shape.trees().iter().enumerate() {
                    let Some(tree) = tree else { continue };
                    let is_held = copy == held.copy
                        && held.part.is_none_or(|part| object.shape.ids[at] == part);
                    let printed = object.shape.parts[at].kind == PartKind::Normal;
                    if is_held != own || !(printed || own && held.part.is_some()) {
                        continue;
                    }
                    let world = object.shape.parts[at].transform.then(&scene);
                    let Some(back) = world.inverse() else {
                        continue;
                    };
                    let from = back.apply(origin);
                    let to = back.apply(std::array::from_fn(|k| origin[k] + direction[k]));
                    let range = (0.0, best.map_or(f64::INFINITY, |best| best.0));
                    if let Some(hit) = tree.hit(from, sub(to, from), range, &|_| true)
                        && best.is_none_or(|best| hit.t < best.0)
                    {
                        best = Some((hit.t, o, copy, at, hit.triangle, world));
                    }
                }
            }
        }
        let Some((t, o, copy, at, seed, world)) = best else {
            return Ok(None);
        };
        let shape = &self.objects[o].shape;
        let mesh = &shape.parts[at].mesh;
        let corners =
            |t: u32| (mesh.triangle(t as usize)).map(|corner| world.apply(corner.map(f64::from)));
        let face = flat(mesh, &known.of(mesh), seed);
        // The sum of the triangles' own weighs each by its size.
        let mut own = (face.iter()).fold([0.0; 3], |sum: Vec3, t| {
            let one = across(corners(*t));
            std::array::from_fn(|k| sum[k] + one[k])
        });
        if long(own) == 0.0 {
            own = across(corners(seed as u32));
        }
        if long(own) == 0.0 {
            return Ok(None);
        }
        // The side that is seen is the one meant.
        let side = if dot(own, direction) > 0.0 { -1.0 } else { 1.0 };
        let normal = own.map(|value| side * value / long(own));
        Ok(Some(SurfaceUnder {
            copy,
            point: std::array::from_fn(|k| origin[k] + t * direction[k]),
            face: FaceUnder {
                part: shape.ids[at],
                first: face[0],
                normal,
                recessed: false,
                corners: (face.iter().take(super::face_under::MOST_DRAWN))
                    .flat_map(|t| corners(*t))
                    .collect(),
            },
        }))
    }

    /// Stands a copy where its face was put against another, sunk into the
    /// bed or over it. One that hangs over the bed there was lifted on
    /// purpose: its object's "Auto-Drop" goes off, which is answered. One
    /// that all but touches the bed comes to it, as after every move.
    pub fn stand_snapped(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        scene: Transform,
    ) -> Result<bool, Failure> {
        let (at, _) = self.copy_at(copy)?;
        let touches = (self.objects[at].shape.reach(&scene))
            .is_some_and(|[low, _]| (SUNK..super::assembled::FLOATING).contains(&low[2]));
        if touches {
            self.set_transforms(bed, &[(copy, scene)])?;
            return Ok(false);
        }
        self.stand_lifted(bed, copy, scene)
    }
}
