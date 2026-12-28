//! Each plate's own prime tower in Prepare (GLCanvas3D.cpp `reload_scene`,
//! 3DScene.cpp `load_wipe_tower_preview`): where the slice will lay it, as
//! large as it is reckoned to be, and once the plate is sliced as large as it
//! was laid. The slice's own reckoning says both ([`edge_engine::plate_tower`]).

use std::collections::HashMap;
use std::sync::Arc;

use edge_config::Settings;
use edge_engine::{Chosen, Model, Overrides, PlateStamp, PlateTower};
use serde_json::{Value, json};

use super::{Session, lock, settings, slot};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["plate_towers"];

/// The towers reckoned last, by project and plate, so that an edit on one
/// plate has only that one's reckoned anew.
pub(super) type Towers = HashMap<(u32, u32), Kept>;

pub(super) struct Kept {
    stamp: PlateStamp,
    settings: Settings,
    tower: Option<Arc<PlateTower>>,
}

/// Whether a plate may have a tower at all; most have not, and are not looked
/// at any closer.
fn possible(model: &Model, plate: u32, settings: &Settings) -> bool {
    let on = |key: &str| settings.flag(key).ok().flatten() == Some(true);
    on("enable_prime_tower")
        && (settings.text("timelapse_type") == Some("1")
            || on("consistent_layer_time")
            || model.filaments_printed(Some(plate), settings).len() > 1)
}

impl Session {
    /// The tower of every plate that has one: its corner, the ground it takes
    /// and its walls from the bed up in the scene, the filaments that go
    /// through it, front to back, and whether it is as it was laid (`laid`).
    pub(super) fn plate_towers(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let none = json!({ "project": stage.id, "towers": [] });
        let (Some(file), Some(grid)) = (&stage.file, stage.bed()) else {
            return Ok(none);
        };
        // With no printer chosen, or settings that do not slice, there is
        // nothing to reckon by; the slice says what is wrong with them.
        let Ok(global) = self.items_global(stage.id) else {
            return Ok(none);
        };
        let (choices, results) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.choices.clone(), project.results.clone())
        };
        let Ok(basis) = self.basis(&choices, Some(file)) else {
            return Ok(none);
        };
        let overrides = settings::overrides(&choices, &basis);
        let (model, plates) = (&file.model, file.model.plates());
        let mut towers = Vec::new();
        for (index, plate) in plates.iter().enumerate() {
            let id = plate.id();
            if !possible(model, id, &global) {
                continue;
            }
            let laid = (results.get(&slot(Some(id))))
                .and_then(|done| done.sliced.laid_tower().ok())
                .flatten()
                .map(Arc::new);
            let is_laid = laid.is_some();
            let tower = laid
                .or_else(|| self.reckoned(stage.id, id, model, &global, &basis.chosen, &overrides));
            let Some(tower) = tower else { continue };
            let origin = grid.origin(index, plates.len());
            let mm = |value: f64| (value * 1e3).round() / 1e3;
            let on_scene = |[x, y]: [f64; 2]| [mm(x + origin.0), mm(y + origin.1)];
            let line = |outline: &[[f64; 2]]| -> Vec<[f64; 2]> {
                outline.iter().map(|at| on_scene(*at)).collect()
            };
            let slabs: Vec<Value> = (tower.slabs.iter())
                .map(|slab| {
                    json!({
                        "bottom": mm(slab.bottom),
                        "top": mm(slab.top),
                        "outline": line(&slab.outline),
                    })
                })
                .collect();
            towers.push(json!({
                "plate": id,
                "corner": on_scene(tower.corner),
                "turned": tower.turned,
                "offset": tower.offset.map(mm),
                "width": mm(tower.width),
                "depth": mm(tower.depth),
                "brim": mm(tower.brim),
                "height": mm(tower.height),
                "ground": line(&tower.ground),
                "slabs": slabs,
                "filaments": tower.filaments,
                "laid": is_laid,
            }));
        }
        Ok(json!({ "project": stage.id, "towers": towers }))
    }

    /// The tower of a plate that is not sliced; none for a plate that gets
    /// none, or that cannot be sliced.
    fn reckoned(
        &self,
        project: u32,
        plate: u32,
        model: &Model,
        global: &Settings,
        chosen: &Chosen,
        overrides: &Overrides,
    ) -> Option<Arc<PlateTower>> {
        let stamp = model.stamp(Some(plate));
        if let Some(kept) = lock(&self.plate_towers).get(&(project, plate))
            && kept.stamp == stamp
            && kept.settings == *global
        {
            return kept.tower.clone();
        }
        let tower = (model.place_for(Some(plate), chosen, overrides))
            .and_then(|loaded| edge_engine::prepare(loaded, chosen, overrides))
            .and_then(edge_engine::plate_tower)
            .ok()
            .flatten()
            .map(Arc::new);
        let mut all = lock(&self.plate_towers);
        // Only of the project worked on.
        all.retain(|(held, _), _| *held == project);
        let kept = Kept {
            stamp,
            settings: global.clone(),
            tower: tower.clone(),
        };
        all.insert((project, plate), kept);
        tower
    }
}
