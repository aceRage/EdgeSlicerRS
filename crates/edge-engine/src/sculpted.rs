//! A part shaped by brushes, as the reference's "Sculpt" tool does
//! (GLGizmoSculpt.cpp; `edge_sculpt` does the geometry).
//!
//! A stroke is made on a copy of the mesh that is kept beside the model
//! ([`Hands`]), and what each touch changed is given out triangle by
//! triangle, as they are in the object's mesh to look at
//! ([`SceneObject`]). Let go of, the stroke goes into the model as one
//! step. The triangles stay the same ones, and so does all that is painted
//! on them.
//!
//! [`SceneObject`]: crate::scene::SceneObject

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use edge_3mf::{Facet, PaintKind, Part, PartKind};
use edge_measure::vec3::{Vec3, cross, dot, sub};
use edge_mesh::{
    Mesh, Transform,
    selector::code::{self, Node},
};
use edge_sculpt::{MOST_TRIANGLES, Sculpt, Stroke, subdivided};

use super::{
    Bed, Model,
    edited::{DEEPEST, Paint, pieces},
    refused,
    repainted::{MadeOf, followed, repainted_by},
    textured::Painted,
};
use crate::{
    Failure,
    scene::{Mark, printed_mark},
};

pub use edge_sculpt::{Ray, Settings, Tool};

/// What the brush may not move besides what is painted over: "Protect bed
/// contact", and "Protect sharp edges" from how many degrees on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guard {
    pub bed: bool,
    pub sharp: Option<f64>,
}

/// The part that is being sculpted.
#[derive(Default)]
pub struct Hands(Mutex<Option<Hand>>);

struct Hand {
    copy: u64,
    part: u64,
    sculpt: Sculpt,
    guard: Guard,
    stroke: Option<Stroke>,
    seen: Seen,
}

/// How the part's triangles are among those of its object to look at.
struct Seen {
    /// The first of them.
    first: u32,
    /// From the part's own frame to the object's.
    place: Transform,
    /// What it was made from.
    paint: Option<Arc<Vec<Facet>>>,
    filament: usize,
    /// For a part painted with filaments: where the pieces of each triangle
    /// begin, and each piece's corners by how much of the triangle's they
    /// are.
    cut: Option<(Vec<u32>, Vec<[Vec3; 3]>)>,
}

/// A triangle of the object's mesh to look at, as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub triangle: u32,
    pub corners: [[f32; 3]; 3],
    /// The filament it prints in.
    pub mark: Mark,
    /// Whether no brush moves it.
    pub held: bool,
}

/// What the tool's panel says of a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub triangles: usize,
    /// Whether there is a flat side on the bed.
    pub on_bed: bool,
    /// Whether anything is painted over for protection.
    pub masked: bool,
    /// How long the edges are in the mean, in millimetres of the scene:
    /// where the brush is, or everywhere.
    pub edges: f64,
}

/// A triangle this much held is shown as such.
const HELD: f32 = 0.5;

impl Seen {
    /// Whether it is still how the part is among the others.
    fn still(&self, parts: &[Part], index: usize) -> bool {
        let part = &parts[index];
        let same = match (&self.paint, &part.paint) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && (self.first, self.filament, self.place)
            == (first(parts, index), part.filament, part.transform)
    }

    fn of(parts: &[Part], index: usize) -> Seen {
        let part = &parts[index];
        let cut = part.paint.as_ref().map(|paint| {
            // The pieces are in the order of the triangles, each of which
            // has one or more.
            let mut firsts = Vec::with_capacity(part.mesh.triangles.len() + 1);
            let mut cut = Vec::with_capacity(paint.len());
            firsts.push(0);
            for (k, piece) in paint.iter().enumerate() {
                let corners = piece.corners.map(|c| c.map(f64::from));
                let inside = |t: usize| {
                    (t < part.mesh.triangles.len())
                        .then(|| by_corners(part.mesh.triangle(t), corners))
                        .flatten()
                };
                let at = firsts.len() - 1;
                let (t, by) = (inside(at).map(|by| (at, by)))
                    .or_else(|| {
                        let next = at + 1..at + 1 + NEXT;
                        next.into_iter().find_map(|t| Some((t, inside(t)?)))
                    })
                    .unwrap_or((at, [[1.0 / 3.0; 3]; 3]));
                firsts.resize(t + 1, k as u32);
                cut.push(by);
            }
            firsts.resize(part.mesh.triangles.len() + 1, paint.len() as u32);
            (firsts, cut)
        });
        Seen {
            first: first(parts, index),
            place: part.transform,
            paint: part.paint.clone(),
            filament: part.filament,
            cut,
        }
    }

    /// The pieces of a triangle of the part.
    fn show(&self, sculpt: &Sculpt, triangle: u32, out: &mut Vec<Shown>) {
        let corners = sculpt.corners(triangle as usize);
        let held = held(sculpt, triangle);
        let mirrored = self.place.is_mirrored();
        let mut push = |at: u32, corners: [Vec3; 3]| {
            let [a, b, c] = corners.map(|c| self.place.apply(c).map(|c| c as f32));
            let filament = (self.paint.as_ref())
                .map(|paint| usize::from(paint[at as usize].filament))
                .filter(|filament| *filament > 0)
                .unwrap_or(self.filament);
            out.push(Shown {
                triangle: self.first + at,
                mark: printed_mark(filament),
                corners: if mirrored { [a, c, b] } else { [a, b, c] },
                held,
            });
        };
        let corners = corners.map(|c| c.map(f64::from));
        let Some((firsts, cut)) = &self.cut else {
            return push(triangle, corners);
        };
        let of = |k: usize| firsts[k] as usize..firsts[k + 1] as usize;
        for at in of(triangle as usize) {
            push(
                at as u32,
                cut[at]
                    .map(|by| std::array::from_fn(|k| (0..3).map(|c| by[c] * corners[c][k]).sum())),
            );
        }
    }
}

/// The first triangle of a part among those of its object to look at.
fn first(parts: &[Part], index: usize) -> u32 {
    (parts[..index].iter())
        .map(|part| match (&part.paint, part.kind) {
            (Some(paint), PartKind::Normal) => paint.len() as u32,
            _ => part.mesh.triangles.len() as u32,
        })
        .sum()
}

/// How far on the next triangle is looked for that a piece is of.
const NEXT: usize = 64;

/// The corners of a piece by how much of each corner of a triangle they
/// are; None if the piece is not of the triangle.
fn by_corners(triangle: [[f32; 3]; 3], piece: [Vec3; 3]) -> Option<[Vec3; 3]> {
    let [a, b, c] = triangle.map(|c| c.map(f64::from));
    let (u, v) = (sub(b, a), sub(c, a));
    let normal = cross(u, v);
    let area = dot(normal, normal);
    if area <= 0.0 {
        return None;
    }
    let by = piece.map(|p| {
        let w = sub(p, a);
        let second = dot(cross(w, v), normal) / area;
        let third = dot(cross(u, w), normal) / area;
        [1.0 - second - third, second, third]
    });
    // A thousandth of its size aside is rounding.
    let long = area.sqrt();
    let near = (1e-3 * long.sqrt() + 1e-5) * long;
    let of = |k: usize| {
        by[k].iter().all(|part| *part > -1e-3) && dot(sub(piece[k], a), normal).abs() <= near
    };
    (0..3).all(of).then_some(by)
}

impl Hands {
    fn lock(&self) -> MutexGuard<'_, Option<Hand>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The stroke drawn on along lines of sight. Answers what changed.
    pub fn draw(&self, rays: &[Ray], turned: bool) -> Vec<Shown> {
        let mut hand = self.lock();
        let Some(Hand {
            sculpt,
            stroke: Some(stroke),
            seen,
            ..
        }) = hand.as_mut()
        else {
            return Vec::new();
        };
        let mut changed: Vec<u32> = (rays.iter())
            .flat_map(|ray| stroke.draw(sculpt, *ray, turned))
            .collect();
        changed.sort_unstable();
        changed.dedup();
        shown(sculpt, seen, changed)
    }

    /// Where the brush is while a stroke is made.
    pub fn at(&self) -> Option<Vec3> {
        Some(self.lock().as_ref()?.stroke.as_ref()?.at())
    }

    /// The stroke taken back. Answers what had changed.
    pub fn take_back(&self) -> Vec<Shown> {
        let mut hand = self.lock();
        let Some(hand) = hand.as_mut() else {
            return Vec::new();
        };
        hand.stroke = None;
        let changed = hand.sculpt.drop_stroke();
        shown(&hand.sculpt, &hand.seen, changed)
    }

    /// Nothing is sculpted any more.
    pub fn close(&self) {
        *self.lock() = None;
    }
}

fn held(sculpt: &Sculpt, triangle: u32) -> bool {
    (sculpt.held(triangle as usize).iter()).all(|held| *held >= HELD)
}

fn shown(sculpt: &Sculpt, seen: &Seen, triangles: Vec<u32>) -> Vec<Shown> {
    let mut out = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        seen.show(sculpt, triangle, &mut out);
    }
    out
}

impl Model {
    /// The part taken in hand; what was painted over for protection stays
    /// as long as it has the same triangles.
    fn sculpt_hand<'a>(
        &self,
        bed: Option<&Bed>,
        hands: &'a Hands,
        (copy, part): (u64, u64),
        guard: Guard,
    ) -> Result<MutexGuard<'a, Option<Hand>>, Failure> {
        let (at, _) = self.copy_at(copy)?;
        let index = self.part_at(at, part)?;
        let (held, placed) = self.part_in(bed, copy, part)?;
        if held.kind != PartKind::Normal {
            return Err(refused("only a part that is printed can be sculpted"));
        }
        let mut hand = hands.lock();
        let mut last = hand.take();
        if last
            .as_ref()
            .is_none_or(|hand| !hand.sculpt.is(&held.mesh, &placed))
        {
            let sculpt = Sculpt::new(held.mesh.clone(), &placed)
                .ok_or_else(|| refused("the part is flattened to nothing"))?;
            let mut next = Hand {
                copy,
                part,
                sculpt,
                guard: Guard {
                    bed: true,
                    sharp: None,
                },
                stroke: None,
                seen: Seen::of(&self.objects[at].shape.parts, index),
            };
            if let Some(last) = last.filter(|last| last.part == part) {
                next.sculpt.follow(&last.sculpt);
                next.guard = last.guard;
            }
            last = Some(next);
        }
        let mut next = last.filter(|hand| hand.sculpt.is(&held.mesh, &placed));
        if let Some(next) = &mut next {
            (next.copy, next.part) = (copy, part);
            // The paint may be another on the same mesh.
            let parts = &self.objects[at].shape.parts;
            if !next.seen.still(parts, index) {
                next.seen = Seen::of(parts, index);
            }
            if next.guard != guard {
                next.sculpt.protect(guard.bed, guard.sharp);
                next.guard = guard;
            }
        }
        *hand = next;
        Ok(hand)
    }

    /// What there is to say of a part, with a brush of `radius` at a place.
    pub fn sculpt_state(
        &self,
        bed: Option<&Bed>,
        hands: &Hands,
        which: (u64, u64),
        guard: Guard,
        brush: Option<(Vec3, f64)>,
    ) -> Result<State, Failure> {
        let hand = self.sculpt_hand(bed, hands, which, guard)?;
        let sculpt = &hand.as_ref().ok_or_else(gone)?.sculpt;
        Ok(State {
            triangles: sculpt.mesh().triangles.len(),
            on_bed: sculpt.on_bed(),
            masked: sculpt.masked(),
            edges: (sculpt.edges(brush).or_else(|| sculpt.edges(None))).unwrap_or(0.0),
        })
    }

    /// The part's triangles no brush moves.
    pub fn sculpt_held(
        &self,
        bed: Option<&Bed>,
        hands: &Hands,
        which: (u64, u64),
        guard: Guard,
    ) -> Result<Vec<Shown>, Failure> {
        let hand = self.sculpt_hand(bed, hands, which, guard)?;
        let hand = hand.as_ref().ok_or_else(gone)?;
        let all = 0..hand.sculpt.mesh().triangles.len() as u32;
        let held = all.filter(|triangle| held(&hand.sculpt, *triangle));
        Ok(shown(&hand.sculpt, &hand.seen, held.collect()))
    }

    /// The brush pressed on a part. Answers what changed; None beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn sculpt_press(
        &self,
        bed: Option<&Bed>,
        hands: &Hands,
        which: (u64, u64),
        guard: Guard,
        how: Settings,
        (ray, forward): (Ray, Vec3),
        turned: bool,
    ) -> Result<Option<Vec<Shown>>, Failure> {
        let mut hand = self.sculpt_hand(bed, hands, which, guard)?;
        let hand = hand.as_mut().ok_or_else(gone)?;
        hand.sculpt.drop_stroke();
        let pressed = Stroke::press(&mut hand.sculpt, how, ray, forward, turned);
        Ok(pressed.map(|(stroke, changed)| {
            hand.stroke = Some(stroke);
            shown(&hand.sculpt, &hand.seen, changed)
        }))
    }

    /// The stroke let go of and put into the model. Answers the part it was
    /// made on; None if it moved nothing.
    pub fn sculpt_keep(
        &mut self,
        bed: Option<&Bed>,
        hands: &Hands,
    ) -> Result<Option<u64>, Failure> {
        let mut hand = hands.lock();
        let Some(hand) = hand.as_mut() else {
            return Ok(None);
        };
        if hand.stroke.take().is_none() {
            return Ok(None);
        }
        let (part, placed) = self.part_in(bed, hand.copy, hand.part)?;
        if !hand.sculpt.is(&part.mesh, &placed) {
            hand.sculpt.drop_stroke();
            return Err(refused("the part has another mesh now"));
        }
        let part = part.clone();
        if !hand.sculpt.keep() {
            return Ok(None);
        }
        let mesh = hand.sculpt.mesh().clone();
        self.set_edited(bed, (hand.copy, hand.part), mesh, &|made| {
            followed(&part, made)
        })?;
        Ok(Some(hand.part))
    }

    /// "Clear mask".
    pub fn sculpt_clear(
        &self,
        bed: Option<&Bed>,
        hands: &Hands,
        which: (u64, u64),
        guard: Guard,
    ) -> Result<(), Failure> {
        let mut hand = self.sculpt_hand(bed, hands, which, guard)?;
        hand.as_mut().ok_or_else(gone)?.sculpt.clear_mask();
        Ok(())
    }

    /// "Subdivide": every triangle of a part cut into four, and what is
    /// painted on it with it. Answers false where that makes too many.
    pub fn sculpt_subdivide(
        &mut self,
        bed: Option<&Bed>,
        (copy, part): (u64, u64),
    ) -> Result<bool, Failure> {
        let (held, _) = self.part_in(bed, copy, part)?;
        let Some(mesh) = subdivided(&held.mesh) else {
            return Ok(false);
        };
        let (held, mixed, mesh) = (held.clone(), self.mixed(), Arc::new(mesh));
        self.set_edited(bed, (copy, part), mesh.clone(), &|made| {
            let whole = MadeOf::whole(&held, Transform::IDENTITY);
            repainted_by(&[whole], made, &mixed, &|parts| in_four(&parts[0], &mesh))
        })?;
        Ok(true)
    }
}

/// How many triangles "Subdivide" makes at most.
pub const MOST: usize = MOST_TRIANGLES;

fn gone() -> Failure {
    refused("nothing is being sculpted")
}

/// A part's paint on its mesh with every triangle cut in four.
fn in_four(part: &Part, mesh: &Mesh) -> Paint {
    (PaintKind::ALL.into_iter())
        .filter_map(|kind| {
            let own = Painted::new(part, kind)?;
            let mut codes = Vec::new();
            for (&triangle, text) in &own.texts {
                let fours = 4 * triangle..4 * triangle + 4;
                let nodes = code::parse(text).unwrap_or_else(|| vec![Node::Leaf(0)]);
                let children: Vec<Vec<Node>> = match nodes[0] {
                    leaf @ Node::Leaf(_) => vec![vec![leaf]; 4],
                    // Cut as the mesh is: each piece has its own, the last
                    // one first.
                    Node::Split { sides: 3, .. } => {
                        let mut at = 1;
                        let mut children: Vec<_> = (0..4).map(|_| tree(&nodes, &mut at)).collect();
                        children.reverse();
                        children
                    }
                    Node::Split { .. } => {
                        let at = |place: [f64; 3]| own.at(place, triangle);
                        (fours.clone())
                            .map(|t| pieces(mesh.triangle(t as usize), &at, DEEPEST))
                            .collect()
                    }
                };
                codes.extend(
                    (fours.zip(children))
                        .filter(|(_, nodes)| nodes[..] != [Node::Leaf(0)])
                        .map(|(t, nodes)| (t, code::write(&nodes))),
                );
            }
            codes.sort_unstable();
            Some((kind, codes))
        })
        .collect()
}

/// The tree that begins at a node.
fn tree(nodes: &[Node], at: &mut usize) -> Vec<Node> {
    let first = *at;
    let mut open = 1usize;
    while open > 0 && *at < nodes.len() {
        open -= 1;
        if let Node::Split { sides, .. } = nodes[*at] {
            open += usize::from(sides) + 1;
        }
        *at += 1;
    }
    nodes[first..*at].to_vec()
}
