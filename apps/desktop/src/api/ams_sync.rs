//! "Synchronize filament list from AMS" (Plater.cpp `Sidebar::sync_ams_list`,
//! `build_filament_ams_list`; PresetBundle.cpp `sync_ams_list`): the
//! project's filaments become what the slots of a Bambu Lab printer's AMS
//! hold, in the order of its units, and the external spool of a printer
//! with one extruder after them.
//!
//! A slot's filament id becomes the preset of that id made for the
//! project's printer; none: the "Generic" one of its type, and that is
//! said. "Sync" after a first time keeps the preset of a slot that holds
//! the same filament id as then, so that one chosen by hand stays.
//!
//! **Differs** from the reference:
//! - It goes by the slots' names, not by their places in the list: there a
//!   slot that got empty moves the ones after it, and "Sync" gives each of
//!   those the preset of its neighbour. And what is kept has to be of the
//!   slot's type: the project may be another one than then.
//! - "Generic PA" is looked for by name and type; the reference takes the
//!   first name that begins so, a "Generic PA-CF" too.
//! - A slot no preset fits keeps the project's filament of its number where
//!   that is of its type; else it is left out and said. The reference keeps
//!   it whatever it is, and without one takes the first preset the printer
//!   has, of whatever material.
//! - Slots left out (empty, or of a filament the printer cannot name) are
//!   listed.
//! - A printer of another model than the project's is refused, as "Sync
//!   nozzle sizes" refuses it.
//! - Mixed filaments of filaments that stay are kept, and what printed in
//!   one that goes prints in one there is.

use serde_json::{Value, json};

use super::filament_sync::{Candidate, OWN_SETTINGS, base_name, rgb, same};
use super::i18n::tr;
use super::{Session, lock, printers};
use crate::ultranet::{
    client::Session as Link,
    machine::{Machine, Tray},
    printers::{Printer, matches},
};

/// What a step of the history calls it.
pub(super) const TITLE: &str = "Synchronize filament list from AMS";

pub(super) const NO_LIST: &str =
    "No AMS filaments. Please select a printer in 'Device' page to load AMS info.";
/// Said where the printer picked in Device is of another model.
pub(super) const OTHER_MODEL: &str = "The printer selected on the Device page (%s) is not a %s. Select that printer on the Device page, or select its printer profile here, then sync again.";
pub(super) const NOTHING_FITS: &str =
    "There are no compatible filaments, and sync is not performed.";

/// A slot and what it is called.
pub(super) struct Slot<'a> {
    pub(super) name: String,
    unit: String,
    tray: &'a Tray,
}

/// The printer's slots in the order of the list (`BambuExtruderMap::
/// ams_list_entry`: the unit's number times four and the slot's; the
/// external spool is 254).
pub(super) fn slots(machine: &Machine) -> Vec<Slot<'_>> {
    let mut found: Vec<((i64, i64), Slot<'_>)> = Vec::new();
    for ams in &machine.ams {
        let Ok(unit) = ams.id.parse::<i64>() else {
            continue;
        };
        for tray in &ams.trays {
            let Ok(slot) = tray.id.parse::<i64>() else {
                continue;
            };
            let name = machine.tray_name(machine.number(&ams.id, &tray.id));
            // An AMS HT, which has one slot.
            let name = match unit {
                128..=153 => format!("HT-{name}"),
                _ => name,
            };
            let unit_name = machine.unit_name(ams);
            found.push((
                (unit * 4 + slot, unit),
                Slot {
                    name,
                    unit: unit_name,
                    tray,
                },
            ));
        }
    }
    if let Some(tray) = &machine.external {
        let slot = Slot {
            name: "Ext".into(),
            unit: String::new(),
            tray,
        };
        found.push(((254, 254), slot));
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, slot)| slot).collect()
}

/// `#RRGGBB` of what a report writes, white for what is no colour.
fn hex(colour: &str) -> String {
    let [r, g, b] = rgb(colour).unwrap_or([255; 3]);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// How a slot came to its preset.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// By its filament id.
    Known,
    /// The "Generic" one of its type.
    Generic,
    /// None fits: the project's filament of its number stays.
    Stays,
}

/// The id a filament goes by now (`PresetCollection::resolve_filament_id`):
/// an older version wrote the preset's own in its place.
fn current_id<'a>(candidates: &'a [Candidate], id: &'a str) -> &'a str {
    let system = || candidates.iter().filter(|one| one.system);
    if system().any(|one| one.id == id) {
        return id;
    }
    let mut stands_for = system().filter(|one| one.setting_id == id && !one.id.is_empty());
    match stands_for.next() {
        Some(first) if stands_for.all(|other| other.id == first.id) => &first.id,
        _ => id,
    }
}

fn preset_for(candidates: &[Candidate], tray: &Tray) -> Option<(String, How)> {
    let id = current_id(candidates, &tray.setting_id);
    if let Some(found) = candidates.iter().find(|one| one.root && one.id == id) {
        return Some((found.name.clone(), How::Known));
    }
    let kind = tray.filament_type();
    let generic = format!("Generic {kind}");
    let of_type = || (candidates.iter()).filter(|one| one.system && same(&one.kind, &kind));
    of_type()
        .find(|one| same(base_name(&one.name), &generic))
        .or_else(|| of_type().find(|one| one.name.starts_with(&generic)))
        .map(|one| (one.name.clone(), How::Generic))
}

/// What the slots held then, by their names, in the order they went into
/// the project.
fn read_ids(text: &str) -> Vec<(&str, &str)> {
    text.split(',')
        .filter_map(|one| one.split_once('='))
        .collect()
}

impl Session {
    /// The Bambu Lab printer picked in Device and what it last reported,
    /// where it is connected and of the project's model (`model`, as its
    /// preset names it); else why not, `none` where there is none to ask.
    pub(super) fn bambu_here(&self, model: &str, none: &str) -> Result<(Printer, Machine), String> {
        let Ok(printer) = self.bambu_printer(&json!({})) else {
            return Err(tr(none));
        };
        let remote = self.bambu.client.remote(&printer.dev_id);
        if remote.session != Link::Connected {
            return Err(tr(none));
        }
        let models = self.bambu_models();
        let id = models.iter().find(|one| one.name == model);
        if id.is_some_and(|id| {
            !printer.model.is_empty() && !matches(&id.id, &printer.model, &models)
        }) {
            return Err(tr(OTHER_MODEL)
                .replacen("%s", &printer.name, 1)
                .replacen("%s", model, 1));
        }
        if !remote.machine.ready() {
            return Err(tr("Synchronizing device information"));
        }
        Ok((printer, remote.machine))
    }

    /// `ams_sync`: what "Synchronize filament list from AMS" would make of
    /// the project's filaments:
    /// `{ printer, dev_id, again, slots [{ name, unit, id, type, colour,
    /// colours, preset, generic, stays, kept }], left [{ name, unit, type, why }],
    /// unknowns, filaments, mixes }`, or `{ problem }` where there is
    /// nothing to take. `kept` is the preset "Sync" keeps, none where it
    /// changes; `again` whether a list was taken from this printer before.
    pub(super) fn ams_sync(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        if !choices.from_presets {
            return Ok(json!({ "problem": tr(OWN_SETTINGS) }));
        }
        let file = stage.file.as_deref();
        let settled = self.sliced_with(&choices, file);
        let model = (settled.as_ref())
            .and_then(|own| own.text("printer_model"))
            .unwrap_or_default();
        let (printer, machine) = match self.bambu_here(model, NO_LIST) {
            Ok(found) => found,
            Err(problem) => return Ok(json!({ "problem": problem })),
        };
        let slots = slots(&machine);
        if slots.is_empty() {
            return Ok(json!({ "problem": tr(NO_LIST) }));
        }
        let candidates = self.candidates(&choices)?;
        let kind_of = |name: &str| {
            (candidates.iter())
                .find(|one| one.name == name)
                .map(|one| one.kind.as_str())
        };
        let before = (lock(&self.state).store.data.ams_filaments)
            .get(&printer.dev_id)
            .cloned();
        let before = before.as_deref().map(read_ids);
        let mut taken: Vec<Value> = Vec::new();
        let mut left: Vec<Value> = Vec::new();
        for slot in &slots {
            let tray = slot.tray;
            let kind = tray.filament_type();
            let mut leave = |why: &str| {
                left.push(json!({
                    "name": slot.name, "unit": slot.unit, "type": tray.display_type(), "why": tr(why),
                }));
            };
            if tray.setting_id.is_empty() {
                leave(match tray.exists {
                    true => "Unknown filament: name it on the printer first",
                    false => "Empty",
                });
                continue;
            }
            let was = (choices.filaments.get(taken.len()))
                .filter(|name| kind_of(name).is_some_and(|its| same(its, &kind)))
                .cloned();
            let found = preset_for(&candidates, tray).or_else(|| Some((was?, How::Stays)));
            let Some((preset, how)) = found else {
                leave("No preset of this printer is made for it");
                continue;
            };
            let id = current_id(&candidates, &tray.setting_id);
            let kept = (before.iter().flatten())
                .position(|then| *then == (slot.name.as_str(), id))
                .and_then(|at| choices.filaments.get(at))
                .filter(|name| kind_of(name).is_some_and(|its| same(its, &kind)));
            let colours: Vec<String> = match tray.colors.len() {
                0 | 1 => Vec::new(),
                _ => tray.colors.iter().map(|one| hex(one)).collect(),
            };
            taken.push(json!({
                "name": slot.name,
                "unit": slot.unit,
                "id": id,
                "type": tray.display_type(),
                "colour": hex(&tray.color),
                "colours": colours,
                "preset": preset,
                "generic": how == How::Generic,
                "stays": how == How::Stays,
                "kept": kept,
            }));
        }
        if taken.is_empty() {
            return Ok(json!({ "problem": tr(NOTHING_FITS), "left": left }));
        }
        Ok(json!({
            "printer": printer.name,
            "dev_id": printer.dev_id,
            "again": before.is_some(),
            "unknowns": taken.iter().filter(|one| one["generic"] == true || one["stays"] == true).count(),
            "slots": taken,
            "left": left,
            "filaments": choices.filaments.len(),
            "mixes": file.is_some_and(|file| !file.model.mixed().is_empty()),
        }))
    }

    /// Keeps what the slots held as their filaments were taken: `{ dev_id,
    /// slots [{ name, id }] }`.
    pub(super) fn ams_taken(&self, ams: &Value) {
        let Some(dev_id) = ams["dev_id"].as_str() else {
            return;
        };
        let ids: Vec<String> = (ams["slots"].as_array().into_iter().flatten())
            .filter_map(|one| Some(format!("{}={}", one["name"].as_str()?, one["id"].as_str()?)))
            .collect();
        printers::keep(&mut lock(&self.state), |data| {
            data.ams_filaments.insert(dev_id.to_owned(), ids.join(","));
        });
    }
}
