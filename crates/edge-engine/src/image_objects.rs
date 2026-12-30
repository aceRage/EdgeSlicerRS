//! The objects of "Image to object..." on the plates: added together, and
//! replaced together by those of "Edit image object"
//! (ImageToObjectDialog.cpp `i2o_add_objects`, `edit_image_object`).

use std::collections::BTreeMap;
use std::sync::Arc;

use edge_3mf::{ImageRecipe, ObjectKept, PartKind};
use edge_mesh::{Mesh, Transform};

use super::{Model, ModelObject, Part, Shape, fresh, refused};
use crate::{Bed, Failure};

/// The gap between objects added together, in mm.
const GAP: f64 = 8.0;

pub struct ImageObjectPart {
    pub name: String,
    pub mesh: Mesh,
    /// From 1; none follows the object.
    pub filament: Option<usize>,
}

/// An object to be added.
pub struct ImageObject {
    pub name: String,
    /// From 1; none for the default.
    pub filament: Option<usize>,
    pub parts: Vec<ImageObjectPart>,
    /// None for one that is not to be edited again: the fit test.
    pub recipe: Option<Arc<ImageRecipe>>,
}

/// The middle of an object's box, in its own coordinates.
fn middle(shape: &Shape) -> [f64; 3] {
    (shape.reach(&Transform::IDENTITY)).map_or([0.0; 3], |[low, high]| {
        std::array::from_fn(|k| (low[k] + high[k]) / 2.0)
    })
}

/// The object with no copy yet, its middle at `at`.
fn made(object: ImageObject, at: [f64; 3], kept: Option<&ObjectKept>) -> ModelObject {
    let default = object.filament.unwrap_or(1);
    let mut parts: Vec<Part> = (object.parts.into_iter())
        .map(|part| Part {
            kept: None,
            name: Some(part.name),
            kind: PartKind::Normal,
            filament: part.filament.unwrap_or(default),
            own_filament: part.filament,
            mesh: Arc::new(part.mesh),
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
        })
        .collect();
    let from = middle(&Shape::new(parts.clone()));
    for part in &mut parts {
        part.transform = Transform::translation(std::array::from_fn(|k| at[k] - from[k]));
    }
    let kept = kept.map_or_else(ObjectKept::made_here, ObjectKept::remade);
    ModelObject {
        id: fresh(),
        shape: Shape::new(parts),
        name: object.name,
        filament: object.filament,
        copies: Vec::new(),
        kept: Some(Arc::new(kept.with_image_recipe(object.recipe))),
    }
}

impl Model {
    fn may_be_added(&self, objects: &[ImageObject]) -> Result<(), Failure> {
        let empty = |object: &ImageObject| {
            object.parts.is_empty() || (object.parts.iter()).any(|p| p.mesh.triangles.is_empty())
        };
        if objects.is_empty() || objects.iter().any(empty) {
            return Err(refused("The object could not be created."));
        }
        Ok(())
    }

    /// Stands an object beside the box of the one before it, or at the free
    /// place nearest the middle of the plate. Answers its copy.
    fn seat_beside(
        &mut self,
        bed: Option<&Bed>,
        plate: usize,
        mut object: ModelObject,
        before: Option<u64>,
    ) -> u64 {
        let width =
            (object.shape.reach(&Transform::IDENTITY)).map_or(0.0, |[low, high]| high[0] - low[0]);
        let near = before
            .and_then(|copy| self.copy_at(copy).ok())
            .and_then(|(at, copy)| self.objects[at].copies[copy].reach)
            .map(|[low, high]| (high[0] + GAP + width / 2.0, (low[1] + high[1]) / 2.0));
        let shape = object.shape.clone();
        let copy = self.seat(
            (bed, plate),
            &shape,
            Transform::IDENTITY,
            near,
            true,
            &mut Vec::new(),
        );
        let id = copy.id;
        object.copies.push(copy);
        self.objects.push(object);
        id
    }

    /// Adds the objects to a plate (the first when none is named), the
    /// first at the free place nearest its middle, each next one beside it.
    /// Answers their copies.
    pub fn add_image_objects(
        &mut self,
        bed: Option<&Bed>,
        plate: Option<u32>,
        objects: Vec<ImageObject>,
    ) -> Result<Vec<u64>, Failure> {
        self.may_be_added(&objects)?;
        let plate = match plate {
            Some(id) => self
                .plate_index(id)
                .ok_or_else(|| refused(format!("there is no plate {id}")))?,
            None => 0,
        };
        self.settle(bed);
        let mut added: Vec<u64> = Vec::new();
        for object in objects {
            let object = made(object, [0.0; 3], None);
            let copy = self.seat_beside(bed, plate, object, added.last().copied());
            added.push(copy);
        }
        Ok(added)
    }

    /// The objects that were made together with this one, itself among
    /// them, by their places in the group; none for one that was not made
    /// of a picture. A copy has the group of what it is a copy of: the
    /// second base goes with the second lid, and a copy of a lid alone with
    /// no base.
    pub fn image_group(&self, object: u64) -> Result<BTreeMap<u32, u64>, Failure> {
        let at = self.object_at(object)?;
        let mut group = BTreeMap::new();
        let Some(recipe) = self.objects[at].image_recipe() else {
            return Ok(group);
        };
        let like = |other: &ModelObject| {
            (other.image_recipe())
                .filter(|other| other.group == recipe.group)
                .map(|other| other.index)
        };
        let rank = (self.objects[..at].iter())
            .filter(|other| like(other) == Some(recipe.index))
            .count();
        let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
        for other in &self.objects {
            let Some(index) = like(other) else { continue };
            let count = seen.entry(index).or_default();
            if *count == rank {
                group.insert(index, other.id);
            }
            *count += 1;
        }
        Ok(group)
    }

    /// Puts other objects in the place of one of a picture and of those made
    /// with it: each has the middle, the copies and the settings of the one
    /// of its place in the group, and stands on the bed. One that there was
    /// none of is added beside them, one there is none of any more goes.
    /// Answers the copies of what is there now.
    pub fn replace_image_objects(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        objects: Vec<ImageObject>,
    ) -> Result<Vec<u64>, Failure> {
        self.may_be_added(&objects)?;
        let group = self.image_group(object)?;
        if group.is_empty() {
            return Err(refused("the object was not made of a picture"));
        }
        self.settle(bed);
        let plate = (self.objects[self.object_at(object)?].copies.first())
            .and_then(|copy| self.plate_of(copy.id))
            .unwrap_or(0);
        // Those there is no new one of. One that has no place of its own
        // takes one of theirs.
        let mut spare: Vec<u64> = (group.range(objects.len() as u32..))
            .map(|(_, id)| *id)
            .collect();
        let mut now: Vec<u64> = Vec::new();
        let mut added = Vec::new();
        for (index, object) in (0..).zip(objects) {
            let Some(id) = group.get(&index).copied().or_else(|| spare.pop()) else {
                added.push(object);
                continue;
            };
            let at = self.object_at(id)?;
            let old = &self.objects[at];
            let new = made(object, middle(&old.shape), old.kept.as_deref());
            let held = &mut self.objects[at];
            (held.name, held.filament, held.kept) = (new.name, new.filament, new.kept);
            let (parts, ids) = (new.shape.parts.clone(), new.shape.ids.clone());
            now.extend(held.copies.iter().map(|copy| copy.id));
            self.reshape(bed, at, parts, ids);
        }
        let gone: Vec<u64> = (spare.iter())
            .filter_map(|id| self.object_at(*id).ok())
            .flat_map(|at| self.objects[at].copies.iter().map(|copy| copy.id))
            .collect();
        self.remove(bed, &gone)?;
        for object in added {
            let object = made(object, [0.0; 3], None);
            let copy = self.seat_beside(bed, plate, object, now.last().copied());
            now.push(copy);
        }
        Ok(now)
    }
}
