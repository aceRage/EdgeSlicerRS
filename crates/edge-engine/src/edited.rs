//! A part's mesh edited by its faces and edges, as the reference's "Edit"
//! tool does (GLGizmoEdit.cpp; `edge_edit` does the geometry). What is
//! edited is said by a pick ([`Anchor`]), so it stays the same through a
//! push and an undo.
//!
//! What is painted on the part stays. A push leaves the triangles as they
//! are; for a chamfer, which cuts faces anew, the paint is laid out on the
//! new triangles again, where the reference takes all of it off.

use std::sync::{Arc, Mutex, PoisonError};

use edge_3mf::{MeshStat, PaintKind, Part};
use edge_mesh::{
    Mesh, Transform,
    raycast::Tree,
    selector::code::{self, Node},
};

use super::{
    Bed, Model,
    measure::Anchor,
    refused,
    repainted::{MadeOf, followed, repainted_by},
    textured::Painted,
};
use crate::Failure;

pub use edge_edit::{Bevel, BevelError, Chain, Grow, MOST_SEGMENTS, PushError, Region, Seen};

/// What was looked at last, for the next look.
#[derive(Default)]
pub struct Looks(Mutex<Option<Arc<Seen>>>);

impl Looks {
    fn of(&self, mesh: &Arc<Mesh>, placed: &Transform) -> Result<Arc<Seen>, Failure> {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(seen) = last.as_ref()
            && Arc::ptr_eq(&seen.mesh, mesh)
            && seen.placed.rows == placed.rows
        {
            return Ok(seen.clone());
        }
        let seen = Seen::new(mesh.clone(), placed)
            .map(Arc::new)
            .ok_or_else(|| refused("the part is flattened to nothing"))?;
        *last = Some(seen.clone());
        Ok(seen)
    }
}

/// How a chain is found: how far the faces at an edge turn, and how far
/// one edge may turn from the last, in degrees.
#[derive(Clone, Copy, Debug)]
pub struct Along {
    pub bend: f64,
    pub on: f64,
}

/// A part looked at, and the triangle that was picked.
pub struct Look {
    pub seen: Arc<Seen>,
    triangle: usize,
    place: [f64; 3],
}

impl Look {
    pub fn face(&self, grow: Grow) -> Option<Region> {
        self.seen.region(self.triangle, grow)
    }

    /// The chain nearest to the pick, and how far from it.
    pub fn chain(&self, along: Along) -> Option<(Chain, f64)> {
        let (edge, far) = (self.seen).nearest_edge(self.triangle, self.place, along.bend)?;
        Some((self.seen.chain(edge, along.bend, along.on)?, far))
    }
}

impl Model {
    /// The part a pick is on, to be edited.
    pub fn edit_look(
        &self,
        bed: Option<&Bed>,
        looks: &Looks,
        anchor: &Anchor,
    ) -> Result<Look, Failure> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.edit_look(bed, looks, anchor);
        }
        let (part, world) = self.measure_part(bed, anchor)?;
        let triangle = anchor.triangle as usize;
        // Another mesh has other triangles.
        if anchor.triangles != part.mesh.triangles.len() || triangle >= anchor.triangles {
            return Err(refused("the part has another mesh now"));
        }
        let corners = part.mesh.triangle(triangle);
        let on = std::array::from_fn(|k| {
            (0..3)
                .map(|c| anchor.weights[c] * f64::from(corners[c][k]))
                .sum()
        });
        Ok(Look {
            seen: looks.of(&part.mesh, &world)?,
            triangle,
            place: world.apply(on),
        })
    }

    /// "Push / pull": the picked face moved by `by` mm the way it faces.
    pub fn edit_push(
        &mut self,
        bed: Option<&Bed>,
        looks: &Looks,
        anchor: &Anchor,
        grow: Grow,
        by: f64,
    ) -> Result<Result<(), PushError>, Failure> {
        let look = self.edit_look(bed, looks, anchor)?;
        let Some(face) = look.face(grow) else {
            return Ok(Err(PushError::Nothing));
        };
        let mesh = match edge_edit::push(&look.seen, &face, by) {
            Ok(mesh) => mesh,
            Err(why) => return Ok(Err(why)),
        };
        let (part, _) = self.measure_part(bed, anchor)?;
        let part = part.clone();
        self.set_edited(bed, (anchor.copy, anchor.part), Arc::new(mesh), &|made| {
            followed(&part, made)
        })?;
        Ok(Ok(()))
    }

    /// "Bevel": the picked chain cut or rounded. Answers how wide it came
    /// out.
    pub fn edit_bevel(
        &mut self,
        bed: Option<&Bed>,
        looks: &Looks,
        anchor: &Anchor,
        along: Along,
        how: &Bevel,
    ) -> Result<Result<f64, BevelError>, Failure> {
        let look = self.edit_look(bed, looks, anchor)?;
        let Some((chain, _)) = look.chain(along) else {
            return Ok(Err(BevelError::Flat));
        };
        let made = match edge_edit::bevel(&look.seen, &chain, how) {
            Ok(made) => made,
            Err(why) => return Ok(Err(why)),
        };
        let (part, _) = self.measure_part(bed, anchor)?;
        let (part, mixed) = (part.clone(), self.mixed());
        let mesh = Arc::new(made.mesh);
        self.set_edited(bed, (anchor.copy, anchor.part), mesh.clone(), &|next| {
            let whole = MadeOf::whole(&part, Transform::IDENTITY);
            repainted_by(&[whole], next, &mixed, &|parts| laid_out(&parts[0], &mesh))
        })?;
        Ok(Ok(made.width))
    }

    /// Puts an edited mesh in a part's place, painted by `repaint`. A text or a drawing is a
    /// plain part from here on, as it no longer has that shape.
    pub(super) fn set_edited(
        &mut self,
        bed: Option<&Bed>,
        (copy, part): (u64, u64),
        mesh: Arc<Mesh>,
        repaint: &dyn Fn(Part) -> Part,
    ) -> Result<(), Failure> {
        let (at, _) = self.copy_at(copy)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let old = &list[index];
        let kept =
            (old.kept.as_deref().cloned().unwrap_or_default()).with_new_mesh(MeshStat::default());
        let next = Part {
            mesh,
            paint: None,
            seam: None,
            text: None,
            svg: None,
            kept: Some(Arc::new(kept)),
            ..old.clone()
        };
        list[index] = repaint(next);
        self.settle(bed);
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }
}

pub(super) type Paint = Vec<(PaintKind, Vec<(u32, String)>)>;

pub(super) fn paint_of(part: &Part) -> Paint {
    (PaintKind::ALL.into_iter())
        .map(|kind| (kind, part.paint_codes(kind)))
        .filter(|(_, codes)| !codes.is_empty())
        .collect()
}

/// Pieces of a triangle that is painted here and there are cut down to
/// this many millimetres to find what is, and to `LEAST` where it changes.
const LOOK: f64 = 2.0;
const LEAST: f64 = 0.2;
/// How often a triangle is cut in four at most.
pub(super) const DEEPEST: u32 = 9;

/// A part's paint on another mesh of nearly the same surface: a triangle
/// that is still there keeps its pieces, another has what is painted
/// nearest to each place of it.
pub(super) fn laid_out(part: &Part, mesh: &Mesh) -> Paint {
    let kinds: Vec<Painted> = (PaintKind::ALL.into_iter())
        .filter_map(|kind| Painted::new(part, kind))
        .collect();
    if kinds.is_empty() {
        return Vec::new();
    }
    let key = |mesh: &Mesh, t: usize| mesh.triangle(t).map(|c| c.map(|c| (c + 0.0).to_bits()));
    let was: std::collections::HashMap<_, u32> = (0..part.mesh.triangles.len())
        .map(|t| (key(&part.mesh, t), t as u32))
        .collect();
    let tree = Tree::new(&part.mesh);
    kinds
        .iter()
        .map(|own| {
            // Painted one way all over.
            let mut states = own.whole.values();
            let first = states.next().copied().unwrap_or(0);
            let all =
                own.whole.len() == part.mesh.triangles.len() && states.all(|state| *state == first);
            let at = |place: [f64; 3]| {
                tree.closest(place)
                    .map_or(0, |triangle| own.at(place, triangle as u32))
            };
            let codes = (0..mesh.triangles.len())
                .filter_map(|t| {
                    if let Some(same) = was.get(&key(mesh, t)) {
                        return Some((t as u32, own.texts.get(same)?.clone()));
                    }
                    let nodes = if all {
                        vec![Node::Leaf(first)]
                    } else {
                        pieces(mesh.triangle(t), &at, DEEPEST)
                    };
                    (nodes != [Node::Leaf(0)]).then(|| (t as u32, code::write(&nodes)))
                })
                .collect();
            (own.kind, codes)
        })
        .collect()
}

/// A triangle cut into fours until each piece is painted one way.
pub(super) fn pieces(
    corners: [[f32; 3]; 3],
    at: &dyn Fn([f64; 3]) -> u8,
    deeper: u32,
) -> Vec<Node> {
    let whole = corners.map(|corner| corner.map(f64::from));
    let place = |weights: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|k| (0..3).map(|c| weights[c] * whole[c][k]).sum())
    };
    let middle = at(place([1.0 / 3.0; 3]));
    let same = [
        [0.9, 0.05, 0.05],
        [0.05, 0.9, 0.05],
        [0.05, 0.05, 0.9],
        [0.47, 0.47, 0.06],
        [0.06, 0.47, 0.47],
        [0.47, 0.06, 0.47],
    ]
    .iter()
    .all(|weights| at(place(*weights)) == middle);
    let long = (0..3)
        .map(|k| edge_edit::distance(whole[k], whole[(k + 1) % 3]))
        .fold(0.0, f64::max);
    if deeper == 0 || long <= if same { LOOK } else { LEAST } {
        return vec![Node::Leaf(middle)];
    }
    let parts: Vec<Vec<Node>> = (code::split_corners(corners, 3, 0).into_iter().rev())
        .map(|part| pieces(part, at, deeper - 1))
        .collect();
    if let [first @ Node::Leaf(_)] = parts[0][..]
        && parts.iter().all(|part| part[..] == [first])
    {
        return vec![first];
    }
    let mut nodes = vec![Node::Split {
        sides: 3,
        special: 0,
    }];
    nodes.extend(parts.into_iter().flatten());
    nodes
}
