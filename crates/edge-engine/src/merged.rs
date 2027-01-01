//! "Merge into Single Part" (GUI_ObjectList.cpp `merge_volumes`, Plater.cpp
//! `merge`, Model.cpp `ModelObject::merge_volumes`) and "Invalidate cut
//! info" (GUI_ObjectList.cpp `invalidate_cut_info_for_object`).

use std::sync::Arc;

use edge_3mf::{Part, PartKind};

use super::{Bed, Model, ModelObject, Shape, cut, fresh, refused};
use crate::Failure;

impl ModelObject {
    /// Of the part at `at`, when it is a modifier: whether it names a
    /// filament to print in, and whether "Override paint" is on
    /// (GUI_Factories.cpp `append_menu_item_override_paint`).
    pub fn overrides_paint(&self, at: usize) -> Option<(bool, bool)> {
        let part = (self.shape.parts.get(at)).filter(|part| part.kind == PartKind::Modifier)?;
        let own = part.settings();
        let on = (own.iter()).any(|(key, value)| key == "override_paint" && value == "1");
        let names = crate::features::names_filament(part.own_filament, &own);
        Some((names, on))
    }
}

impl Model {
    /// Whether "Merge into Single Part" can be done to these parts of an
    /// object: two or more of one type, of an object that was not cut.
    pub fn merges(&self, object: u64, parts: &[u64]) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let list = &self.objects[at].shape.parts;
        Ok(!self.objects[at].is_cut()
            && found.len() > 1
            && (found.iter()).all(|index| list[*index].kind == list[found[0]].kind))
    }

    /// Makes parts of an object one part, "Merged Parts": their meshes side
    /// by side where they stood, what is painted on them kept, with the
    /// settings and the filament of the last of them, before the object's
    /// other parts of its type, as the reference sorts it. Answers its
    /// number.
    ///
    /// Where this differs, on purpose: the reference puts the result in a
    /// new object at the end of the list and drops the brim ears; here the
    /// object stays the one it was, in its place, its ears with it, as its
    /// outline does not change.
    pub fn merge_parts(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
    ) -> Result<u64, Failure> {
        if !self.merges(object, parts)? {
            return Err(refused(
                "two parts or more of one type are needed, of an object that was not cut",
            ));
        }
        self.settle(bed);
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let shape = self.objects[at].shape.clone();
        let chosen: Vec<&Part> = found.iter().map(|index| &shape.parts[*index]).collect();
        let (kind, last) = (chosen[0].kind, chosen[chosen.len() - 1]);
        let mut made = cut::merge_parts(&chosen, last, Some("Merged Parts".into()), &self.mixed());
        // It is no longer the text or the drawing it was made of.
        (made.text, made.svg) = (None, None);
        let id = fresh();
        let mut list: Vec<(Part, u64)> = (shape.parts.iter().cloned())
            .zip(shape.ids.iter().copied())
            .enumerate()
            .filter(|(index, _)| !found.contains(index))
            .map(|(_, held)| held)
            .collect();
        let place = (list.iter())
            .position(|(part, _)| part.kind == kind)
            .unwrap_or_else(|| found[0].min(list.len()));
        list.insert(place, (made, id));
        let (mut list, ids): (Vec<Part>, Vec<u64>) = list.into_iter().unzip();
        if kind == PartKind::Normal {
            self.last_part_to_object(at, &mut list);
        }
        self.reshape(bed, at, list, ids);
        Ok(id)
    }

    /// Makes the pieces of the cut an object is of plain objects: they are
    /// no longer each other's halves, their connectors are parts like any
    /// other, and the cut can no longer be edited.
    pub fn forget_cut(&mut self, object: u64) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let cut = (self.objects[at].cut()).ok_or_else(|| refused("the object was not cut"))?;
        for object in &mut self.objects {
            if object.cut() != Some(cut) {
                continue;
            }
            if let Some(kept) = &object.kept {
                object.kept = Some(Arc::new(kept.with_cut_id(None).with_recipe(None)));
            }
            let mut parts = object.shape.parts.clone();
            let mut connected = false;
            for part in &mut parts {
                if let Some(kept) = part
                    .kept
                    .as_deref()
                    .filter(|kept| kept.connector().is_some())
                {
                    part.kept = Some(Arc::new(kept.without_connector()));
                    connected = true;
                }
            }
            if connected {
                object.shape = Shape::keeping(parts, object.shape.ids.clone());
            }
        }
        Ok(())
    }
}
