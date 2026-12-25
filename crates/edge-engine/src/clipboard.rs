//! Copying objects, or parts of one, to paste them into this model or
//! another (Selection.cpp `copy_to_clipboard`,
//! `paste_objects_from_clipboard`, `paste_volumes_from_clipboard`).

use std::cell::Cell;
use std::sync::Arc;

use edge_mesh::Transform;

use super::{Model, ModelObject, Shape, fresh, refused};
use crate::{Bed, Failure};

/// What was copied, as it was then: what happens to the objects it was
/// copied from, or to their project, is nothing to it.
#[derive(Clone, Debug)]
pub struct Copied {
    /// In a model of its own: an object for each copy, or the object the
    /// parts are of with those alone.
    model: Model,
    /// The plate each of the copies stood on, by its place among them.
    stood: Vec<Option<usize>>,
    /// The whole object they are of, when it is parts.
    parts_of: Option<Box<ModelObject>>,
}

impl Copied {
    /// Whether it is parts, which are pasted into an object.
    pub fn is_parts(&self) -> bool {
        self.parts_of.is_some()
    }

    /// The names of the objects, or of the parts.
    pub fn names(&self) -> Vec<String> {
        if self.is_parts() {
            let parts = self.model.objects.iter().flat_map(|held| &held.shape.parts);
            return parts
                .map(|part| part.name.clone().unwrap_or_default())
                .collect();
        }
        (self.model.objects.iter())
            .map(|object| object.name.clone())
            .collect()
    }

    /// For a project of `count` filaments: what is given or painted with one
    /// there is not goes to the first, as for objects brought in from a file
    /// ([`Model::fit_settings`]). Answers the highest filament asked for,
    /// when there are not that many, and the names of what asked for one
    /// there is not: the objects, or the parts together.
    pub fn fit_filaments(&mut self, count: usize) -> Option<(usize, Vec<String>)> {
        let mut most = 0;
        let mut names = Vec::new();
        for object in std::mem::take(&mut self.model.objects) {
            let highest = Cell::new(0);
            let mut one = self.model.alone(vec![object]);
            one.renumber_objects(&|filament| {
                highest.set(highest.get().max(filament));
                if filament > count { 1 } else { filament }
            });
            if highest.get() > count {
                names.extend(one.objects.iter().map(|object| object.name.clone()));
            }
            most = most.max(highest.get());
            self.model.objects.append(&mut one.objects);
        }
        if self.is_parts() && !names.is_empty() {
            names = self.names();
        }
        (most > count).then_some((most, names))
    }
}

/// How something is turned and sized, wherever it stands.
fn turned(place: &Transform) -> Transform {
    let mut turned = *place;
    turned.rows[3] = [0.0; 3];
    turned
}

fn same(a: &Transform, b: &Transform) -> bool {
    let (a, b) = (a.rows.iter().flatten(), b.rows.iter().flatten());
    a.zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

/// Whether two objects are of the same mesh: one a clone of the other, or
/// both read from the same object of the same file.
fn alike(a: &ModelObject, b: &ModelObject) -> bool {
    let first = |object: &ModelObject| {
        let part = object.shape.parts.first()?;
        let source = part.kept.as_deref().and_then(|kept| kept.source());
        Some((
            part.mesh.clone(),
            source.map(|source| (source.file, source.of)),
        ))
    };
    let (Some((a, from)), Some((b, other))) = (first(a), first(b)) else {
        return false;
    };
    Arc::ptr_eq(&a, &b) || (from.is_some() && from == other)
}

impl Model {
    /// Copies some copies of objects ("Copy", "Cut"), each an object of its
    /// own when it is pasted, in the order of the object list.
    pub fn copy_out(&self, bed: Option<&Bed>, copies: &[u64]) -> Result<Copied, Failure> {
        let mut from = self.clone();
        from.settle(bed);
        let mut at = (copies.iter())
            .map(|copy| from.copy_at(*copy))
            .collect::<Result<Vec<_>, _>>()?;
        if at.is_empty() {
            return Err(refused("nothing was named to copy"));
        }
        at.sort_unstable();
        at.dedup();
        let held = |&(object, copy): &(usize, usize)| {
            let object = &from.objects[object];
            ModelObject {
                copies: vec![object.copies[copy].clone()],
                ..object.clone()
            }
        };
        let objects: Vec<ModelObject> = at.iter().map(held).collect();
        Ok(Copied {
            stood: (objects.iter())
                .map(|object| from.plate_of(object.copies[0].id))
                .collect(),
            model: from.alone(objects),
            parts_of: None,
        })
    }

    /// Copies parts of the object of a copy, as they stand in that copy.
    pub fn copy_parts_out(
        &self,
        bed: Option<&Bed>,
        copy: u64,
        parts: &[u64],
    ) -> Result<Copied, Failure> {
        let mut from = self.clone();
        from.settle(bed);
        let (object, at) = from.copy_at(copy)?;
        let mut found = from.parts_at(object, parts)?;
        found.sort_unstable();
        let object = &from.objects[object];
        let list = found.iter().map(|part| object.shape.parts[*part].clone());
        let ids = found.iter().map(|part| object.shape.ids[*part]);
        let held = ModelObject {
            shape: Shape::keeping(list.collect(), ids.collect()),
            copies: vec![object.copies[at].clone()],
            ..object.clone()
        };
        Ok(Copied {
            stood: Vec::new(),
            parts_of: Some(Box::new(object.clone())),
            model: from.alone(vec![held]),
        })
    }

    /// A model of these objects of this one and nothing else, but for the
    /// pictures their parts are laid by.
    fn alone(&self, objects: Vec<ModelObject>) -> Model {
        Model {
            path: self.path.clone(),
            objects,
            kept: self.kept.clone(),
            ..Model::default()
        }
    }

    /// Pastes objects on a plate, the first when none is named: each at the
    /// free place nearest where it stood, when it was copied from the plate
    /// of that number, else nearest the middle. Answers the new copies.
    pub fn paste(
        &mut self,
        bed: Option<&Bed>,
        copied: &Copied,
        plate: Option<u32>,
    ) -> Result<Vec<u64>, Failure> {
        if copied.is_parts() {
            return Err(refused("parts are pasted into an object"));
        }
        let onto = match plate {
            Some(id) => Some(
                self.plate_index(id)
                    .ok_or_else(|| refused(format!("there is no plate {id}")))?,
            ),
            None => None,
        };
        self.settle(bed);
        let onto = onto.unwrap_or(0);
        let mut added = Vec::new();
        for (object, stood) in copied.model.objects.iter().zip(&copied.stood) {
            let near = (object.copies[0].reach)
                .filter(|_| *stood == Some(onto))
                .map(|[low, high]| ((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0));
            added.push(self.stand_new(bed, object.clone(), onto, near));
        }
        self.bring_pictures(&copied.model);
        Ok(added)
    }

    /// Adds an object of one copy, at the free place on a plate nearest
    /// `near`, or its middle. Its height is kept: under the bed when it was
    /// sunk, over it with "Auto-Drop" off. Answers the new copy.
    pub(super) fn stand_new(
        &mut self,
        bed: Option<&Bed>,
        object: ModelObject,
        plate: usize,
        near: Option<(f64, f64)>,
    ) -> u64 {
        let held = &object.copies[0];
        let mut copy = self.seat(
            (bed, plate),
            &object.shape,
            held.local,
            near,
            held.printable,
            &mut Vec::new(),
        );
        if let Some([low, _]) = object.shape.reach(&held.local) {
            copy.raise(if object.auto_drop() {
                low[2].min(0.0)
            } else {
                low[2]
            });
        }
        let id = copy.id;
        self.objects.push(ModelObject {
            id: fresh(),
            copies: vec![copy],
            ..object
        });
        id
    }

    /// Pastes parts into the object of a copy: where they are in the object
    /// they were copied from, when it is the same or one like it, turned and
    /// sized alike; else together beside the copy, as large and turned as
    /// they stood. Answers the new parts' numbers.
    pub fn paste_parts(
        &mut self,
        bed: Option<&Bed>,
        copied: &Copied,
        copy: u64,
    ) -> Result<Vec<u64>, Failure> {
        let (Some(of), Some(from)) = (&copied.parts_of, copied.model.objects.first()) else {
            return Err(refused("what was copied is not parts of an object"));
        };
        self.settle(bed);
        let (at, held) = self.copy_at(copy)?;
        let was = turned(&from.copies[0].local);
        let object = &self.objects[at];
        let stays = same(&was, &turned(&object.copies[held].local))
            && (of.id == object.id || alike(of, object));
        let place = if stays {
            Transform::IDENTITY
        } else {
            let mut reach = [[f64::MAX; 3], [f64::MIN; 3]];
            for part in &from.shape.parts {
                let stood = part.transform.then(&was);
                for vertex in &part.mesh.vertices {
                    let point = stood.apply(vertex.map(f64::from));
                    for axis in 0..3 {
                        reach[0][axis] = reach[0][axis].min(point[axis]);
                        reach[1][axis] = reach[1][axis].max(point[axis]);
                    }
                }
            }
            let [low, high] = reach;
            let size = std::array::from_fn(|axis| high[axis] - low[axis]);
            let middle: [f64; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0);
            was.then(&Transform::translation(middle.map(|v| -v)))
                .then(&self.beside(bed, copy, size)?)
        };
        let object = &self.objects[at];
        let filament = object.default_filament();
        let shape = object.shape.clone();
        let (mut list, mut ids) = (shape.parts.clone(), shape.ids.clone());
        let mut made = Vec::new();
        for part in &from.shape.parts {
            let mut part = part.clone();
            part.transform = part.transform.then(&place);
            part.filament = part.own_filament.unwrap_or(filament);
            list.push(part);
            made.push(fresh());
        }
        ids.extend(&made);
        self.reshape(bed, at, list, ids);
        self.bring_pictures(&copied.model);
        Ok(made)
    }
}
