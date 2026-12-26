//! "Show Center of Mass" (GLCanvas3D.cpp `CenterOfMass`): what each plate,
//! object, piece and support weighs, where its centre of mass is and how
//! hard it is to turn, of the model as it stands and of a print.

use std::collections::HashMap;
use std::sync::Arc;

use edge_engine::mass::{self, Of, Piece, Sum};
use edge_engine::{Mesh, PartKind, Transform};
use serde_json::{Value, json};

use super::{Session, lock, settings::items::global, whole};

/// This module's calls.
pub(super) const JSON: &[&str] = &["model_masses", "print_masses"];

/// How many slabs an object of several parts is cut into.
const SLABS: usize = 500;

/// One printed or cut out part of an object, as its material was summed.
#[derive(Clone, Debug)]
struct Part {
    mesh: Arc<Mesh>,
    placed: Transform,
    /// None for one that is cut out.
    density: Option<f64>,
}

impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.mesh, &other.mesh)
            && (self.placed, self.density) == (other.placed, other.density)
    }
}

impl Part {
    /// Its solid where it stands in the object.
    fn standing(&self) -> Mesh {
        let mut there = Mesh::default();
        there.append(&self.mesh, &self.placed);
        there
    }
}

/// What an object holds in its own coordinates.
#[derive(Debug)]
pub(super) struct Held {
    parts: Vec<Part>,
    whole: Sum,
    /// Its pieces, of an object of several parts or with some cut out.
    pieces: Option<Vec<Piece>>,
}

impl Held {
    fn of(parts: Vec<Part>) -> Result<Self, String> {
        let solid: Vec<(Mesh, f64)> = (parts.iter())
            .filter_map(|part| Some((part.standing(), part.density?)))
            .collect();
        let gone: Vec<Mesh> = (parts.iter())
            .filter(|part| part.density.is_none())
            .map(Part::standing)
            .collect();
        let mut whole = Sum::default();
        let pieces = if solid.len() > 1 || (!solid.is_empty() && !gone.is_empty()) {
            let pieces = mass::of_parts(&solid, &gone, SLABS).map_err(|error| error.to_string())?;
            pieces.iter().for_each(|piece| whole.add(&piece.sum));
            Some(pieces)
        } else {
            for (mesh, density) in &solid {
                whole.add(&mass::of_mesh(mesh, *density));
            }
            None
        };
        Ok(Self {
            parts,
            whole,
            pieces,
        })
    }
}

/// What was summed of the objects of each project, until they change.
pub(super) type Store = HashMap<(u32, u64), Arc<Held>>;

/// A sum as the page is told it: in g and mm³.
fn told(sum: &Sum) -> Value {
    json!({
        "grams": sum.mass / 1000.0,
        "volume": sum.volume,
        "centre": sum.centre(),
        "inertia": sum.inertia(),
    })
}

impl Session {
    /// `model_masses {project}`: `markers`, one for each copy that prints,
    /// for each piece of a copy that is in several (`copy`), and for each
    /// plate of what stands on it (`plate`): its `kind`, `whole`, whether
    /// it is an `assembly`, and the box it fills (`low`, `high`), all in
    /// the scene's coordinates.
    fn model_masses(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (settings, _) = global(self, stage.id)?;
        let densities = settings
            .floats("filament_density")
            .ok()
            .flatten()
            .unwrap_or_default();
        let density = |filament: usize| {
            (densities.get(filament.saturating_sub(1)).copied().flatten())
                .filter(|own| *own > 0.0)
                .unwrap_or(mass::USUAL_DENSITY)
        };
        let Some(file) = &stage.file else {
            return Ok(json!({ "markers": [] }));
        };
        let bed = stage.bed();
        let settle = self.settle(&stage);
        let settled = Transform::translation(settle);
        let (mut objects, mut pieces) = (Vec::new(), Vec::new());
        let mut plates = std::collections::BTreeMap::<usize, (Sum, [[f64; 3]; 2])>::new();
        for object in file.model.objects() {
            let parts: Vec<Part> = (object.shape().parts().iter())
                .filter(|part| matches!(part.kind, PartKind::Normal | PartKind::Negative))
                .map(|part| Part {
                    mesh: part.mesh.clone(),
                    placed: part.transform,
                    density: (part.kind == PartKind::Normal)
                        .then(|| density(file.model.part_filament(object, part))),
                })
                .collect();
            let key = (stage.id, object.id());
            let before = lock(&self.masses).get(&key).cloned();
            let held = match before.filter(|held| held.parts == parts) {
                Some(held) => held,
                None => {
                    let held = Arc::new(Held::of(parts)?);
                    lock(&self.masses).insert(key, held.clone());
                    held
                }
            };
            for copy in object.copies() {
                let id = copy.id();
                let Some((place, Some([low, high]))) = file.model.in_scene(bed.as_ref(), id) else {
                    continue;
                };
                let place = place.then(&settled);
                let sum = held.whole.placed(&place);
                if sum.mass <= 0.0 {
                    continue;
                }
                let [low, high]: [[f64; 3]; 2] = [low, high]
                    .map(|corner| std::array::from_fn(|axis| corner[axis] + settle[axis]));
                objects.push(json!({
                    "kind": "object", "copy": id, "assembly": held.pieces.is_some(),
                    "whole": told(&sum), "low": low, "high": high,
                }));
                for piece in held
                    .pieces
                    .iter()
                    .flatten()
                    .filter(|_| held.pieces.as_ref().is_some_and(|pieces| pieces.len() > 1))
                {
                    let [low, high] = piece.reach(&place);
                    pieces.push(json!({
                        "kind": "piece", "copy": id,
                        "whole": told(&piece.sum.placed(&place)), "low": low, "high": high,
                    }));
                }
                let off = file.model.stands_off(bed.as_ref(), id);
                if let Some(plate) = file.model.plate_of(id).filter(|_| !off) {
                    let own = plates.entry(plate).or_insert((Sum::default(), [low, high]));
                    own.0.add(&sum);
                    own.1 = mass::around([own.1[0], own.1[1], low, high]);
                }
            }
        }
        let mut markers: Vec<Value> = (plates.into_iter())
            .map(|(plate, (sum, [low, high]))| {
                json!({
                    "kind": "plate", "plate": plate,
                    "whole": told(&sum), "low": low, "high": high,
                })
            })
            .collect();
        markers.extend(objects);
        markers.extend(pieces);
        Ok(json!({ "markers": markers }))
    }

    /// `print_masses {project, plate, layer}`: the same of a print, on its
    /// plate: the plate, each copy, what holds it up (`support`) and its
    /// pieces, whole and as far as it is laid with `layer` done (`so_far`,
    /// null for what is not begun).
    fn print_masses(&self, args: &Value) -> Result<Value, String> {
        let (shown, _) = self.shown(args)?;
        let layer = whole(args, "layer")? as usize;
        let paths = self.paths(&shown);
        let laid = paths.masses(&shown)?;
        let markers: Vec<Value> = (laid.iter())
            .filter_map(|laid| {
                let last = laid.up_to.last().filter(|sum| sum.mass > 0.0)?;
                let so_far = laid.up_to[layer.min(laid.up_to.len() - 1)];
                Some(json!({
                    "kind": match laid.of {
                        Of::Plate => "plate",
                        Of::Object(_) => "object",
                        Of::Support(_) => "support",
                        Of::Piece(..) => "piece",
                    },
                    "assembly": laid.assembly,
                    "whole": told(last),
                    "so_far": (so_far.mass > 0.0).then(|| told(&so_far)),
                    "low": laid.reach[0], "high": laid.reach[1],
                }))
            })
            .collect();
        Ok(json!({ "markers": markers }))
    }

    pub(super) fn masses_call(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "model_masses" => self.model_masses(args),
            "print_masses" => self.print_masses(args),
            other => Err(format!("there is no call named {other}")),
        }
    }
}

#[cfg(test)]
mod tests;
