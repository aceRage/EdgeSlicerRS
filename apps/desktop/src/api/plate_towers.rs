//! Each plate's own prime tower in Prepare (GLCanvas3D.cpp `reload_scene`,
//! 3DScene.cpp `load_wipe_tower_preview`): where the slice will lay it, as
//! large as it is reckoned to be, and once the plate is sliced as large as it
//! was laid. The slice's own reckoning says both ([`edge_engine::plate_tower`]).

use std::collections::HashMap;
use std::sync::Arc;

use edge_config::Settings;
use edge_engine::{Chosen, Model, Overrides, PlateStamp, PlateTower};
use serde_json::{Value, json};

use super::{
    Choices, File, Project, Session, i18n::tr, lock, printers::machine_of, settings, slot,
};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["plate_towers"];

// The reference's words (Print.cpp, GLCanvas3D.cpp), as the catalogs have them.
const EXCLUDED: &str = " is too close to exclusion area, and collisions will be caused.\n";
const CLOSE: &str = " is too close to others, and collisions may be caused.\n";
const MOVED: &str = "The prime tower on plate %1% no longer fits where it was placed, so it was moved to free space on the plate.";
const ONTO: &str = "The prime tower on plate %1% no longer fits where it was placed. There is no free space left on the plate for it, so it was moved onto an object.";

/// The edit that moves one.
pub(super) const MOVE: &str = "plate_tower_move";

/// The edit that turns every plate's about its own middle (GLCanvas3D.cpp
/// `do_rotate`).
pub(super) const TURN: &str = "plate_tower_turn";

/// How far they are turned: one setting of the process, for all plates.
const ANGLE: &str = "wipe_tower_rotation_angle";

/// What a step of the history carries beside the places of the towers: how
/// far they are turned over the process, and over which.
pub(super) struct Turned {
    machine: Option<String>,
    process: (bool, Option<String>),
    angle: Option<String>,
}

impl Turned {
    /// Puts back what a step of the history carries and answers what was
    /// there; on another printer or process it stays in the step.
    pub(super) fn swap(self, project: &mut Project) -> Self {
        let choices = &project.choices;
        if machine_of(project) != self.machine
            || (choices.from_presets, &choices.process) != (self.process.0, &self.process.1)
        {
            return self;
        }
        let over = &mut project.choices.over;
        let angle = match self.angle {
            Some(angle) => over.insert(ANGLE.into(), angle),
            None => over.remove(ANGLE),
        };
        project.forget();
        Self { angle, ..self }
    }
}

/// An angle as the reference keeps it: more than -180 and up to 180 degrees,
/// to a hundredth (Plater.cpp `set_wipe_tower_rotation_angle`).
fn folded(angle: f64) -> f64 {
    let angle = angle % 360.0;
    let angle = match angle {
        _ if angle > 180.0 => angle - 360.0,
        _ if angle <= -180.0 => angle + 360.0,
        _ => angle,
    };
    // No -0.
    (angle * 100.0).round() / 100.0 + 0.0
}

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
        let (choices, results) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.choices.clone(), project.results.clone())
        };
        let Some(reckoner) = self.reckoner(stage.id, &choices, file) else {
            return Ok(none);
        };
        let (model, plates) = (&file.model, file.model.plates());
        let mut towers = Vec::new();
        for (index, plate) in plates.iter().enumerate() {
            let id = plate.id();
            let laid = (results.get(&slot(Some(id))))
                .and_then(|done| done.sliced.laid_tower().ok())
                .flatten()
                .map(Arc::new);
            let is_laid = laid.is_some();
            // Where it may stand goes by what it is reckoned to take, laid or
            // not, as the next slice does.
            let Some(reckoned) = reckoner.tower(id, model) else {
                continue;
            };
            let room = reckoned.room.clone();
            // Said once by the page of a place that no longer fits, where the
            // project says one (GLCanvas3D.cpp `settle_wipe_tower`).
            let moved = (reckoned.moved_from)
                .filter(|_| model.has_tower_places())
                .map(|_| {
                    tr(if reckoned.onto_objects { ONTO } else { MOVED })
                        .replace("%1%", &id.to_string())
                });
            let wrong = reckoned.on_excluded || reckoned.in_objects;
            let (middle, turns) = (reckoned.middle(), reckoned.turns);
            let tower = laid.unwrap_or(reckoned);
            let origin = grid.origin(index, plates.len());
            let mm = |value: f64| (value * 1e3).round() / 1e3;
            let on_scene = |[x, y]: [f64; 2]| [mm(x + origin.0), mm(y + origin.1)];
            let room = room.map(|room| {
                let [left, front, right, back] = room.corner;
                [on_scene([left, front]), on_scene([right, back])]
            });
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
                "middle": on_scene(middle),
                "turns": turns,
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
                "room": room,
                "wrong": wrong,
                "moved": moved,
            }));
        }
        Ok(json!({ "project": stage.id, "towers": towers }))
    }

    /// The edit `plate_tower_move`: the corner of the tower of `plate` was let
    /// go of at `corner` in the scene. It is held to the bed as the slice
    /// would hold it, so that it is printed where it is then shown.
    pub(super) fn move_plate_tower(&self, model: &mut Model, args: &Value) -> Result<(), String> {
        let stage = self.stage_of(args)?;
        let grid = stage.bed().ok_or("no printer is chosen")?;
        let plate = (args.get("plate").and_then(Value::as_u64))
            .and_then(|plate| u32::try_from(plate).ok())
            .ok_or("plate was not given")?;
        let corner = (args.get("corner").and_then(Value::as_array))
            .and_then(|both| both.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>())
            .and_then(|both| <[f64; 2]>::try_from(both).ok())
            .filter(|both| both.iter().all(|at| at.is_finite() && at.abs() < 1e5))
            .ok_or("corner is not two numbers")?;
        let index = (model.plates().iter().position(|held| held.id() == plate))
            .ok_or_else(|| format!("there is no plate {plate}"))?;
        let origin = grid.origin(index, model.plates().len());
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let file = stage.file.as_deref().ok_or("the project is empty")?;
        let room = (self.reckoner(stage.id, &choices, file))
            .and_then(|reckoner| reckoner.tower(plate, model))
            .and_then(|tower| tower.room.clone())
            .ok_or("this plate has no prime tower")?;
        let at = room.hold([corner[0] - origin.0, corner[1] - origin.1]);
        model
            .place_tower(plate, at)
            .map_err(|error| error.to_string())
    }

    /// Turns every plate's tower to `args`' `angle`, in degrees, about its own
    /// middle, held to the bed, and answers what the step of the history
    /// carries for it; none where they are turned so already.
    pub(super) fn turn_plate_towers(
        &self,
        model: &mut Model,
        args: &Value,
    ) -> Result<Option<Turned>, String> {
        let stage = self.stage_of(args)?;
        let angle = (args.get("angle").and_then(Value::as_f64))
            .filter(|angle| angle.is_finite() && angle.abs() < 1e5)
            .map(folded)
            .ok_or("angle is not a number")?;
        let file = stage.file.as_deref().ok_or("the project is empty")?;
        let (choices, machine) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.choices.clone(), machine_of(project))
        };
        let none = "there is no prime tower";
        let now = self.reckoner(stage.id, &choices, file).ok_or(none)?;
        let mut stand = Vec::new();
        for plate in model.plates() {
            if let Some(tower) = now.tower(plate.id(), model) {
                stand.push((plate.id(), tower));
            }
        }
        let (_, first) = stand.first().ok_or(none)?;
        if !first.turns {
            return Err(tr("The Bambu Lab prime tower cannot be rotated."));
        }
        if (first.turned - angle).abs() < 1e-9 {
            return Ok(None);
        }
        // Over the process only where it says otherwise.
        let text = angle.to_string();
        let mut next = choices.clone();
        next.over.remove(ANGLE);
        let basis = self.basis(&next, Some(file))?;
        let own = edge_engine::settled(
            &basis.chosen,
            &settings::overrides(&next, &basis),
            basis.project.as_deref(),
        )
        .map_err(|error| error.to_string())?;
        let own = own.text(ANGLE).and_then(|own| own.parse().ok());
        let over = (own.unwrap_or(0.0) != angle).then(|| text.clone());
        next.over
            .extend(over.clone().map(|angle| (ANGLE.into(), angle)));
        let mut then = self.reckoner(stage.id, &next, file).ok_or(none)?;
        (then.global).insert(ANGLE, edge_config::Value::One(text));
        for (plate, was) in stand {
            let tower = then.tower(plate, model).ok_or(none)?;
            let room = tower.room.as_ref().ok_or(none)?;
            let at = room.hold(tower.corner_about(was.middle()));
            (model.place_tower(plate, at)).map_err(|error| error.to_string())?;
        }
        Ok(Some(Turned {
            machine,
            process: (choices.from_presets, choices.process),
            angle: over,
        }))
    }

    /// What the towers of a project go by. With no printer chosen, or settings
    /// that do not slice, there is none; the slice says what is wrong with
    /// them.
    pub(super) fn reckoner(
        &self,
        project: u32,
        choices: &Choices,
        file: &File,
    ) -> Option<Reckoner<'_>> {
        let basis = self.basis(choices, Some(file)).ok()?;
        Some(Reckoner {
            session: self,
            project,
            global: self.items_global(project).ok()?,
            overrides: settings::overrides(choices, &basis),
            chosen: basis.chosen,
        })
    }
}

/// Reckons the towers of a project's plates as they would be sliced.
pub(super) struct Reckoner<'a> {
    session: &'a Session,
    project: u32,
    global: Settings,
    chosen: Chosen,
    overrides: Overrides,
}

impl Reckoner<'_> {
    /// The tower of a plate; none for a plate that gets none, or that cannot
    /// be sliced.
    pub(super) fn tower(&self, plate: u32, model: &Model) -> Option<Arc<PlateTower>> {
        if !possible(model, plate, &self.global) {
            return None;
        }
        let stamp = model.stamp(Some(plate));
        if let Some(kept) = lock(&self.session.plate_towers).get(&(self.project, plate))
            && kept.stamp == stamp
            && kept.settings == self.global
        {
            return kept.tower.clone();
        }
        let tower = (model.place_for(Some(plate), &self.chosen, &self.overrides))
            .and_then(|loaded| edge_engine::prepare(loaded, &self.chosen, &self.overrides))
            .and_then(edge_engine::plate_tower)
            .ok()
            .flatten()
            .map(Arc::new);
        let mut all = lock(&self.session.plate_towers);
        // Only of the project worked on.
        all.retain(|(held, _), _| *held == self.project);
        let kept = Kept {
            stamp,
            settings: self.global.clone(),
            tower: tower.clone(),
        };
        all.insert((self.project, plate), kept);
        tower
    }
}

/// What is said of a tower that would not be printed as it stands, and of one
/// that may not be: whether it is refused, and the words.
pub(super) fn said_of(tower: &PlateTower) -> Option<(bool, String)> {
    let said = |rest: &str| {
        format!("{}{}", tr("Prime Tower"), tr(rest))
            .trim_end()
            .to_owned()
    };
    if tower.on_excluded {
        Some((true, said(EXCLUDED)))
    } else if tower.in_objects {
        Some((false, said(CLOSE)))
    } else {
        None
    }
}
