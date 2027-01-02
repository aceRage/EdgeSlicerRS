//! The room the head needs round what is printed object by object, while a
//! copy is dragged (GLCanvas3D.cpp `update_sequential_clearance`), and how
//! high the rods and the lid are (PartPlate.cpp `render_height_limit`); and
//! whether what is dragged stands partly off its plate or too high, before
//! it is let go (3DScene.cpp `check_outside_state`).

use std::{collections::HashMap, sync::Arc};

use edge_config::Settings;
use edge_engine::{BedEdge, Clearances, InTheWay, Room, Standing};
use serde_json::{Value, json};

use super::edit::transform_of;
use super::{File, Session, height_of, i18n::tr, lock, whole};

/// The call, answered with JSON.
pub(super) const JSON: [&str; 1] = ["clearances"];

impl Session {
    /// The room on the plate shown, or on `plate`: `rod` and `lid`, null
    /// where the plate has no such limits, and with `by_object` or a prime
    /// tower lower than the print the `copies` on it, and the `rings` round
    /// that tower; why it would be `refused` as it stands, and the `advice`
    /// where it may be. `moved`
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
            "copies": [], "rings": [], "refused": "", "advice": "", "stands": stands,
        });
        let (Some(file), Some(bed)) = (&stage.file, stage.bed()) else {
            return Ok(none);
        };
        let at = (file.model.plates().iter()).position(|held| Some(held.id()) == plate);
        let Some(room) = plate.and_then(|plate| self.room_of(stage.id, file, plate)) else {
            return Ok(none);
        };
        let Some(at) = at else { return Ok(none) };
        let found =
            (file.model.clearances(&bed, at, &room, &moved)).map_err(|error| error.to_string())?;
        let mm = |value: f64| (value * 1e3).round() / 1e3;
        let line = |outline: &[[f64; 2]]| -> Vec<[f64; 2]> {
            outline.iter().map(|at| at.map(mm)).collect()
        };
        let copies: Vec<Value> = (found.copies.iter())
            .map(|copy| {
                json!({
                    "id": copy.copy,
                    "outline": line(&copy.outline),
                    "top": mm(copy.top),
                    "allowed": mm(copy.allowed),
                    "too_tall": copy.top > copy.allowed + 1e-4,
                    "meets": copy.meets,
                })
            })
            .collect();
        let limits = found.by_object || found.back_down;
        let (refused, advice) = said_of(&found);
        Ok(json!({
            "project": stage.id, "plate": plate,
            "rod": limits.then(|| mm(found.rod)), "lid": limits.then(|| mm(found.lid)),
            "by_object": found.by_object, "copies": copies,
            "rings": found.rings.iter().map(|ring| line(ring)).collect::<Vec<_>>(),
            "refused": refused, "advice": advice,
            "stands": stands,
        }))
    }

    /// What the room on a plate goes by; none where nothing asks for a look
    /// at it. With no printer chosen, or settings that do not slice, there is
    /// nothing to go by either: the slice says what is wrong with them.
    pub(super) fn room_of(&self, project: u32, file: &Arc<File>, plate: u32) -> Option<Arc<Room>> {
        let settings = self.items_global(project).ok()?;
        if !file.model.needs_room(plate, &settings) {
            return None;
        }
        if let Some(kept) = lock(&self.rooms).get(&(project, plate))
            && Arc::ptr_eq(&kept.file, file)
            && kept.settings == settings
        {
            return Some(kept.room.clone());
        }
        let mut room = file.model.room(plate, &settings).ok()?;
        // Round its prime tower where that is drawn.
        let choices = {
            let state = lock(&self.state);
            let held = state.projects.iter().find(|held| held.id == project)?;
            held.choices.clone()
        };
        if let Some(tower) = (self.reckoner(project, &choices, file))
            .and_then(|reckoner| reckoner.tower(plate, &file.model))
            && let Some(index) = file.model.plates().iter().position(|own| own.id() == plate)
        {
            room.stand_tower(index, tower.corner);
        }
        let room = Arc::new(room);
        let mut rooms = lock(&self.rooms);
        // Only of the project worked on, as it is now.
        rooms.retain(|(held, _), kept| *held == project && Arc::ptr_eq(&kept.file, file));
        let kept = Kept {
            file: file.clone(),
            settings,
            room: room.clone(),
        };
        rooms.insert((project, plate), kept);
        Some(room)
    }
}

/// The rooms worked out last, by project and plate, for the drags that
/// follow.
pub(super) type Rooms = HashMap<(u32, u32), Kept>;

pub(super) struct Kept {
    file: Arc<File>,
    settings: Settings,
    room: Arc<Room>,
}

/// Why a plate would be refused for where its objects stand, and what is
/// said of one that may be, in the person's language; empty where nothing is
/// wrong.
pub(super) fn said_of(found: &Clearances) -> (String, String) {
    let named = |text: &str, name: &str| tr(text).replace("%1%", name);
    let refused: Vec<String> = (found.refused.iter())
        .map(|why| match why {
            InTheWay::Excluded(name) => named(
                "%1% is too close to exclusion area, there may be collisions when printing.",
                name,
            ),
            InTheWay::TooClose(name) => named(
                "%1% is too close to others, and collisions may be caused.",
                name,
            ),
            InTheWay::TooTall(name) => {
                named("%1% is too tall, and collisions will be caused.", name)
            }
            InTheWay::Setting(why) => tr(why),
            InTheWay::Skirt(tall, fits) => tr(
                "Printing by object, the head would hit the skirt or draft shield around the plate: it is %1% mm tall when the next object starts, and only %2% mm fit under the head. Set Skirt type to Per object, lower the skirt or turn off the draft shield, or print by layer.",
            )
            .replace("%1%", &format!("{tall:.2}"))
            .replace("%2%", &format!("{fits:.2}")),
        })
        .collect();
    let mut refused = refused.join("\n");
    if (found.refused.iter()).any(|why| matches!(why, InTheWay::TooClose(_))) {
        refused = format!("{refused}\n{}", super::way_out());
    }
    // By the tower's planned size, which is not quite the size it is laid
    // at: the slice has the last word.
    let advice = match found.tower_in_the_way() {
        true => tr(NO_SPARSE),
        false => String::new(),
    };
    (refused, advice)
}

/// `edge_tower::CLEARANCE_ERROR`, as the catalogs have it.
const NO_SPARSE: &str = "The relative position of the model and the prime tower does not meet the requirements of the \"No sparse layers\" feature. Please adjust their relative positions, lower the model height, or turn off \"No sparse layers\".";
