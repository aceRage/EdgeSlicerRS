//! What is given a filament the project does not have (an object set to
//! filament 14 of a project whose list was cut to 9) prints as the
//! reference prints it, and is said.
//!
//! The reference takes the numbers back as it reads a project and as it
//! lays out the print:
//!
//! - an object set to a filament past the last has none, and prints in
//!   filament 1, or in those the process names for its features; a part or
//!   a modifier set to one has none of its own either, and prints in its
//!   object's (bbs_3mf.cpp `load_model_from_file`, "extruder" 0 past
//!   `max_supported_filament_id_from_project_config`; in the window,
//!   Model.cpp `ModelVolume::update_extruder_count`);
//! - a height range set to one prints in filament 1, and so do walls, fills
//!   and supports that name one (PrintObject.cpp
//!   `region_config_from_model_volume`, `object_config_from_model_object`,
//!   `clamp_exturder_to_default`);
//! - an outer wall, a top or bottom surface, ironing or a brim that names
//!   one goes back to what it follows (the same two, "0 = follow");
//! - what is painted in one is not painted: it prints in the filament of
//!   what it is painted on (PrintApply.cpp, `dropped_painted_states`);
//! - a prime tower whose filament is one is laid as without it
//!   (PrintConfig.cpp `normalize_fdm`; it goes by the number of nozzles
//!   there, which `edge-tower` does not copy);
//! - a change to one at a layer is a change to filament 1 (ToolOrdering.cpp
//!   `assign_custom_gcodes`, CustomGCode.cpp `custom_tool_changes`).
//!
//! It says none of this but a line in its log for the paint. Here the job
//! is renumbered before anything reads it, so that the tool order, the
//! purges and the prime tower count what is printed, and each number that
//! was asked for is listed with what asked for it.

use std::collections::BTreeSet;

use edge_3mf::{CustomKind, PartKind};
use edge_config::{Settings, Value};

use crate::Loaded;
use crate::features::{KEYS, number};

/// Settings beside the features' that name a filament a print is laid in.
const OTHERS: [&str; 4] = [
    "support_filament",
    "support_interface_filament",
    "brim_filament_id",
    TOWER,
];

/// The filament the prime tower's wall and fill are laid in, 0 for none.
const TOWER: &str = "wipe_tower_filament";

/// What a setting that names a filament the project does not have goes to:
/// filament 1, or 0, what it follows.
pub(crate) fn instead(key: &str) -> usize {
    match key {
        "outer_wall_filament"
        | "top_surface_filament"
        | "bottom_surface_filament"
        | "ironing_filament"
        | "brim_filament_id"
        | TOWER => 0,
        _ => 1,
    }
}

/// How many filaments a project's settings give it, its mixed ones with
/// them, none where they say nothing of any: such a model has as many as it
/// prints in.
pub(crate) fn project_has(settings: &Settings) -> Option<usize> {
    Some(project_loads(settings)?.max(crate::mixed::numbers(settings)))
}

/// As [`project_has`], the loaded filaments alone.
pub(crate) fn project_loads(settings: &Settings) -> Option<usize> {
    let described = edge_config::filaments::described(settings)?;
    Some(described.max(crate::regions::filaments_in(settings)))
}

/// The filaments a project has.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Has {
    /// Loaded, numbered from 1.
    pub(crate) loaded: usize,
    /// The mixed ones (`crate::mixed`), numbered after them, each by the first
    /// filament it is made of.
    pub(crate) mixed: Vec<usize>,
}

impl From<usize> for Has {
    fn from(loaded: usize) -> Self {
        Self {
            loaded: loaded.max(1),
            mixed: Vec::new(),
        }
    }
}

impl Has {
    /// Those of a project whose rows of mixed filaments are `mixed`.
    pub(crate) fn of(loaded: usize, mixed: &edge_config::mixed::Mixed) -> Self {
        let first = |(number, _)| mixed.made_of(number).first().copied().unwrap_or(1);
        Self {
            mixed: mixed.numbered().map(first).collect(),
            ..Self::from(loaded)
        }
    }

    fn count(&self) -> usize {
        self.loaded + self.mixed.len()
    }

    /// The first filament of the mixed one with a number.
    fn first(&self, number: usize) -> Option<usize> {
        let index = number.checked_sub(self.loaded + 1)?;
        self.mixed.get(index).copied()
    }

    /// What a setting that takes a loaded filament alone goes to.
    fn instead(&self, key: &str, filament: usize) -> usize {
        match self.first(filament) {
            Some(first) if key.starts_with("support_") => first,
            _ => instead(key),
        }
    }
}

/// The filament a part prints in that is set to `own`, in an object set to
/// `object`, in a project that has `count` of them: the first of the two it
/// has, else none, which is filament 1 ([`settle`]).
pub(crate) fn given(
    own: Option<usize>,
    object: Option<usize>,
    count: Option<usize>,
) -> Option<usize> {
    let has = 1..=count.unwrap_or(usize::MAX);
    [own, object]
        .into_iter()
        .flatten()
        .find(|filament| has.contains(filament))
}

/// Where an object, a part, a modifier prints instead.
const FIRST: &str = "it prints in filament 1";
const OBJECTS: &str = "it prints in its object's filament";
const AROUND: &str = "it prints in the filament around it";

fn has(count: &Has) -> String {
    let loaded = match count.loaded {
        1 => "it has one filament".to_owned(),
        loaded => format!("it has {loaded} filaments"),
    };
    match count.mixed.len() {
        0 => loaded,
        1 => format!("{loaded} and a mixed one"),
        mixed => format!("{loaded} and {mixed} mixed ones"),
    }
}

/// An object as it is named in a note.
fn called(name: &str) -> String {
    match name.trim() {
        "" => "an object without a name".to_owned(),
        name => format!("\"{name}\""),
    }
}

/// The notes, each once, in the order they came: copies of an object say
/// the same.
#[derive(Default)]
struct Notes {
    seen: BTreeSet<String>,
    list: Vec<String>,
}

impl Notes {
    fn add(&mut self, note: String) {
        if self.seen.insert(note.clone()) {
            self.list.push(note);
        }
    }

    /// `what` is set to `filament`, and `prints` otherwise.
    fn given(&mut self, what: &str, filament: usize, count: &Has, prints: &str) {
        self.add(format!(
            "{what} is set to filament {filament}, which the project does not have ({}): {prints}",
            has(count)
        ));
    }

    /// `key` names `filament`, set for `what` (empty for the plate).
    fn named(&mut self, key: &str, what: &str, filament: usize, count: &Has) {
        let first = count.first(filament);
        let becomes = match (key, instead(key)) {
            ("support_filament" | "support_interface_filament", _) if first.is_some() => {
                "supports are not laid in turns yet, and print in the first filament it is made of"
            }
            (_, 1) => "filament 1 is used",
            ("brim_filament_id", _) => "the brim prints in its object's filament",
            ("outer_wall_filament", _) => "the outer wall prints in the walls' filament",
            (TOWER, _) => "the prime tower is laid in the filaments that are changed to",
            ("ironing_filament", _) => "ironing is laid in the filament of the surface it irons",
            _ => "the surface prints in the outer wall's filament",
        };
        let of = if what.is_empty() {
            String::new()
        } else {
            format!(" of {what}")
        };
        self.add(match first {
            Some(_) => format!("{key}{of} is filament {filament}, a mixed one: {becomes}"),
            None => format!(
                "{key}{of} is filament {filament}, which the project does not have ({}): {becomes}",
                has(count)
            ),
        });
    }
}

/// Takes the settings an object, a part or a range has for itself back to
/// filaments there are.
fn pairs(pairs: &mut [(String, String)], what: &str, count: &Has, notes: &mut Notes) {
    for (key, value) in pairs {
        let filament = number(value);
        let whole = OTHERS.contains(&key.as_str());
        if filament <= if whole { count.loaded } else { count.count() } {
            continue;
        }
        if key == "extruder" {
            notes.given(what, filament, count, FIRST);
            "1".clone_into(value);
        } else if KEYS.contains(&key.as_str()) || OTHERS.contains(&key.as_str()) {
            notes.named(key, what, filament, count);
            *value = count.instead(key, filament).to_string();
        }
    }
}

/// Takes everything the model gives to a filament past `count` back to one
/// the project has, and answers what was changed, as sentences.
pub(crate) fn settle(loaded: &mut Loaded, count: &Has) -> Vec<String> {
    let all = count.count();
    let mut notes = Notes::default();
    // What is of an object that sets something else for itself is said by
    // its own list, below, with its parts by name.
    for body in &mut loaded.bodies {
        let object = body.of_object.filter(|filament| *filament > all);
        if body.part.is_none() && (object.is_some() || body.filament > all) {
            let name = (body.object.and_then(|place| loaded.labels.get(place)))
                .map_or("", |label| label.name.as_str());
            let name = called(name);
            if let Some(filament) = object {
                notes.given(&name, filament, count, FIRST);
            }
            if body.filament > all && object != Some(body.filament) {
                let what = format!("a part of {name}");
                notes.given(&what, body.filament, count, OBJECTS);
            }
        }
        if body.filament > all {
            let given = given(None, body.of_object, Some(all));
            body.given = given.is_some();
            body.filament = given.unwrap_or(1);
        }
        body.of_object = body.of_object.filter(|filament| *filament <= all);
    }
    for object in &mut loaded.own {
        let name = called(&object.name);
        if let Some(filament) = object.filament.filter(|filament| *filament > all) {
            notes.given(&name, filament, count, FIRST);
            object.filament = None;
        }
        pairs(&mut object.settings, &name, count, &mut notes);
        for volume in &mut object.volumes {
            let kind = match volume.kind {
                PartKind::Modifier => "the modifier",
                PartKind::SupportBlocker => "the support blocker",
                PartKind::SupportEnforcer => "the support enforcer",
                _ => "the part",
            };
            let what = match volume.name.trim() {
                "" => format!("{} of {name}", kind.replacen("the ", "a ", 1)),
                own => format!("{kind} \"{own}\" of {name}"),
            };
            if let Some(filament) = volume.filament.filter(|filament| *filament > all) {
                // Nothing is printed in a blocker's or an enforcer's.
                match volume.kind {
                    PartKind::Normal => notes.given(&what, filament, count, OBJECTS),
                    PartKind::Modifier => notes.given(&what, filament, count, AROUND),
                    _ => {}
                }
                volume.filament = None;
            }
            pairs(&mut volume.settings, &what, count, &mut notes);
        }
        for range in &mut object.ranges {
            let mm = |z: f64| z * 1000.0;
            let what = format!(
                "the height range {} to {} mm of {name}",
                mm(range.min_z).round() / 1000.0,
                mm(range.max_z).round() / 1000.0
            );
            pairs(&mut range.settings, &what, count, &mut notes);
        }
    }
    for painted in &mut loaded.painted {
        let gone: BTreeSet<u8> = (painted.facets.iter())
            .map(|facet| facet.filament)
            .filter(|filament| usize::from(*filament) > all)
            .collect();
        if gone.is_empty() {
            continue;
        }
        for facet in &mut painted.facets {
            if usize::from(facet.filament) > all {
                facet.filament = 0;
            }
        }
        for filament in gone {
            notes.add(format!(
                "{} is painted in filament {filament}, which the project does not have ({}): what is painted in it prints as if it were not painted",
                called(&painted.name),
                has(count)
            ));
        }
    }
    (loaded.painted).retain(|painted| painted.facets.iter().any(|facet| facet.filament > 0));
    // On a project of one filament no change is made at all, which
    // `crate::layer_codes::switches` says.
    if count.loaded > 1 {
        for item in (loaded.custom_gcode.iter_mut()).flat_map(|info| &mut info.items) {
            let filament = usize::try_from(item.extruder).unwrap_or(0);
            if item.kind == CustomKind::ToolChange && filament > count.loaded {
                let at = (item.print_z * 1000.0).round() / 1000.0;
                let why = match count.first(filament) {
                    Some(_) => "a mixed one, which no change goes to".to_owned(),
                    None => format!("which the project does not have ({})", has(count)),
                };
                notes.add(format!(
                    "the filament change at {at} mm is to filament {filament}, {why}: filament 1 is taken for it"
                ));
                item.extruder = 1;
            }
        }
    }
    notes.list
}

/// Takes the plate's own filaments for supports, the brim and the prime
/// tower back to those the project has: which nozzle lays them, how high
/// and how wide, and what is purged into them is asked in many places. The
/// features' stay as they are, for [`crate::features::Features::within`]:
/// a filament chosen for sparse infill is a choice, which paint leaves
/// alone, also where the project does not have it (PrintApply.cpp
/// `has_explicit_sparse_infill_filament` asks before the number is taken
/// back).
pub(crate) fn settle_plate(settings: &mut Settings, count: &Has) {
    for key in OTHERS {
        let filament = settings.text(key).map_or(0, number);
        if filament > count.loaded {
            settings.insert(key, Value::One(count.instead(key, filament).to_string()));
        }
    }
}

/// What the plate's own settings name for a feature and the project does
/// not have, where the feature is asked for, as sentences.
pub(crate) fn said(settings: &Settings, loaded: &Loaded, count: &Has) -> Vec<String> {
    let mut notes = Notes::default();
    let on = |key: &str, off: &[&str]| {
        let asked = |value: &str| !off.contains(&value.trim());
        settings.text(key).is_some_and(asked)
            || (loaded.own.iter())
                .flat_map(|object| {
                    let parts = object.volumes.iter().map(|volume| &volume.settings);
                    let ranges = object.ranges.iter().map(|range| &range.settings);
                    [&object.settings].into_iter().chain(parts).chain(ranges)
                })
                .flatten()
                .any(|(name, value)| name == key && asked(value))
    };
    for key in KEYS.into_iter().chain(OTHERS) {
        let filament = settings.text(key).map_or(0, number);
        let asked = || match key {
            "support_filament" | "support_interface_filament" => {
                (["enable_support", "enforce_support_layers", "raft_layers"].iter())
                    .any(|key| on(key, &["0"]))
                    // What stands beside a part is laid in their body's.
                    || key == "support_filament"
                        && (crate::beside::ASKED_BY.iter()).any(|key| on(key, &["", "0", "off"]))
            }
            "brim_filament_id" => on("brim_type", &["no_brim"]),
            "ironing_filament" => on("ironing_type", &["no ironing"]),
            TOWER => on("enable_prime_tower", &["0"]),
            _ => true,
        };
        let within = match OTHERS.contains(&key) {
            true => count.loaded,
            false => count.count(),
        };
        if filament > within && asked() {
            notes.named(key, "", filament, count);
        }
    }
    notes.list
}
