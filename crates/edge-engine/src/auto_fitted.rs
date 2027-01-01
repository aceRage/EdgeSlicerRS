//! "Auto-Fit Assembly" (Plater.cpp `ultra_auto_assemble`): the largest of
//! the objects stays, each other is put to it by the faces, holes, shafts
//! or balls that go together best (`edge_measure::auto_fit`), and they are
//! assembled.

use edge_3mf::PartKind;
use edge_measure::auto_fit::{Fittings, fit, fittings};
use edge_mesh::{Mesh, Transform};

use super::{Bed, Model, refused};
use crate::Failure;

/// What "Auto-Fit Assembly" did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoFitted {
    /// The copy of the object made; none when nothing fitted.
    pub made: Option<u64>,
    /// The name of the object the others were put to.
    pub onto: String,
    /// How many were put to it, and how many had nothing that goes with it.
    pub fitted: usize,
    pub skipped: usize,
}

impl Model {
    /// Puts objects together, the first copy named of each. One that has
    /// nothing to go by is left where it is, an object of its own: the
    /// reference says it was skipped but assembles it all the same.
    pub fn auto_fit(&mut self, bed: Option<&Bed>, copies: &[u64]) -> Result<AutoFitted, Failure> {
        let mut found: Vec<(usize, u64)> = Vec::new();
        for copy in copies {
            let (at, _) = self.copy_at(*copy)?;
            if self.objects[at].is_cut() {
                return Err(refused("an object made by a cut cannot be assembled"));
            }
            if !found.iter().any(|(held, _)| *held == at) {
                found.push((at, *copy));
            }
        }
        if found.len() < 2 {
            return Err(refused("two objects or more are needed"));
        }
        found.sort_unstable();
        self.settle(bed);
        let size = |model: &Model, copy: u64| {
            let reach = model.in_scene(bed, copy).and_then(|(_, reach)| reach);
            reach.map_or(0.0, |[low, high]| {
                (0..3).map(|k| high[k] - low[k]).product::<f64>()
            })
        };
        let mut largest = (found[0], size(self, found[0].1));
        for one in &found[1..] {
            let size = size(self, one.1);
            if size > largest.1 {
                largest = (*one, size);
            }
        }
        let ((target, fixed), _) = largest;
        let onto = self.objects[target].name().to_owned();
        let mut standing = self.fittings_of(bed, target, fixed);
        let mut together = vec![fixed];
        for (at, copy) in found.iter().filter(|(at, _)| *at != target) {
            let Some(put) = fit(&mut standing, &self.fittings_of(bed, *at, *copy)) else {
                continue;
            };
            let Some((scene, _)) = self.in_scene(bed, *copy) else {
                continue;
            };
            self.stand_just_there(bed, *copy, scene.then(&put));
            together.push(*copy);
        }
        let fitted = together.len() - 1;
        let made = match fitted {
            0 => None,
            _ => Some(self.assemble(bed, &together)?),
        };
        Ok(AutoFitted {
            made,
            onto,
            fitted,
            skipped: found.len() - 1 - fitted,
        })
    }

    /// What the printed parts of an object have to be put together by, as
    /// one of its copies stands.
    fn fittings_of(&self, bed: Option<&Bed>, at: usize, copy: u64) -> Fittings {
        let scene = self
            .in_scene(bed, copy)
            .map_or(Transform::IDENTITY, |(scene, _)| scene);
        let mut mesh = Mesh::default();
        for part in &self.objects[at].shape.parts {
            if part.kind == PartKind::Normal {
                mesh.append(&part.mesh, &part.transform.then(&scene));
            }
        }
        fittings(&mesh)
    }
}
