//! "Apply Transform..." (Plater.cpp `apply_transformation`, Model.cpp
//! `apply_instance_transformation`, `apply_volume_transformation`): how an
//! object or a part is turned and sized, and where a part is in its object,
//! put into its mesh, so that it starts again from no turn, 100 % and
//! nothing. Nothing moves in the scene.

use std::sync::Arc;

use edge_3mf::{Part, PartKept};
use edge_mesh::{Mesh, Transform};

use super::{Bed, Model, Shape, cut, refused, repainted::MadeOf, repainted::repainted_by};
use crate::Failure;

/// What of a transform is put into the mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub rotation: bool,
    pub scale: bool,
    /// Where a part is in its object; an object's place is on its plate.
    pub position: bool,
}

/// How near to nothing a change is none.
const NONE: f64 = 1e-9;

fn is_none(transform: &Transform) -> bool {
    (transform.rows.iter().flatten())
        .zip(Transform::IDENTITY.rows.iter().flatten())
        .all(|(a, b)| (a - b).abs() < NONE)
}

/// The turn nearest to a linear map (its polar part), mirrored as it is.
fn nearest_turn(linear: &Transform) -> Option<Transform> {
    let mut turn = *linear;
    for _ in 0..60 {
        let back = turn.inverse()?;
        let mut next = turn;
        for r in 0..3 {
            for c in 0..3 {
                next.rows[r][c] = (turn.rows[r][c] + back.rows[c][r]) / 2.0;
            }
        }
        let moved = (0..3)
            .flat_map(|r| (0..3).map(move |c| (r, c)))
            .map(|(r, c)| (next.rows[r][c] - turn.rows[r][c]).abs())
            .fold(0.0, f64::max);
        turn = next;
        if moved < 1e-15 {
            break;
        }
    }
    Some(turn)
}

/// What is taken out of the linear part of `of`, and what is left of it:
/// `of` is the first, then the second (`take_applied_part`). A mirror stays
/// in what is left. None for one squashed flat.
fn taken(of: &Transform, how: Applied) -> Option<(Transform, Transform)> {
    let linear = cut::linear(of);
    if linear.determinant().abs() < 1e-12 {
        return None;
    }
    let sign = if linear.is_mirrored() { -1.0 } else { 1.0 };
    let sizes = |sizes: [f64; 3]| {
        let mut out = Transform::IDENTITY;
        for (k, size) in sizes.into_iter().enumerate() {
            out.rows[k][k] = size;
        }
        out.rows[0][0] *= sign;
        out
    };
    let left = match (how.rotation, how.scale) {
        (false, false) => return Some((Transform::IDENTITY, linear)),
        (true, true) => sizes([1.0; 3]),
        (true, false) => sizes([0, 1, 2].map(|k| {
            (linear.rows[k].iter())
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt()
        })),
        (false, true) => nearest_turn(&linear)?,
    };
    Some((linear.then(&left.inverse()?), left))
}

/// Whether a part's mesh can take a transform
/// (`can_apply_volume_transformation`): a text or a drawing is made again
/// from what it is of, a connector from its cut, and a texture is laid in
/// the mesh's coordinates.
fn takes(part: &Part) -> bool {
    let kept = part.kept.as_deref();
    part.text.is_none()
        && part.svg.is_none()
        && kept.is_none_or(|kept| kept.connector().is_none())
        && part.textures().is_none_or(|own| own.layers.is_empty())
        && !part.mesh.triangles.is_empty()
}

impl Model {
    /// Puts how copies are turned and sized into their objects' meshes, the
    /// first copy named of each object giving what; its other copies stay
    /// as they are seen. Answers whether anything was there to apply.
    pub fn apply_transform(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        how: Applied,
    ) -> Result<bool, Failure> {
        let mut firsts: Vec<(usize, u64)> = Vec::new();
        for copy in copies {
            let (at, _) = self.copy_at(*copy)?;
            if self.objects[at].is_cut() {
                return Err(refused("not for an object that was cut"));
            }
            if !firsts.iter().any(|(held, _)| *held == at) {
                firsts.push((at, *copy));
            }
        }
        self.settle(bed);
        let mut any = false;
        for (at, copy) in firsts {
            let Some((scene, _)) = self.in_scene(bed, copy) else {
                continue;
            };
            let Some((applied, _)) = taken(&scene, how) else {
                continue;
            };
            let Some(back) = applied.inverse().filter(|_| !is_none(&applied)) else {
                continue;
            };
            let shape = self.objects[at].shape.clone();
            let mut parts = Vec::with_capacity(shape.parts.len());
            for part in &shape.parts {
                let own = cut::linear(&part.transform);
                let mut now = part.transform.then(&applied);
                let mut made = part.clone();
                if takes(part) {
                    let Some(inverse) = own.inverse() else {
                        return Err(refused("a part of it is squashed flat"));
                    };
                    // It keeps its own turn and size; the mesh takes the
                    // change as seen from inside it.
                    let to = own.then(&applied).then(&inverse);
                    now = Transform {
                        rows: [own.rows[0], own.rows[1], own.rows[2], now.rows[3]],
                    };
                    if !is_none(&to) {
                        made = self.baked(part, &to);
                    }
                }
                made.transform = now;
                parts.push(made);
            }
            if let Some(kept) = self.objects[at].kept.as_deref() {
                let ears: Vec<[f64; 4]> = (kept.brim_ears().into_iter())
                    .map(|[x, y, z, radius]| {
                        let [x, y, z] = applied.apply([x, y, z]);
                        [x, y, z, radius]
                    })
                    .collect();
                let kept = kept.with_brim_ears(&ears).with_assembly_after(&back);
                self.objects[at].kept = Some(Arc::new(kept));
            }
            self.stay_put(bed, at, Shape::keeping(parts, shape.ids.clone()), &back);
            any = true;
        }
        Ok(any)
    }

    /// Puts how parts are turned and sized in their object, and where they
    /// are in it, into their meshes. Those that cannot take it are left as
    /// they are. Answers whether anything was there to apply.
    pub fn apply_part_transform(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
        how: Applied,
    ) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        if self.objects[at].is_cut() {
            return Err(refused("not for an object that was cut"));
        }
        self.settle(bed);
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let mut any = false;
        for index in found {
            let part = &shape.parts[index];
            let Some((mut to, mut left)) = taken(&part.transform, how).filter(|_| takes(part))
            else {
                continue;
            };
            let moved = part.transform.rows[3];
            if how.position {
                let Some(back) = left.inverse() else { continue };
                to.rows[3] = back.apply(moved);
            } else {
                left.rows[3] = moved;
            }
            if is_none(&to) {
                continue;
            }
            list[index] = Part {
                transform: left,
                ..self.baked(part, &to)
            };
            any = true;
        }
        if any {
            let shape = Shape::keeping(list, shape.ids.clone());
            self.stay_put(bed, at, shape, &Transform::IDENTITY);
        }
        Ok(any)
    }

    /// A part with `to` put into its mesh, all that is on its triangles
    /// kept. It is no longer the mesh of its file.
    fn baked(&self, part: &Part, to: &Transform) -> Part {
        let mut mesh = Mesh::default();
        mesh.append(&part.mesh, to);
        let kept = (part.kept.as_deref().cloned()).unwrap_or_else(PartKept::made_here);
        let kept = kept
            .with_new_mesh(kept.mesh_stat())
            .with_source(None)
            .written_in(None);
        let made = Part {
            mesh: Arc::new(mesh),
            paint: None,
            seam: None,
            kept: Some(Arc::new(kept)),
            ..part.clone()
        };
        let whole = [MadeOf::whole(part, *to)];
        repainted_by(&whole, made, &self.mixed(), &|parts| {
            super::edited::paint_of(&parts[0])
        })
    }

    /// Gives an object a shape in other coordinates, `back` taking those to
    /// the ones it had, each copy staying where it is seen.
    fn stay_put(&mut self, bed: Option<&Bed>, at: usize, shape: Arc<Shape>, back: &Transform) {
        let scenes: Vec<(u64, Transform)> = (self.objects[at].copies.iter())
            .filter_map(|copy| Some((copy.id, self.in_scene(bed, copy.id)?.0)))
            .collect();
        self.objects[at].shape = shape;
        for (copy, scene) in scenes {
            self.stand_just_there(bed, copy, back.then(&scene));
        }
    }
}
