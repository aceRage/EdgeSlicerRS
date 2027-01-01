//! "Filament arrangement..." of a Bambu Lab printer with a left and a right
//! nozzle (DualNozzleSliceDialog.cpp, DualNozzleState.cpp;
//! BambuDualNozzleSync.cpp): which nozzle prints each filament of a plate,
//! and from which AMS slot. The plate keeps it in the project, with what it
//! was confirmed for, and is sliced by it
//! ([`edge_engine::Model::arrange_filaments`]).
//!
//! The page holds a map and slots while its window is open and hands them
//! back with what was done to them; everything else is worked out here.
//!
//! **Differs** from the reference:
//! - A plate nobody arranged is sliced by the automatic grouping without
//!   being asked about, as before. The reference asks before every plate's
//!   first slice. One that was arranged is asked about again when it no
//!   longer fits ([`Session::arrangement_due`]).
//! - It starts with what the plate's last slice came to, where there is one,
//!   and the sides set under "Print on".
//! - A filament on a nozzle that cannot print it is said, in the words the
//!   slice refuses it with, and cannot be confirmed.
//! - "Automatic" hands the plate back to the automatic grouping.
//! - The printer is the one picked in Device, and its nozzles are not put in
//!   the project: "Sync nozzle information" does that when it is asked to.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;
use edge_engine::{KeptOff, Model, NozzleChoice, PlateStamp};
use serde_json::{Value, json};

use super::{Choices, File, Session, i18n::tr, lock, needed, settings, slot};
use crate::ultranet::{
    client::Session as Link,
    machine::{Machine, holder_extruder},
    mapping::{self, Filament, Mapped, Sides},
    printers::matches,
};

/// The edit that keeps one.
pub(super) const EDIT: &str = "plate_arrange";

/// What a step of the history calls it.
pub(super) const TITLE: &str = "Confirm filament arrangement";

/// A slot's unit and place in it, as the printer numbers them.
type Place = (i64, i64);

/// A slot with a filament in it.
#[derive(Clone, Debug, PartialEq)]
struct Tray {
    at: Place,
    /// The nozzle it feeds, 0 left and 1 right.
    side: Option<usize>,
    /// A spool holder, no AMS.
    external: bool,
    name: String,
    colour: String,
    kind: String,
}

/// An AMS unit, or a spool holder with a spool.
#[derive(Clone, Debug, PartialEq)]
struct Unit {
    id: i64,
    side: Option<usize>,
    slots: usize,
    external: bool,
}

/// What a printer said of its spools and nozzles (`PrinterState`).
#[derive(Clone, Debug, Default, PartialEq)]
struct Printer {
    dev_id: String,
    units: Vec<Unit>,
    trays: Vec<Tray>,
    /// Each nozzle's side, size, kind, and whether it is fit to print.
    nozzles: Vec<(Option<usize>, String, &'static str, bool)>,
    /// The side with a rack, where some nozzle hangs in one.
    rack: Option<usize>,
}

/// A filament the plate prints in, from 1.
#[derive(Clone, Debug, PartialEq)]
struct Used {
    filament: usize,
    colour: String,
    kind: String,
}

/// A plate's arrangement: the side of every filament of the project, 1 left
/// and 2 right, and the slot of those that have one, by filament from 1.
#[derive(Clone, Debug, Default, PartialEq)]
struct Arranged {
    map: Vec<usize>,
    trays: BTreeMap<usize, Place>,
    /// Those that are to have none, though the printer has slots.
    none: BTreeSet<usize>,
}

/// What a plate was confirmed for (`Confirmation`).
#[derive(Clone, Debug, Default, PartialEq)]
struct Confirmed {
    dev_id: String,
    state: String,
    filaments: String,
    map: Vec<usize>,
    trays: BTreeMap<usize, Place>,
    synced: bool,
}

/// Why a plate is asked about (`ConfirmReason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    Never,
    Printer,
    State,
    NowSynced,
    Filaments,
    Map,
}

/// "RRGGBB" of a colour, empty for what is none (`norm_color`).
fn plain(colour: &str) -> String {
    let hex: String = (colour.chars())
        .filter(|c| *c != '#' && !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .take(6)
        .collect();
    let whole = hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit());
    if whole { hex } else { String::new() }
}

/// How far two colours are apart (`color_distance`): 0 for the same, about
/// 765 for black and white.
fn distance(a: &str, b: &str) -> f64 {
    let read = |colour: &str| -> Option<[f64; 3]> {
        let number = u32::from_str_radix(&plain(colour), 16).ok()?;
        Some([16, 8, 0].map(|by| f64::from((number >> by) & 0xFF)))
    };
    let (Some(a), Some(b)) = (read(a), read(b)) else {
        return 1000.0;
    };
    let red = (a[0] + b[0]) / 2.0;
    let [r, g, blue] = [0, 1, 2].map(|at| a[at] - b[at]);
    ((2.0 + red / 256.0) * r * r + 4.0 * g * g + (2.0 + (255.0 - red) / 256.0) * blue * blue).sqrt()
}

/// How badly a slot suits a filament: the colours' distance, and more where
/// both name a material and not the same.
fn cost(filament: &Used, tray: &Tray) -> f64 {
    let (own, its) = (&filament.kind, &tray.kind);
    let other = !own.is_empty() && !its.is_empty() && !own.eq_ignore_ascii_case(its);
    distance(&filament.colour, &tray.colour) + if other { 500.0 } else { 0.0 }
}

impl Printer {
    /// Of a report; `physical` is the printer's number of the left and of
    /// the right extruder.
    fn of(dev_id: &str, machine: &Machine, physical: [i64; 2]) -> Self {
        let side = |extruder: i64| physical.iter().position(|own| *own == extruder);
        let mut found = Self {
            dev_id: dev_id.to_owned(),
            ..Self::default()
        };
        for ams in &machine.ams {
            let Ok(id) = ams.id.parse::<i64>() else {
                continue;
            };
            if holder_extruder(id).is_some() {
                continue;
            }
            let own = side(ams.extruder);
            let one = ams.kind == 4 || (128..=153).contains(&id);
            found.units.push(Unit {
                id,
                side: own,
                slots: if one { 1 } else { 4 },
                external: false,
            });
            for tray in ams.trays.iter().filter(|tray| tray.exists && tray.ready()) {
                let Ok(place) = tray.id.parse::<i64>() else {
                    continue;
                };
                let name = machine.tray_name(machine.number(&ams.id, &tray.id));
                found.trays.push(Tray {
                    at: (id, place),
                    side: own,
                    external: false,
                    name: match one {
                        true => format!("HT-{name}"),
                        false => name,
                    },
                    colour: tray.color.clone(),
                    kind: tray.filament_type(),
                });
            }
        }
        // The spool holders after every AMS.
        for tray in machine.holders.iter().filter(|tray| tray.ready()) {
            let Some((id, extruder)) =
                (tray.id.parse::<i64>().ok()).and_then(|id| Some((id, holder_extruder(id)?)))
            else {
                continue;
            };
            let own = side(extruder);
            found.units.push(Unit {
                id,
                side: own,
                slots: 1,
                external: true,
            });
            found.trays.push(Tray {
                at: (id, 0),
                side: own,
                external: true,
                name: machine.tray_name(id),
                colour: tray.color.clone(),
                kind: tray.filament_type(),
            });
        }
        for nozzle in &machine.nozzles {
            let Some(at) = nozzle.position() else {
                continue;
            };
            // A rack is the main extruder's.
            let own = side(if at >= 0x10 { 0 } else { at });
            if at >= 0x10 {
                found.rack = own;
            }
            let size = format!("{:.1}", nozzle.diameter);
            let kind = super::nozzles::kind(nozzle).unwrap_or("Standard");
            found.nozzles.push((own, size, kind, nozzle.normal()));
        }
        found
    }

    /// A unit's name in the state an arrangement goes by, before its side.
    fn unit_key(id: i64, external: bool) -> String {
        format!("{}{id}@", if external { 'e' } else { 'a' })
    }

    /// A slot's words in there.
    fn tray_key(tray: &Tray) -> String {
        let own = format!("{}:{}", plain(&tray.colour), tray.kind.to_ascii_uppercase());
        match tray.external {
            true => own,
            false => format!("{}:{own}", tray.at.1),
        }
    }

    fn tray(&self, at: Place) -> Option<&Tray> {
        self.trays.iter().find(|tray| tray.at == at)
    }

    /// Whether an AMS with a filament in it feeds this side.
    fn has_ams(&self, side: usize) -> bool {
        (self.trays.iter()).any(|tray| !tray.external && tray.side == Some(side))
    }

    /// How many nozzles of `sizes`, each side's, a side has that can print.
    fn usable(&self, side: usize, sizes: [f64; 2]) -> Vec<&'static str> {
        (self.nozzles.iter())
            .filter(|(own, size, _, normal)| {
                let same = (size.parse::<f64>()).map_or(true, |size| {
                    sizes[side] <= 0.0 || (size - sizes[side]).abs() < 0.01
                });
                *own == Some(side) && *normal && same
            })
            .map(|(_, _, kind, _)| *kind)
            .collect()
    }

    /// What of its state an arrangement goes by (`state_fingerprint`, letter
    /// for letter: a project is confirmed in one program and opened in the
    /// other).
    fn fingerprint(&self) -> String {
        let number = |side: Option<usize>| side.map_or(-1, |side| side as i64);
        let mut units: Vec<String> = Vec::new();
        for unit in &self.units {
            let mut trays: Vec<String> = (self.trays.iter())
                .filter(|tray| tray.at.0 == unit.id)
                .map(Self::tray_key)
                .collect();
            trays.sort();
            let trays: String = trays.iter().map(|tray| format!("{tray},")).collect();
            let (key, side) = (Self::unit_key(unit.id, unit.external), number(unit.side));
            units.push(match unit.external {
                true => format!("{key}{side}[{trays}]"),
                false => format!("{key}{side}x{}[{trays}]", unit.slots),
            });
        }
        units.sort();
        let mut nozzles: Vec<String> = (self.nozzles.iter())
            .map(|(side, size, kind, normal)| {
                let bad = if *normal { "" } else { ":bad" };
                format!("n{}:{size}:{kind}{bad}", number(*side))
            })
            .collect();
        nozzles.sort();
        let parts: String = (units.iter().chain(&nozzles))
            .map(|part| format!("{part};"))
            .collect();
        format!("dev={};{parts}", self.dev_id)
    }

    /// What a side without a nozzle for the project has instead
    /// (BambuDualNozzleSync.cpp `nozzle_shortfall_text`).
    fn shortfall(&self, side: usize, sizes: [f64; 2]) -> String {
        let wanted = sizes[side];
        let own = || (self.nozzles.iter()).filter(|(own, ..)| *own == Some(side));
        let size = |text: &str| text.parse::<f64>().ok().filter(|size| *size > 0.0);
        let sizes: Vec<f64> = own().filter_map(|(_, text, ..)| size(text)).collect();
        let text = if wanted <= 0.0 || sizes.iter().any(|size| (size - wanted).abs() < 0.01) {
            tr("The %1% extruder has no usable nozzle. Check it before you print.")
        } else if self.rack == Some(side) {
            tr(
                "The %1% extruder and its rack have no usable %2% mm nozzle, which this project uses. Add one before you print.",
            )
            .replace("%2%", &wanted.to_string())
        } else if let Some(first) = sizes.first() {
            tr("The %1% extruder has a %2% mm nozzle, this project uses %3% mm. Change it before you print.")
                .replace("%2%", &first.to_string())
                .replace("%3%", &wanted.to_string())
        } else {
            tr(
                "The printer reports no nozzle size for the %1% extruder. This project uses %2% mm: check the nozzle before you print.",
            )
            .replace("%2%", &wanted.to_string())
        };
        text.replace("%1%", &side_word(side))
    }

    /// "2 x AMS, 1 x AMS HT, 6 nozzles (Standard)" (`side_summary`).
    fn summary(&self, side: usize, sizes: [f64; 2]) -> String {
        let count = |slots: usize| {
            let own = |unit: &&Unit| !unit.external && unit.side == Some(side);
            (self.units.iter().filter(own))
                .filter(|unit| unit.slots == slots)
                .count()
        };
        let mut parts = Vec::new();
        for (slots, name) in [(4, "AMS"), (1, "AMS HT")] {
            if count(slots) > 0 {
                parts.push(format!("{} x {name}", count(slots)));
            }
        }
        if parts.is_empty() {
            parts.push(tr("no AMS"));
        }
        if let Some(spool) = (self.trays.iter()).find(|one| one.external && one.side == Some(side))
        {
            parts.push(tr("external spool (%s)").replacen("%s", &spool.kind, 1));
        }
        if !self.nozzles.is_empty() {
            let own = self.usable(side, sizes);
            let mut kinds = own.clone();
            kinds.sort_unstable();
            kinds.dedup();
            parts.push(match own.len() {
                0 => tr("no usable nozzle"),
                n => format!("{} ({})", counted(n), kinds.join(", ")),
            });
        }
        parts.join(", ")
    }
}

/// "1 nozzle", "6 nozzles".
fn counted(nozzles: usize) -> String {
    tr(if nozzles == 1 {
        "%d nozzle"
    } else {
        "%d nozzles"
    })
    .replacen("%d", &nozzles.to_string(), 1)
}

/// Whether a filament belongs off a side and on the other one (`kept_off`).
fn kept_off(off: &KeptOff, filament: usize, side: usize) -> bool {
    off.off[side].contains(&filament) && !off.off[1 - side].contains(&filament)
}

impl Arranged {
    fn side(&self, filament: usize) -> usize {
        usize::from(self.map.get(filament - 1) == Some(&2))
    }

    /// Each filament on the nozzle that reaches what it prints, and with a
    /// printer's report on the side of the slot that suits it best, no slot
    /// twice while there are others (`propose_arrangement`). A spool holder
    /// stands in only for an AMS its side does not have.
    fn propose(&mut self, printer: Option<&Printer>, used: &[Used], off: &KeptOff) {
        for own in used {
            let side = self.side(own.filament);
            if kept_off(off, own.filament, side) {
                self.map[own.filament - 1] = 2 - side;
            }
            if printer.is_some() {
                self.trays.remove(&own.filament);
            }
        }
        let Some(printer) = printer else {
            return;
        };
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (f, own) in used.iter().enumerate() {
            for (t, tray) in printer.trays.iter().enumerate() {
                let Some(side) = tray.side else { continue };
                if tray.external && printer.has_ams(side) || kept_off(off, own.filament, side) {
                    continue;
                }
                pairs.push((cost(own, tray), f, t));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut of: Vec<Option<usize>> = vec![None; used.len()];
        for (_, f, t) in &pairs {
            if of[*f].is_none() && !of.contains(&Some(*t)) {
                of[*f] = Some(*t);
            }
        }
        // More filaments than slots: the rest share the one that suits them.
        for (_, f, t) in &pairs {
            of[*f].get_or_insert(*t);
        }
        for (own, tray) in used.iter().zip(of) {
            if let Some(tray) = tray.map(|tray| &printer.trays[tray])
                && let Some(side) = tray.side
            {
                self.map[own.filament - 1] = side + 1;
                self.trays.insert(own.filament, tray.at);
            }
        }
    }

    /// The slot on its side that suits a filament best, one no other has
    /// first (`pick_tray_for`).
    fn pick(&mut self, printer: Option<&Printer>, own: &Used) {
        let side = self.side(own.filament);
        self.trays.remove(&own.filament);
        let taken: Vec<Place> = self.trays.values().copied().collect();
        let on = |tray: &&Tray| tray.side == Some(side);
        let best = |free: bool| {
            (printer.iter())
                .flat_map(|printer| printer.trays.iter().filter(on))
                .filter(|tray| !free || !taken.contains(&tray.at))
                .min_by(|a, b| cost(own, a).total_cmp(&cost(own, b)))
        };
        if let Some(tray) = best(true).or_else(|| best(false)) {
            self.trays.insert(own.filament, tray.at);
        }
    }
}

impl Confirmed {
    /// Of a plate's own words; none for what is not one.
    fn read(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        if value["v"] != 1 {
            return None;
        }
        let words = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let own = Self {
            dev_id: words("dev"),
            state: words("state"),
            filaments: words("fils"),
            map: (value["map"].as_array().into_iter().flatten())
                .map(|on| on.as_u64().unwrap_or(1) as usize)
                .collect(),
            trays: (value["trays"].as_object().into_iter().flatten())
                .filter_map(|(filament, at)| {
                    let filament = filament.parse::<usize>().ok()?.checked_add(1)?;
                    Some((filament, place(at)?))
                })
                .collect(),
            synced: value["synced"] == true,
        };
        (!own.map.is_empty()).then_some(own)
    }

    fn written(&self) -> String {
        // By filament from 0, as the reference counts them there.
        let trays: serde_json::Map<String, Value> = (self.trays.iter())
            .map(|(filament, at)| ((filament - 1).to_string(), json!([at.0, at.1])))
            .collect();
        json!({
            "v": 1, "dev": self.dev_id, "state": self.state, "fils": self.filaments,
            "map": self.map, "synced": self.synced, "trays": trays,
        })
        .to_string()
    }

    /// Whether a slot holds what it did when the plate was confirmed.
    fn held(&self, tray: &Tray) -> bool {
        let (unit, own) = (
            Printer::unit_key(tray.at.0, tray.external),
            Printer::tray_key(tray),
        );
        (self.state.split(';'))
            .find_map(|part| part.strip_prefix(&unit)?.split_once('['))
            .is_some_and(|(_, trays)| trays.trim_end_matches(']').split(',').any(|was| was == own))
    }

    /// Whether and why the plate is asked about again (`needs_confirmation`).
    fn stale(&self, map: &[usize], used: &[Used], printer: Option<&Printer>) -> Option<Reason> {
        let on = |map: &[usize], filament: usize| map.get(filament - 1).copied().unwrap_or(1);
        if map.is_empty()
            || (used.iter()).any(|own| on(map, own.filament) != on(&self.map, own.filament))
        {
            return Some(Reason::Map);
        }
        if fingerprint(used) != self.filaments {
            return Some(Reason::Filaments);
        }
        // Without a report what was confirmed stands.
        let printer = printer?;
        if !self.synced {
            Some(Reason::NowSynced)
        } else if self.dev_id != printer.dev_id {
            Some(Reason::Printer)
        } else {
            (self.state != printer.fingerprint()).then_some(Reason::State)
        }
    }
}

/// What a plate prints with (`filaments_fingerprint`).
fn fingerprint(used: &[Used]) -> String {
    (used.iter())
        .map(|own| {
            format!(
                "{};",
                filament_key(own.filament - 1, &own.colour, &own.kind)
            )
        })
        .collect()
}

/// A filament in it, counted from 0.
fn filament_key(at: usize, colour: &str, kind: &str) -> String {
    format!("{at}:{}:{}", plain(colour), kind.to_ascii_uppercase())
}

/// `[unit, slot]`.
fn place(value: &Value) -> Option<Place> {
    match value.as_array()?.as_slice() {
        [unit, slot] => Some((unit.as_i64()?, slot.as_i64()?)),
        _ => None,
    }
}

impl Reason {
    fn said(why: Option<Self>) -> String {
        tr(match why {
            Some(Self::Printer) => {
                "A different printer is selected since this plate was last confirmed."
            }
            Some(Self::State) => {
                "The printer's spools or nozzles changed since this plate was last confirmed."
            }
            Some(Self::NowSynced) => {
                "This plate was confirmed without printer data; the printer is connected now."
            }
            Some(Self::Filaments) => "The plate's filaments changed since it was last confirmed.",
            Some(Self::Map) => "The plate's grouping changed since it was last confirmed.",
            Some(Self::Never) | None => {
                "Check which extruder prints each filament, and from which AMS slot, before slicing."
            }
        })
    }
}

/// A plate's reach as it was last worked out.
pub(super) struct Kept {
    project: u32,
    plate: u32,
    stamp: PlateStamp,
    settings: Settings,
    off: Result<KeptOff, String>,
}

/// What the window goes by.
struct Look {
    project: u32,
    plate: u32,
    /// Where it is among the plates, from 1.
    number: usize,
    /// How many filaments the project has.
    filaments: usize,
    used: Vec<Used>,
    off: Result<KeptOff, String>,
    /// The size of the left and the right nozzle.
    sizes: [f64; 2],
    /// The plate's own map, and what it was confirmed for.
    own: Option<Vec<usize>>,
    confirmed: Option<Confirmed>,
    /// Where the filaments go without one.
    start: Vec<usize>,
    /// The printer's report, else its name and why there is none.
    printer: Result<Printer, String>,
    name: String,
}

impl Look {
    fn stale(&self) -> Option<Reason> {
        match &self.confirmed {
            None => Some(Reason::Never),
            Some(was) => was.stale(
                self.own.as_deref().unwrap_or_default(),
                &self.used,
                self.printer.as_ref().ok(),
            ),
        }
    }
}

impl Session {
    /// Which nozzles the filaments of `plate` are to be kept off, as its
    /// slice will have it.
    fn plate_kept_off(
        &self,
        project: u32,
        plate: u32,
        choices: &Choices,
        file: &File,
    ) -> Result<KeptOff, String> {
        let global = self.items_global(project)?;
        let stamp = file.model.stamp(Some(plate));
        if let Some(kept) = &*lock(&self.arrangement)
            && (kept.project, kept.plate) == (project, plate)
            && kept.stamp == stamp
            && kept.settings == global
        {
            return kept.off.clone();
        }
        let basis = self.basis(choices, Some(file))?;
        let overrides = settings::overrides(choices, &basis);
        // The plate as it is without a map of its own, or with this one.
        let job = |map: Option<Vec<usize>>| {
            let mut model: Model = file.model.clone();
            model.arrange_filaments(plate, map.as_deref().map(|map| (map, "")))?;
            let loaded = model.place_for(Some(plate), &basis.chosen, &overrides)?;
            edge_engine::prepare(loaded, &basis.chosen, &overrides)
        };
        let filaments = file.model.filament_count().max(1);
        let off = job(None)
            .and_then(|own| {
                edge_engine::kept_off_with_supports(own, |side| {
                    job(Some(vec![side + 1; filaments]))
                })
            })
            .map_err(|error| error.to_string());
        *lock(&self.arrangement) = Some(Kept {
            project,
            plate,
            stamp,
            settings: global,
            off: off.clone(),
        });
        off
    }

    /// What the window of a plate goes by; none on a printer that has none,
    /// or for a plate that prints nothing.
    fn arrangement_look(&self, args: &Value, plate: Option<u32>) -> Result<Option<Look>, String> {
        let stage = self.stage_of(args)?;
        let Some(file) = &stage.file else {
            return Ok(None);
        };
        let Some(plate) = plate.or(stage.plate) else {
            return Ok(None);
        };
        let (choices, laid) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let laid = project.results.get(&slot(Some(plate))).map(|done| {
                (done.sliced.printed_nozzles().iter())
                    .map(|one| (one.filament, one.extruder))
                    .collect::<Vec<_>>()
            });
            (project.choices.clone(), laid)
        };
        let basis = self.basis(&choices, Some(file))?;
        if super::nozzles::choice(&choices, &basis) != Some(NozzleChoice::Sides) {
            return Ok(None);
        }
        let model = &file.model;
        let Some(at) = model.plates().iter().position(|held| held.id() == plate) else {
            return Err(format!("there is no plate {plate}"));
        };
        let held = &model.plates()[at];
        let off = self.plate_kept_off(stage.id, plate, &choices, file);
        let global = self.items_global(stage.id)?;
        let filaments = model.filament_count().max(1);
        let printed = match &off {
            Ok(off) => off.filaments.clone(),
            Err(_) => (model.filaments_printed(Some(plate), &global).into_iter())
                .filter(|own| (1..=filaments).contains(own))
                .collect(),
        };
        if printed.is_empty() {
            return Ok(None);
        }
        let kinds = global.texts("filament_type").unwrap_or_default();
        let colours = model.filament_colours();
        let word = |list: &[String], at: usize| list.get(at).cloned().unwrap_or_default();
        let used = (printed.iter())
            .map(|filament| Used {
                filament: *filament,
                colour: word(&colours, filament - 1),
                kind: word(kinds, filament - 1),
            })
            .collect();
        let numbers = |key: &str| -> Vec<f64> {
            (global.texts(key).unwrap_or_default().iter())
                .map(|one| one.trim().parse().unwrap_or(0.0))
                .collect()
        };
        // The project's map, over it what the last slice came to, over that
        // the sides set by hand.
        let mut start: Vec<usize> = numbers("filament_map")
            .iter()
            .map(|on| *on as usize)
            .collect();
        start.resize(filaments, 1);
        for (filament, extruder) in laid.into_iter().flatten() {
            if let Some(on) = start.get_mut(filament) {
                *on = extruder + 1;
            }
        }
        for (on, pin) in start.iter_mut().zip(numbers("filament_side_pin")) {
            if pin > 0.0 {
                *on = pin as usize;
            }
        }
        let sizes = numbers("nozzle_diameter");
        let physical = match numbers("physical_extruder_map")[..] {
            [left, right] => [left as i64, right as i64],
            _ => [1, 0],
        };
        let (printer, name) =
            self.arrangement_printer(global.text("printer_model").unwrap_or_default(), physical);
        Ok(Some(Look {
            project: stage.id,
            plate,
            number: at + 1,
            filaments,
            used,
            off,
            sizes: [0, 1].map(|at| sizes.get(at).copied().unwrap_or(0.0)),
            own: held.arranged(),
            confirmed: held.confirmation().and_then(Confirmed::read),
            start,
            printer,
            name,
        }))
    }

    /// What the printer picked in Device said, or why nothing of it is known
    /// (`update_status`), and its name.
    fn arrangement_printer(
        &self,
        model: &str,
        physical: [i64; 2],
    ) -> (Result<Printer, String>, String) {
        let Ok(printer) = self.bambu_printer(&json!({})) else {
            let said = "No printer is selected. You can slice with this arrangement, but it is not synced with a printer: check each filament's extruder by hand.";
            return (Err(tr(said)), String::new());
        };
        let name = printer.name.clone();
        let about = |said: &str| (Err(tr(said).replacen("%s", &name, 1)), name.clone());
        let models = self.bambu_models();
        let id = models.iter().find(|one| one.name == model);
        if id.is_some_and(|id| {
            !printer.model.is_empty() && !matches(&id.id, &printer.model, &models)
        }) {
            return about(
                "%s is a different printer model than this project's printer. Not synced: check the arrangement by hand.",
            );
        }
        let remote = self.bambu.client.remote(&printer.dev_id);
        if remote.session == Link::Connected && !remote.machine.ready() {
            return about(
                "Waiting for %s to report its AMS units and nozzles. Not synced: you can still slice, but check the arrangement by hand.",
            );
        }
        if remote.session != Link::Connected || !remote.machine.is_two() {
            return about(
                "%s is offline or has not reported yet. Not synced: you can slice, but check the arrangement by hand.",
            );
        }
        let found = Printer::of(&printer.dev_id, &remote.machine, physical);
        (Ok(found), name)
    }

    /// `arrangement`: the window of a plate. `{ plate?, map?, trays?, act? }`:
    /// without a map as it opens; else with what `act` does to the one given:
    /// `{ move, side }`, `{ slot, at }`, "swap", "auto". Answers null where
    /// there is none to arrange.
    pub(super) fn arrangement(&self, args: &Value) -> Result<Value, String> {
        let plate = number(args, "plate");
        let Some(look) = self.arrangement_look(args, plate)? else {
            return Ok(Value::Null);
        };
        let printer = look.printer.as_ref().ok();
        let none = KeptOff::default();
        let off = look.off.as_ref().unwrap_or(&none);
        let why = look.stale();
        let mut now = match args.get("map").filter(|map| !map.is_null()) {
            Some(_) => given(args, look.filaments)?,
            None => {
                // The plate's own; else the project's, each filament where
                // its nozzle reaches (DualNozzleSliceDialog's constructor).
                let was = look.confirmed.as_ref();
                let prior = look.own.clone().or_else(|| was.map(|was| was.map.clone()));
                let arranged = prior.is_some();
                let mut now = Arranged {
                    map: prior.unwrap_or_else(|| look.start.clone()),
                    trays: was.map(|was| was.trays.clone()).unwrap_or_default(),
                    none: BTreeSet::new(),
                };
                now.map.resize(look.filaments, 1);
                if !arranged {
                    now.propose(printer, &look.used, off);
                }
                now
            }
        };
        let of = |filament: usize| look.used.iter().find(|own| own.filament == filament);
        let act = args.get("act").unwrap_or(&Value::Null);
        match act.as_str() {
            Some("auto") => {
                now.none.clear();
                now.propose(printer, &look.used, off);
            }
            Some("swap") => {
                now.none.clear();
                for own in &look.used {
                    now.map[own.filament - 1] = 2 - now.side(own.filament);
                    now.trays.remove(&own.filament);
                }
            }
            Some(other) => return Err(format!("there is no act {other}")),
            None => {}
        }
        if let Some(own) = number(act, "move").and_then(|own| of(own as usize)) {
            now.map[own.filament - 1] = match number(act, "side") {
                Some(side @ 1..=2) => side as usize,
                _ => return Err("side was not given".into()),
            };
            now.trays.remove(&own.filament);
            now.none.remove(&own.filament);
        }
        if let Some(own) = number(act, "slot").and_then(|own| of(own as usize)) {
            if let Some(at) = place(&act["at"]) {
                now.none.remove(&own.filament);
                now.trays.insert(own.filament, at);
            } else {
                now.none.insert(own.filament);
                now.trays.remove(&own.filament);
            }
        }
        // One without a slot that is still there has the closest one, but
        // for one that was to have none. On a printer not heard of the slots
        // stay as they were.
        if let Some(printer) = printer {
            for own in &look.used {
                let kept =
                    (now.trays.get(&own.filament)).is_some_and(|at| printer.tray(*at).is_some());
                if !kept && !now.none.contains(&own.filament) {
                    now.pick(Some(printer), own);
                }
            }
        }
        Ok(look.told(&now, why))
    }

    /// `arrangement_due`: the first plate about to be sliced (`all`, or
    /// `plate`) that was arranged and is not as it was confirmed any more:
    /// `{ plate }`, else null.
    pub(super) fn arrangement_due(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let Some(file) = &stage.file else {
            return Ok(Value::Null);
        };
        let all = args.get("all").and_then(Value::as_bool) == Some(true);
        let one = number(args, "plate").or(stage.plate);
        for held in file.model.plates() {
            if (!all && Some(held.id()) != one) || held.confirmation().is_none() {
                continue;
            }
            if let Some(look) = self.arrangement_look(args, Some(held.id()))?
                && look.confirmed.is_some()
                && look.stale().is_some()
            {
                return Ok(json!({ "plate": look.plate }));
            }
        }
        Ok(Value::Null)
    }

    /// The slots a plate was confirmed with, put in what the send dialog
    /// matched by itself (`apply_confirmed_trays`); answers what is to be
    /// said of those that were not taken.
    ///
    /// **Differs** from the reference, which takes a slot whenever there is
    /// any spool in it, on any printer: here it has to be the printer the
    /// plate was confirmed for, the slot has to hold what it held then, and
    /// the filament has to be the one it was picked for.
    pub(super) fn confirmed_slots(
        &self,
        args: &Value,
        plate: u32,
        dev_id: &str,
        machine: &Machine,
        (filaments, sides): (&[Filament], &Sides),
        mapped: &mut [Mapped],
    ) -> Vec<String> {
        let Ok(stage) = self.stage_of(args) else {
            return Vec::new();
        };
        let plates = stage.file.iter().flat_map(|file| file.model.plates());
        let Some(was) = (plates.filter(|held| held.id() == plate))
            .find_map(|held| Confirmed::read(held.confirmation()?))
            .filter(|was| machine.ready() && !was.trays.is_empty())
        else {
            return Vec::new();
        };
        let mut said = Vec::new();
        if !was.synced || was.dev_id != dev_id {
            said.push(Reason::said(Some(match was.synced {
                true => Reason::Printer,
                false => Reason::NowSynced,
            })));
        } else {
            let printer = Printer::of(dev_id, machine, [0, 1].map(|side| sides.physical(side)));
            for filament in filaments {
                let Some(at) = was.trays.get(&(filament.id + 1)) else {
                    continue;
                };
                let number = machine.number(&at.0.to_string(), &at.1.to_string());
                let tray = printer.tray(*at);
                let key = filament_key(filament.id, &filament.color, &filament.kind);
                let why = match tray {
                    None => tr("Filament %d: slot %s is not loaded any more."),
                    Some(tray) if tray.side != Some(sides.side(filament.id)) => {
                        tr("Filament %d: slot %s feeds the other extruder.")
                    }
                    Some(tray) if !was.held(tray) => tr(
                        "Filament %d: slot %s holds another spool than when its arrangement was confirmed.",
                    ),
                    Some(_) if !was.filaments.split(';').any(|own| own == key) => {
                        tr("Filament %d is another one than when slot %s was confirmed for it.")
                    }
                    Some(_) => {
                        if let Some(own) = mapped.iter_mut().find(|own| own.id == filament.id) {
                            *own = mapping::picked(machine, filament.id, number);
                        }
                        continue;
                    }
                };
                let name = tray.map_or_else(|| machine.tray_name(number), |tray| tray.name.clone());
                said.push(
                    why.replacen("%d", &(filament.id + 1).to_string(), 1)
                        .replacen("%s", &name, 1),
                );
            }
        }
        if !said.is_empty() {
            said.push(tr(
                "The slots are matched by colour and type instead. Check them, or change the filament arrangement.",
            ));
        }
        said
    }

    /// The edit `plate_arrange`: keeps `{ plate, map, trays }` with what it
    /// is confirmed for now; without a map the plate goes back to the
    /// automatic grouping. Answers whether that changes anything.
    pub(super) fn arrange_plate(&self, model: &mut Model, args: &Value) -> Result<bool, String> {
        needed(args, "op")?;
        let plate = number(args, "plate").ok_or("plate was not given")?;
        let failed = |error: edge_engine::Failure| error.to_string();
        let before = {
            let held = model.plates().iter().find(|held| held.id() == plate);
            let held = held.ok_or_else(|| format!("there is no plate {plate}"))?;
            (held.arranged(), held.confirmation().map(str::to_owned))
        };
        if args.get("map").is_none_or(Value::is_null) {
            model.arrange_filaments(plate, None).map_err(failed)?;
            return Ok(before != (None, None));
        }
        let look = (self.arrangement_look(args, Some(plate))?)
            .ok_or("the plate has no filaments to arrange")?;
        let now = given(args, look.filaments)?;
        let printer = look.printer.as_ref().ok();
        let confirmed = Confirmed {
            dev_id: printer.map_or_else(String::new, |own| own.dev_id.clone()),
            state: printer.map_or_else(String::new, Printer::fingerprint),
            filaments: fingerprint(&look.used),
            map: now.map.clone(),
            trays: now.trays,
            synced: printer.is_some(),
        }
        .written();
        let changed = before != (Some(now.map.clone()), Some(confirmed.clone()));
        (model.arrange_filaments(plate, Some((&now.map, &confirmed)))).map_err(failed)?;
        Ok(changed)
    }
}

fn number(args: &Value, key: &str) -> Option<u32> {
    (args.get(key).and_then(Value::as_u64)).and_then(|number| u32::try_from(number).ok())
}

/// The arrangement the page holds.
fn given(args: &Value, filaments: usize) -> Result<Arranged, String> {
    let map: Vec<usize> = (args["map"].as_array().into_iter().flatten())
        .map(|on| on.as_u64().map_or(0, |on| on as usize))
        .collect();
    if map.len() != filaments || map.iter().any(|on| !(1..=2).contains(on)) {
        return Err("map: 1 or 2 for each filament is needed".into());
    }
    let trays = (args["trays"].as_object().into_iter().flatten())
        .filter_map(|(filament, at)| Some((filament.parse().ok()?, place(at)?)))
        .filter(|(filament, _)| (1..=filaments).contains(filament))
        .collect();
    let none = (args["none"].as_array().into_iter().flatten())
        .filter_map(|own| usize::try_from(own.as_u64()?).ok())
        .collect();
    Ok(Arranged { map, trays, none })
}

/// "left" or "right", as the texts name a side.
fn side_word(side: usize) -> String {
    tr(if side == 0 { "left" } else { "right" })
}

impl Look {
    fn told(&self, now: &Arranged, why: Option<Reason>) -> Value {
        let printer = self.printer.as_ref().ok();
        // What cannot be confirmed so, and what is only said.
        let (mut wrong, mut said) = (Vec::new(), Vec::new());
        let on = |side: usize| -> Vec<&Used> {
            (self.used.iter())
                .filter(|own| now.side(own.filament) == side)
                .collect()
        };
        for own in &self.used {
            let Some(at) = now.trays.get(&own.filament) else {
                continue;
            };
            let named = |text: &str, name: &str| {
                tr(text)
                    .replacen("%d", &own.filament.to_string(), 1)
                    .replacen("%s", name, 1)
            };
            match printer.map(|printer| printer.tray(*at)) {
                Some(Some(tray))
                    if (tray.side).is_some_and(|side| side != now.side(own.filament)) =>
                {
                    wrong.push(named(
                        "Filament %d: slot %s feeds the other extruder.",
                        &tray.name,
                    ));
                }
                Some(None) => said.push(named(
                    "Filament %d: slot %s is not loaded any more.",
                    &format!("{}-{}", at.0, at.1 + 1),
                )),
                _ => {}
            }
        }
        for side in 0..2 {
            let here = on(side);
            if here.is_empty() {
                continue;
            }
            if let Some(printer) = printer
                && !printer.nozzles.is_empty()
                && printer.usable(side, self.sizes).is_empty()
            {
                // The plate can be sliced before the nozzle is changed.
                said.push(printer.shortfall(side, self.sizes));
            }
            if let Ok(off) = &self.off {
                wrong.extend(
                    (here.iter()).filter_map(|own| off.refused[side].get(&own.filament).cloned()),
                );
                // Any filament on the other nozzle lays them there.
                if on(1 - side).is_empty() {
                    wrong.extend(off.support[side].clone());
                }
                if let Some(tower) = &off.tower[side] {
                    let numbers: Vec<String> =
                        here.iter().map(|own| own.filament.to_string()).collect();
                    wrong.push(tower.replace("%1%", &numbers.join(", ")));
                }
            }
        }
        // `all_on_one_side_with_trays_on_both`.
        let fed = |side: usize| {
            printer.is_some_and(|own| own.trays.iter().any(|tray| tray.side == Some(side)))
        };
        let one_side = (0..2).find(|side| on(1 - side).is_empty());
        let hint = one_side.filter(|_| self.used.len() > 1 && fed(0) && fed(1)).map(|side| {
            tr("Every filament is on the %s extruder, although the printer has spools on both. Automatic grouping can pick the wrong spool when colours are close - check this is what you want.")
                .replacen("%s", &side_word(side), 1)
        });
        let sides: Vec<Value> = (0..2)
            .map(|side| {
                let nozzles = printer
                    .filter(|printer| !printer.nozzles.is_empty())
                    .map(|printer| counted(printer.usable(side, self.sizes).len()));
                let trays: Vec<Value> = (printer.iter())
                    .flat_map(|printer| &printer.trays)
                    .filter(|tray| tray.side == Some(side))
                    .map(|tray| {
                        json!({
                            "at": [tray.at.0, tray.at.1], "name": tray.name, "type": tray.kind,
                            "colour": Some(plain(&tray.colour)).filter(|own| !own.is_empty()).map(|own| format!("#{own}")),
                        })
                    })
                    .collect();
                json!({
                    "title": tr(if side == 0 { "Left extruder" } else { "Right extruder" }),
                    "nozzles": nozzles, "trays": trays,
                })
            })
            .collect();
        let status = match &self.printer {
            Ok(own) => tr("Synced with %s. Left: %s. Right: %s.")
                .replacen("%s", &self.name, 1)
                .replacen("%s", &own.summary(0, self.sizes), 1)
                .replacen("%s", &own.summary(1, self.sizes), 1),
            Err(why) => why.clone(),
        };
        let filaments: Vec<Value> = (self.used.iter())
            .map(|own| {
                let kept = match &self.off {
                    Ok(off) => [0, 1].map(|side| kept_off(off, own.filament, side)),
                    Err(_) => [false; 2],
                };
                json!({
                    "filament": own.filament, "colour": own.colour, "type": own.kind,
                    "side": now.side(own.filament) + 1,
                    "slot": now.trays.get(&own.filament).map(|at| [at.0, at.1]),
                    "off": kept,
                })
            })
            .collect();
        let trays: serde_json::Map<String, Value> = (now.trays.iter())
            .map(|(filament, at)| (filament.to_string(), json!([at.0, at.1])))
            .collect();
        json!({
            "project": self.project,
            "plate": self.plate,
            "title": tr("Filament arrangement - Plate %d").replacen("%d", &self.number.to_string(), 1),
            "why": Reason::said(why),
            "arranged": self.own.is_some(),
            "synced": printer.is_some(),
            "status": status,
            "map": now.map,
            "trays": trays,
            "none": now.none,
            "sides": sides,
            "filaments": filaments,
            "hint": hint,
            "said": said,
            "wrong": wrong,
            // The slice will say the same, whatever the arrangement.
            "unknown": self.off.as_ref().err(),
        })
    }
}
