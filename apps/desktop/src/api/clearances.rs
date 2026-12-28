//! The room the head needs round what is printed object by object, while a
//! copy is dragged (GLCanvas3D.cpp `update_sequential_clearance`), and how
//! high the rods and the lid are (PartPlate.cpp `render_height_limit`); and
//! whether what is dragged stands partly off its plate or too high, before
//! it is let go (3DScene.cpp `check_outside_state`).

use edge_engine::{BedEdge, Standing};
use serde_json::{Value, json};

use super::edit::transform_of;
use super::{Session, height_of, whole};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["clearances"];

impl Session {
    /// The room on the plate shown, or on `plate`: `rod` and `lid`, null
    /// where the plate has no such limits, and with `by_object` the `copies`
    /// on it. `moved`
    /// says where copies stand that are being dragged; `stands` says of
    /// each on which plate that is, null beside them all, and whether it is
    /// `over` its edge or the height the printer prints to.
    pub(super) fn clearances(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let plate = match args.get("plate") {
            None | Some(Value::Null) => stage.plate,
            Some(_) => Some(whole(args, "plate")? as u32),
        };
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
        let stands: Vec<Value> = match (&stage.file, stage.bed(), stage.printer.as_deref()) {
            (Some(file), Some(bed), Some(printer)) => {
                let (edge, height) = (BedEdge::in_settings(printer), height_of(printer));
                (moved.iter())
                    .filter_map(|(id, to)| {
                        let stands =
                            (file.model).stands_at(&bed, edge.as_ref(), height, *id, to)?;
                        Some(json!({
                            "id": id,
                            "plate": stands.plate,
                            "over": matches!(stands.how, Standing::OverTheEdge | Standing::TooHigh),
                        }))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let none = json!({
            "project": stage.id, "plate": plate, "rod": null, "lid": null, "by_object": false,
            "copies": [], "stands": stands,
        });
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
            "by_object": found.by_object, "copies": copies, "stands": stands,
        }))
    }
}
