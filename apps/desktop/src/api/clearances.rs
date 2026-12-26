//! The room the head needs round what is printed object by object, while a
//! copy is dragged (GLCanvas3D.cpp `update_sequential_clearance`), and how
//! high the rods and the lid are (PartPlate.cpp `render_height_limit`).

use serde_json::{Value, json};

use super::edit::transform_of;
use super::{Session, whole};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["clearances"];

impl Session {
    /// The room on the plate shown, or on `plate`: `rod` and `lid`, null
    /// where the plate has no such limits, and with `by_object` the `copies`
    /// on it. `moved`
    /// says where copies stand that are being dragged.
    pub(super) fn clearances(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let plate = match args.get("plate") {
            None | Some(Value::Null) => stage.plate,
            Some(_) => Some(whole(args, "plate")? as u32),
        };
        let none = json!({
            "project": stage.id, "plate": plate, "rod": null, "lid": null, "by_object": false,
            "copies": [],
        });
        let moved = (args.get("moved").and_then(Value::as_array).into_iter())
            .flatten()
            .map(|copy| {
                let id = whole(copy, "id")?;
                Ok((
                    id,
                    transform_of(copy.get("matrix").unwrap_or(&Value::Null))?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let (Some(file), Some(bed)) = (&stage.file, stage.bed()) else {
            return Ok(none);
        };
        let at = (file.model.plates().iter()).position(|held| Some(held.id()) == plate);
        // With no printer chosen, or settings that do not slice, there is
        // nothing to go by; the slice says what is wrong with them.
        let (Some(at), Ok(settings)) = (at, self.items_global(stage.id)) else {
            return Ok(none);
        };
        let found = (file.model.clearances(&bed, at, &settings, &moved))
            .map_err(|error| error.to_string())?;
        let Some(found) = found else {
            return Ok(none);
        };
        let mm = |value: f64| (value * 1e3).round() / 1e3;
        let copies: Vec<Value> = (found.copies.iter())
            .map(|copy| {
                let outline: Vec<[f64; 2]> = copy.outline.iter().map(|at| at.map(mm)).collect();
                json!({
                    "id": copy.copy,
                    "outline": outline,
                    "top": mm(copy.top),
                    "allowed": mm(copy.allowed),
                    "too_tall": copy.top > copy.allowed,
                })
            })
            .collect();
        Ok(json!({
            "project": stage.id, "plate": plate,
            "rod": mm(found.rod), "lid": mm(found.lid),
            "by_object": found.by_object, "copies": copies,
        }))
    }
}
