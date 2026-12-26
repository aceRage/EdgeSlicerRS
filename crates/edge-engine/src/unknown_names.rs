//! A choice by a name neither program knows, such as a `support_type` of
//! "organic" from another slicer or of a later version.
//!
//! The reference's command line and its window both take the setting's
//! default there and go on, and say so: the one in its log, the other in a
//! dialog ([`Settings::settle_names`]). So does this, with a note for each,
//! whatever sets it: a preset, a project, a plate, an object, a part, a
//! height range or a nozzle's own changes. Each file is settled by itself,
//! before one is laid over another, so that a filament's preset with such a
//! name loses its own entry of a list and not those of the others.
//!
//! What is typed on the command line is refused instead, as there (Config.cpp
//! `read_cli`), and so is a kind of G-code (`gcode_flavor`) none is written
//! in (`crate::refusal::check_flavor`).

use edge_config::{Settings, UnknownName, Value};

use crate::nozzle_edits::KEY as NOZZLE_EDITS;
use crate::{Chosen, Loaded, NozzleEdits, Overrides};

/// Refused where it is no kind that is written.
const REFUSED: &str = "gcode_flavor";

/// What is said of them, each once.
#[derive(Default)]
struct Notes(Vec<String>);

impl Notes {
    fn say(&mut self, whose: &str, unknown: &UnknownName) {
        let UnknownName { key, name, instead } = unknown;
        let instead = match instead {
            Some(instead) => format!("\"{instead}\" is used instead"),
            None => "the printer's own is used instead".to_owned(),
        };
        let whose = match whose {
            "" => String::new(),
            whose => format!(" of {whose}"),
        };
        let note = format!("{key}{whose}: the value \"{name}\" was not recognized, {instead}");
        if !self.0.contains(&note) {
            self.0.push(note);
        }
    }

    fn settle(&mut self, whose: &str, settings: &mut Settings) {
        for unknown in settings.settle_names(|key| key == REFUSED) {
            self.say(whose, &unknown);
        }
        let entries = match settings.unnoted(NOZZLE_EDITS) {
            Some(Value::Many(entries)) => entries.as_slice(),
            Some(Value::One(entry)) => std::slice::from_ref(entry),
            None => return,
        };
        let mut edits = NozzleEdits::read(entries);
        if self.settle_edits(&mut edits) {
            settings.insert(NOZZLE_EDITS, Value::Many(edits.stored()));
        }
    }

    /// Whether anything in them was not known.
    fn settle_edits(&mut self, edits: &mut NozzleEdits) -> bool {
        let ids: Vec<String> = edits.ids().map(str::to_owned).collect();
        let mut any = false;
        for id in ids {
            let mut own = edits.get(&id).cloned().unwrap_or_default();
            let found = own.settle_names(|_| false);
            if found.is_empty() {
                continue;
            }
            any = true;
            for unknown in &found {
                self.say(&format!("nozzle {id}'s own changes"), unknown);
            }
            edits.put(&id, own);
        }
        any
    }

    fn settle_pairs(&mut self, whose: &str, pairs: &mut [(String, String)]) {
        for (key, text) in pairs {
            let Some(unknown) = edge_config::unknown_name(key, &Value::One(text.clone())) else {
                continue;
            };
            self.say(whose, &unknown);
            *text = unknown.instead.unwrap_or_else(|| "nil".to_owned());
        }
    }
}

/// Settles what `loaded`, `chosen` and `overrides` have by a name that is not
/// known, and says each. The last two come back only where something in them
/// was another.
pub(crate) fn settle(
    loaded: &mut Loaded,
    chosen: &Chosen,
    overrides: &Overrides,
) -> (Option<(Chosen, Overrides)>, Vec<String>) {
    let mut notes = Notes::default();
    if let Some(project) = &mut loaded.settings {
        notes.settle("", project);
    }
    notes.settle("the plate", &mut loaded.plate_settings);
    for object in &mut loaded.own {
        let name = &object.name;
        notes.settle_pairs(&format!("object \"{name}\""), &mut object.settings);
        for volume in &mut object.volumes {
            let whose = match volume.name.as_str() {
                "" => format!("a part of object \"{name}\""),
                part => format!("\"{part}\" of object \"{name}\""),
            };
            notes.settle_pairs(&whose, &mut volume.settings);
        }
        for range in &mut object.ranges {
            let whose = format!("a height range of object \"{name}\"");
            notes.settle_pairs(&whose, &mut range.settings);
        }
    }

    let of_the_files = notes.0.len();
    let (mut presets, mut set) = (chosen.clone(), overrides.clone());
    for (kind, preset) in (presets.machine.iter_mut().map(|it| ("printer", it)))
        .chain(presets.process.iter_mut().map(|it| ("process", it)))
        .chain(presets.filaments.iter_mut().map(|it| ("filament", it)))
        .chain(set.own_processes.iter_mut().map(|it| ("process", it)))
    {
        let (name, settings) = preset;
        notes.settle(&format!("{kind} \"{name}\""), settings);
    }
    notes.settle("", &mut set.settings);
    for (what, own) in [
        ("filament", &mut set.filaments),
        ("nozzle", &mut set.extruders),
    ] {
        for (at, settings) in own.iter_mut().enumerate() {
            notes.settle(&format!("{what} {}", at + 1), settings);
        }
    }
    notes.settle_edits(&mut set.nozzle_edits);
    let changed = notes.0.len() > of_the_files;
    (changed.then_some((presets, set)), notes.0)
}
