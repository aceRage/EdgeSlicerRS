//! The copies' own prime towers on the plate, printed object by object
//! (`prime_tower_per_object`; GLCanvas3D.cpp `reload_scene` and `do_move`,
//! PartPlate.cpp `update_object_tower_previews`).

use edge_engine::{Chosen, Model, Overrides, SettingChange};
use serde_json::{Value, json};

use super::{Session, whole};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["object_towers"];

/// Where a dragged tower stands, from the middle of its copy.
const OFFSETS: [&str; 2] = ["prime_tower_offset_x", "prime_tower_offset_y"];

impl Session {
    /// The towers of every plate printed so, where they will stand in the
    /// scene, or red where they were dragged to and can't.
    pub(super) fn object_towers(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let none = json!({ "project": stage.id, "towers": [] });
        let (Some(file), Some(grid)) = (&stage.file, stage.bed()) else {
            return Ok(none);
        };
        let model = &file.model;
        // With no printer chosen, or settings that do not slice, there is
        // nothing to plan by; the slice says what is wrong with them.
        let Ok(global) = self.items_global(stage.id) else {
            return Ok(none);
        };
        let on = |key: &str| global.flag(key).ok().flatten() == Some(true);
        if !on("prime_tower_per_object") || !on("enable_prime_tower") {
            return Ok(none);
        }
        let overrides = Overrides {
            as_set: true,
            ..Overrides::default()
        };
        let on_bed = Overrides {
            settings: global.clone(),
            ..Overrides::default()
        };
        let (plates, objects) = (model.plates(), model.objects());
        let mut towers = Vec::new();
        for (index, plate) in plates.iter().enumerate() {
            let placed = model.place_for(Some(plate.id()), &Chosen::default(), &on_bed);
            let planned = placed.and_then(|mut loaded| {
                loaded.settings = Some(global.clone());
                let job = edge_engine::prepare(loaded, &Chosen::default(), &overrides)?;
                edge_engine::planned_towers(job)
            });
            // An empty plate has none, nor one that can't be sliced.
            let Ok(planned) = planned else { continue };
            let origin = grid.origin(index, plates.len());
            let mm = |value: f64| (value * 1e3).round() / 1e3;
            let on_scene = |[x, y]: [f64; 2]| [mm(x + origin.0), mm(y + origin.1)];
            towers.extend(planned.into_iter().filter_map(|tower| {
                let object = objects.get(tower.object)?;
                let copy = object.copies().get(tower.copy)?.id();
                let dragged =
                    (object.settings().iter()).any(|(key, _)| OFFSETS.contains(&key.as_str()));
                let outline = |points: &[[f64; 2]]| -> Vec<[f64; 2]> {
                    points.iter().map(|point| on_scene(*point)).collect()
                };
                Some(json!({
                    "copy": copy,
                    "plate": plate.id(),
                    "corner": on_scene(tower.corner),
                    "middle": on_scene(tower.middle),
                    "rejected": tower.rejected,
                    "dragged": dragged,
                    "walls": outline(&tower.walls),
                    "ground": outline(&tower.ground),
                    "height": mm(tower.height),
                }))
            }));
        }
        Ok(json!({ "project": stage.id, "towers": towers }))
    }
}

/// The edit `tower_move`: the tower beside `copy` was dropped with its corner
/// `offset` mm from the middle of the copy, or goes back to where the plan
/// puts it (null). It is kept on the object, whose copies all have theirs
/// there. Answers what the step is called.
pub(super) fn moved(
    model: &mut Model,
    bed: Option<&edge_engine::Bed>,
    args: &Value,
) -> Result<&'static str, String> {
    let copy = whole(args, "copy")?;
    let offset = match args.get("offset") {
        Some(Value::Null) => None,
        given => Some(
            (given.and_then(Value::as_array))
                .and_then(|both| both.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>())
                .and_then(|both| <[f64; 2]>::try_from(both).ok())
                .filter(|both| both.iter().all(|by| by.is_finite() && by.abs() < 1e4))
                .ok_or("offset is not two numbers")?,
        ),
    };
    let object = (model.objects().iter())
        .find(|object| object.copies().iter().any(|held| held.id() == copy))
        .map(|object| object.id())
        .ok_or("there is no such copy")?;
    let changes: Vec<SettingChange> = (OFFSETS.iter().enumerate())
        .map(|(axis, key)| {
            let by = offset.map(|by| format!("{}", (by[axis] * 1e3).round() / 1e3));
            ((*key).to_owned(), by)
        })
        .collect();
    (model.set_object_settings(bed, object, &changes)).map_err(|error| error.to_string())?;
    Ok(match offset {
        Some(_) => "Move Object",
        None => "Reset Position",
    })
}
