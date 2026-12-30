//! Objects made one ("Assemble" of several objects, GUI_ObjectList.cpp
//! `merge(true)`; "Merge parts" of the Assemble tool), and "Auto-Drop":
//! whether an object goes back to the bed after each move (AutoDrop.cpp).

use std::sync::Arc;

use edge_3mf::ObjectKept;
use edge_mesh::Transform;

use super::{Bed, Model, ModelCopy, ModelObject, Shape, fresh, refused};
use crate::Failure;

impl ModelObject {
    /// "Auto-Drop": whether it is stood on the bed after each move.
    pub fn auto_drop(&self) -> bool {
        !(self.kept.as_ref()).is_some_and(|kept| kept.keeps_height)
    }

    pub(super) fn keep_height(&mut self, keeps: bool) {
        if self.auto_drop() != keeps {
            return;
        }
        let mut kept = self.kept.as_deref().cloned().unwrap_or_default();
        kept.keeps_height = keeps;
        self.kept = Some(Arc::new(kept));
    }
}

/// What stands at least this high over the bed floats (AutoDrop.hpp
/// `AUTO_DROP_FLOATING_Z`).
pub(super) const FLOATING: f64 = 0.05;

impl Model {
    /// Sets "Auto-Drop" of objects (Selection.cpp `set_auto_drop`): with it
    /// on again, what hangs over the bed comes down as after a move; what
    /// is sunk into it stays so.
    pub fn set_auto_drop(
        &mut self,
        bed: Option<&Bed>,
        objects: &[u64],
        on: bool,
    ) -> Result<(), Failure> {
        let found = (objects.iter())
            .map(|object| self.object_at(*object))
            .collect::<Result<Vec<_>, _>>()?;
        self.settle(bed);
        for at in found {
            self.objects[at].keep_height(!on);
            if on {
                let copies: Vec<u64> = (self.objects[at].copies.iter())
                    .map(|copy| copy.id)
                    .collect();
                for copy in copies {
                    if let Some((scene, _)) = self.in_scene(bed, copy) {
                        self.stand_in_scene(bed, copy, scene);
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether splitting an object into objects would bring a piece of it
    /// down that stood in the air (AutoDrop.cpp
    /// `split_needs_auto_drop_question`): a person is asked first.
    pub fn split_drops(&self, bed: Option<&Bed>, object: u64) -> bool {
        let floats = |model: &Self, copy: u64| {
            (model.in_scene(bed, copy).and_then(|(_, reach)| reach))
                .is_some_and(|[low, _]| low[2] >= FLOATING)
        };
        let Ok(at) = self.object_at(object) else {
            return false;
        };
        let mut whole = self.clone();
        self.objects[at].auto_drop()
            && (whole.split_in_place(bed, object))
                .is_ok_and(|(made, _)| made.iter().any(|copy| floats(&whole, *copy)))
    }

    /// [`Model::split_to_objects`] with "Auto-Drop" off for the pieces, so
    /// that each stays at its height ("Disable Auto-Drop to preserve Z
    /// positioning?", Plater.cpp `split_object`).
    pub fn split_in_place(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
    ) -> Result<(Vec<u64>, bool), Failure> {
        let mut split = self.clone();
        split.set_auto_drop(bed, &[object], false)?;
        let made = split.split_to_objects(bed, object)?;
        *self = split;
        Ok(made)
    }

    /// Stands a copy just where a tool put it on purpose: into the bed, or
    /// over it, and then its object's "Auto-Drop" goes off (Plater.cpp
    /// `turn_off_auto_drop_after_lift`). Answers whether it did.
    pub(super) fn stand_lifted(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        scene: Transform,
    ) -> Result<bool, Failure> {
        if scene.rows.iter().flatten().any(|value| !value.is_finite()) {
            return Err(refused("that would put the object out of reach"));
        }
        let (at, _) = self.copy_at(copy)?;
        let object = &mut self.objects[at];
        let lifted = object.auto_drop()
            && (object.shape.reach(&scene)).is_some_and(|[low, _]| low[2] > 1e-4);
        if lifted {
            object.keep_height(true);
        }
        self.stand_just_there(bed, copy, scene);
        Ok(lifted)
    }

    /// Makes one object of several copies ("Assemble the selected objects
    /// to an object with multiple parts"): every part of each stays where
    /// it stands and prints in what it printed in; of the objects' own
    /// settings and height ranges the first one's hold where two have the
    /// same; the copies named are taken away. It stands on the bed, unless
    /// "Auto-Drop" is off for all of them (`merged_auto_drop`). Answers the
    /// new copy.
    pub fn assemble(&mut self, bed: Option<&Bed>, copies: &[u64]) -> Result<u64, Failure> {
        // In the order of the objects, as the reference's list has them.
        let mut found = (copies.iter())
            .map(|copy| self.copy_at(*copy).map(|at| (at, *copy)))
            .collect::<Result<Vec<_>, _>>()?;
        found.sort_unstable();
        found.dedup();
        if found.len() < 2 {
            return Err(refused("two objects or more are needed"));
        }
        // `has_selected_cut_object`.
        if (found.iter()).any(|((at, _), _)| self.objects[*at].is_cut()) {
            return Err(refused("an object made by a cut cannot be assembled"));
        }
        self.settle(bed);
        let gone = || refused("the object is squashed flat");
        let ((_, first), mut list) = (found[0], Vec::new());
        let plate = self.plate_of(first);
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for ((at, _), copy) in &found {
            let (scene, reach) = self.in_scene(bed, *copy).ok_or_else(gone)?;
            if let Some([from, to]) = reach {
                for k in 0..2 {
                    low[k] = low[k].min(from[k]);
                    high[k] = high[k].max(to[k]);
                }
            }
            let object = &self.objects[*at];
            list.extend(object.parts_standing(&scene));
        }
        // Its own coordinates about the middle of its foot.
        let middle = [0, 1].map(|k| match low[k].is_finite() {
            true => (low[k] + high[k]) / 2.0,
            false => 0.0,
        });
        let back = Transform::translation([-middle[0], -middle[1], 0.0]);
        for part in &mut list {
            part.transform = part.transform.then(&back);
        }
        // Printed parts first, as `sort_volumes` has them; each kind keeps
        // its order.
        list.sort_by_key(|part| part.kind != super::PartKind::Normal);
        let mut sources: Vec<usize> = found.iter().map(|((at, _), _)| *at).collect();
        sources.dedup();
        let kept: Vec<&ObjectKept> = (sources.iter())
            .filter_map(|at| self.objects[*at].kept.as_deref())
            .collect();
        let mut kept = ObjectKept::assembled(&kept);
        kept.keeps_height = !sources.iter().any(|at| self.objects[*at].auto_drop());
        let copy = fresh();
        let shape = Shape::new(list);
        self.objects.push(ModelObject {
            id: fresh(),
            name: "Assembly".into(),
            filament: None,
            copies: vec![ModelCopy {
                id: copy,
                world: Transform::IDENTITY,
                local: Transform::IDENTITY,
                // As one that stands on the bed.
                reach: None,
                printable: true,
            }],
            shape,
            kept: Some(Arc::new(kept)),
        });
        self.assign(copy, plate);
        self.stand_in_scene(
            bed,
            copy,
            Transform::translation([middle[0], middle[1], 0.0]),
        );
        let gone: Vec<u64> = found.into_iter().map(|(_, copy)| copy).collect();
        self.remove(bed, &gone)?;
        Ok(copy)
    }
}
