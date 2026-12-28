//! "Synchronize nozzle information". For a Bambu Lab printer (Plater.cpp
//! `Sidebar::sync_nozzle_sizes_from_bambu_printer`): each extruder's nozzle
//! size and the nozzles in its rack, as the printer picked in Device last
//! reported them, become the project's. Only what a report names; nothing
//! is asked of the printer.
//!
//! For a Snapmaker U1 (Plater.cpp `m_printerinfo_syncbtn`, NozzleSync.cpp):
//! the nozzle of each toolhead, asked of the printer. All of one size, or a
//! mix its model has a preset for ("0.4+0.6"), and that preset is chosen;
//! with any other mix the person picks the preset's size ("Set Nozzle
//! Diameter") and each toolhead has its own over it.
//!
//! **Differs** from the reference:
//! - An extruder's flow is taken with its size. The reference puts it in by
//!   itself each time a plate is sliced while the printer is connected
//!   (`Plater::priv::update_background_process` "auto-match").
//! - It is one step of the history; there it cannot be taken back.
//! - On a printer with one nozzle of a size its model has no preset for, or
//!   on a preset with changes or of the person's own, that is said and
//!   nothing changed; there the size is set over the preset's.
//! - A U1's preset with changes, or of the person's own, stays, with the
//!   sizes set over it; there another is put in its place and the changes
//!   are gone without a word. A U1 that does not answer is said to; there
//!   nothing at all happens.

use std::sync::Arc;

use edge_engine::RackPlace;
use serde_json::{Value, json};

use super::super::filament_sync::OWN_SETTINGS;
use super::super::{Choices, File, Session, State, edit, i18n::tr, lock, settings::Basis};
use super::{HIGH_FLOW, STANDARD, Set, THICK, numbers, plausible, same, shown};
use crate::{
    hosts::snapmaker::is_u1,
    ultranet::machine::{Machine, Nozzle},
};

/// What a step of the history calls it.
const STEP: &str = "Synchronize nozzle information";

const NOT_REPORTED: &str = "No printer is connected, or it has not reported its nozzles yet. Connect the printer on the Device page, then sync again.";
const NO_SIZES: &str = "The printer did not report its nozzle sizes.";
const NO_PRESET: &str = "The printer has a %s mm nozzle, and no preset of its model for that size can be put in place of the one chosen. Choose the printer preset by hand.";

const NOT_CONNECTED: &str =
    "Printer not connected. Please go to the home page or the device page to connect the printer.";
const NO_NOZZLES: &str =
    "No nozzle information detected. Please go to the printer settings to configure the nozzle.";
const DIFFERENT: &str = "This printer reports different nozzle diameters on its tool heads. Pick the base nozzle size for the printer preset; you can then give each head its own diameter under Printer settings -> Extruder N, and route each feature to a head under Filaments for Features.";
const SYNCED: &str = "Nozzle settings synchronized successfully";

/// What a project was sliced with before its nozzles were taken from the
/// printer, or after.
pub(in crate::api) struct Synced {
    choices: Choices,
    replaced: Option<super::Replaced>,
    /// What the project has to be sliced with for these to be put back.
    onto: Choices,
}

/// Puts back what a step of the history carries and answers what was there.
/// Where something else was chosen since, the nozzles alone go back, and on
/// another printer nothing.
pub(in crate::api) fn swap_synced(state: &mut State, at: usize, step: Synced) -> Synced {
    let project = &mut state.projects[at];
    let now = project.choices.clone();
    if now == step.onto {
        project.choices = step.choices;
        let replaced = std::mem::replace(&mut project.replaced, step.replaced);
        project.dropped.clear();
        project.forget();
        return Synced {
            onto: project.choices.clone(),
            choices: now,
            replaced,
        };
    }
    if now.machine == step.onto.machine && now.machine == step.choices.machine {
        let nozzles = &mut project.choices.nozzles;
        nozzles.sizes.clone_from(&step.choices.nozzles.sizes);
        nozzles.flows.clone_from(&step.choices.nozzles.flows);
        nozzles.racks.clone_from(&step.choices.nozzles.racks);
        project.forget();
        return Synced {
            onto: project.choices.clone(),
            replaced: project.replaced.clone(),
            choices: now,
        };
    }
    step
}

/// The kind of a nozzle by the letter the printer gives it.
fn kind(nozzle: &Nozzle) -> Option<&'static str> {
    match nozzle.flow {
        'S' => Some(STANDARD),
        'H' | 'E' => Some(HIGH_FLOW),
        'U' => Some("TPU High Flow"),
        'T' => Some(THICK),
        _ => None,
    }
}

/// What a report names of a project's extruders, in the project's order.
#[derive(Debug, Default, PartialEq)]
struct Reported {
    /// Each one's size; none where it is not named.
    sizes: Vec<Option<f64>>,
    flows: Vec<Option<&'static str>>,
    /// The nozzle in each and then those of its rack; none for a place the
    /// printer says nothing usable of. Empty without a rack.
    racks: Vec<Vec<Option<RackPlace>>>,
    /// Whether the first of a rack is the one in the extruder.
    mounted: Vec<bool>,
}

/// `reported_extruder_nozzle_sizes`, `reported_rack_nozzles` and
/// `reported_sync_nozzle_sizes` (NozzleOverride.cpp, ToolSlots.cpp).
/// `physical`: the printer's number of each of the project's extruders.
fn reported(machine: &Machine, physical: &[i64]) -> Reported {
    let mut found = Reported::default();
    for &extruder in physical {
        let own = machine.nozzle_on(extruder).filter(|one| !one.on_rack());
        let mut size = own.map(|one| one.diameter).filter(|size| plausible(*size));
        let flow = own.filter(|_| size.is_some()).and_then(kind);
        // What a printer of before `device` says of its one nozzle.
        if size.is_none() && physical.len() == 1 && machine.nozzles.is_empty() {
            size = machine.nozzle_diameter.filter(|size| plausible(*size));
        }
        let mut rack: Vec<Option<RackPlace>> = Vec::new();
        let mounted = own.filter(|_| size.is_some());
        // The rack is at the main extruder.
        let mut places: Vec<&Nozzle> = (machine.nozzles.iter())
            .filter(|one| extruder == 0 && one.on_rack())
            .collect();
        places.sort_by_key(|one| one.place());
        let place_of = |one: &Nozzle| {
            (one.normal() && plausible(one.diameter)).then(|| RackPlace {
                size: one.diameter,
                kind: kind(one).unwrap_or(STANDARD),
            })
        };
        if places.iter().any(|one| place_of(one).is_some()) {
            // A rack whose nozzles are never in the extruder keeps each at
            // its place; one that lends it one has the others move up.
            let fixed = mounted.is_none() && places.iter().any(|one| one.addr.is_some());
            rack.extend(mounted.and_then(place_of).map(Some));
            for one in places {
                let Some(place) = place_of(one) else { continue };
                while fixed && (rack.len() as i64) < one.place() {
                    rack.push(None);
                }
                rack.push(Some(place));
            }
        }
        found.mounted.push(mounted.is_some());
        found
            .sizes
            .push(size.or_else(|| rack.iter().flatten().next().map(|place| place.size)));
        found.flows.push(flow);
        found.racks.push(rack);
    }
    found
}

/// What nozzles of several sizes are set over.
enum Mix {
    /// The preset of this variant, or the one there is.
    On(Option<String>),
    /// One of these, for the person to say.
    Pick(Vec<String>),
}

/// The nozzles a U1 names, by toolhead (NozzleSync.cpp `plan`). Where all it
/// names are of one size, that is the size of those it does not name too.
fn of_toolheads(heads: &[(f64, String)], count: usize) -> Reported {
    let mut sizes: Vec<Option<f64>> = (0..count)
        .map(|at| heads.get(at).map(|head| head.0))
        .map(|size| size.filter(|size| plausible(*size)))
        .collect();
    if let Some(one) = uniform(&sizes) {
        sizes.fill(Some(one));
    }
    let flow = |at: usize| match heads.get(at)?.1.as_str() {
        "standard" => Some(STANDARD),
        "high_flow" => Some(HIGH_FLOW),
        _ => None,
    };
    Reported {
        sizes,
        flows: (0..count).map(flow).collect(),
        racks: vec![Vec::new(); count],
        mounted: vec![true; count],
    }
}

/// The one size of all that are named.
fn uniform(sizes: &[Option<f64>]) -> Option<f64> {
    let mut named = sizes.iter().flatten().copied();
    let first = named.next()?;
    named.all(|size| same(size, first)).then_some(first)
}

impl Session {
    /// `nozzle_sync`: the nozzles of the printer picked in Device put in the
    /// project. Answers `{ project, changed, said [line] }`, or
    /// `{ problem }` with nothing changed. Of a U1 whose nozzles no preset
    /// has together, `{ pick { title, text, sizes } }`, and it is asked
    /// again with the `base` picked of them.
    pub(in crate::api) fn nozzle_sync(&self, args: &Value) -> Result<Value, String> {
        let problem = |text: String| Ok(json!({ "problem": text }));
        let (id, choices, file, replaced) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.replaced.clone(),
            )
        };
        if !choices.from_presets {
            return problem(tr(OWN_SETTINGS));
        }
        let basis = self.basis(&choices, file.as_deref())?;
        let Some(set) = Set::any(&choices, &basis) else {
            return problem(tr(NO_SIZES));
        };
        let model = (basis.printer())
            .and_then(|printer| printer.text("printer_model"))
            .unwrap_or_default();
        let count = set.preset.len();
        let u1 = is_u1(model);
        let found = if u1 {
            let (_, chosen) = self.target(args)?;
            if chosen.connection.print_host.trim().is_empty() {
                return problem(tr(NOT_CONNECTED));
            }
            let heads = self.host(args)?.nozzles().transpose()?;
            of_toolheads(&heads.unwrap_or_default(), count)
        } else {
            let machine = match self.bambu_here(model, NOT_REPORTED) {
                Ok((_, machine)) => machine,
                Err(why) => return problem(why),
            };
            let physical: Vec<i64> = match numbers(basis.printer(), "physical_extruder_map") {
                map if map.len() == count => map.iter().map(|one| *one as i64).collect(),
                _ if count == 2 => vec![1, 0],
                _ => (0..count as i64).collect(),
            };
            reported(&machine, &physical)
        };
        if found.sizes.iter().all(Option::is_none) {
            return problem(tr(if u1 { NO_NOZZLES } else { NO_SIZES }));
        }
        let variant = match u1 && uniform(&found.sizes).is_none() {
            true => match self.mixed_preset(args, &choices, file.as_deref(), &found.sizes)? {
                Mix::Pick(sizes) => {
                    return Ok(json!({ "pick": {
                        "title": tr("Set Nozzle Diameter"),
                        "text": tr(DIFFERENT),
                        "sizes": sizes,
                    } }));
                }
                Mix::On(variant) => variant,
            },
            false => None,
        };
        let done = match variant {
            None => self.nozzles_as(id, &choices, &basis, set, &found),
            Some(variant) => self.nozzles_on(id, &variant, &found),
        };
        let mut state = lock(&self.state);
        let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        if let Err(why) = done {
            // All of it or nothing.
            project.choices = choices;
            project.replaced = replaced;
            project.forget();
            return problem(why);
        }
        let changed = project.choices != choices;
        if changed {
            let before = Synced {
                choices,
                replaced,
                onto: project.choices.clone(),
            };
            edit::push_synced(project, STEP, file, before);
        }
        let now = (project.choices.clone(), project.file.clone());
        let detail = project.detail();
        drop(state);
        Ok(json!({
            "project": detail,
            "changed": changed,
            "said": (u1.then(|| tr(SYNCED)).into_iter())
                .chain(self.nozzles_said(&now.0, now.1, &found)?)
                .collect::<Vec<_>>(),
        }))
    }

    /// The preset for a U1 whose nozzles are of several sizes: the one of
    /// its model with just these (NozzleSync.cpp `match_machine_variant`),
    /// else the size the person picked, else what there is to pick from.
    /// None to leave the one it has.
    fn mixed_preset(
        &self,
        args: &Value,
        choices: &Choices,
        file: Option<&File>,
        sizes: &[Option<f64>],
    ) -> Result<Mix, String> {
        let (Some(vendor), Some(machine)) = (&choices.vendor, &choices.machine) else {
            return Ok(Mix::On(None));
        };
        let located = (self.located(vendor, machine))
            .filter(|_| choices.printer_over.is_empty() && self.is_vendors(choices));
        let Some((model, now)) = located else {
            return Ok(Mix::On(None));
        };
        for preset in &model.machines {
            let on = Choices {
                machine: Some(preset.name.clone()),
                ..choices.clone()
            };
            let own = numbers(self.basis(&on, file)?.printer(), "nozzle_diameter");
            if own.len() == sizes.len()
                && (own.iter().zip(sizes))
                    .all(|(own, size)| size.is_none_or(|size| same(size, *own)))
            {
                return Ok(Mix::On(
                    (preset.variant != now).then(|| preset.variant.clone()),
                ));
            }
        }
        let mut offered: Vec<(f64, String)> = (self.variants(choices).into_iter())
            .filter(|(one, _)| sizes.iter().flatten().any(|size| same(*size, *one)))
            .collect();
        offered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let offered: Vec<String> = offered.into_iter().map(|(_, variant)| variant).collect();
        Ok(match args.get("base").and_then(Value::as_str) {
            Some(base) if offered.iter().any(|one| one == base) => {
                Mix::On((base != now).then(|| base.to_owned()))
            }
            _ if offered.is_empty() => Mix::On(None),
            _ => Mix::Pick(offered),
        })
    }

    /// Puts what was reported in a project on another preset of its model.
    fn nozzles_on(&self, id: u32, variant: &str, found: &Reported) -> Result<(), String> {
        self.printer_select(&json!({ "project": id, "variant": variant }))?;
        let (choices, file) = self.chosen_now(id)?;
        let basis = self.basis(&choices, file.as_deref())?;
        let set = Set::any(&choices, &basis).ok_or_else(|| tr(NO_NOZZLES))?;
        self.nozzles_as(id, &choices, &basis, set, found)
    }

    /// Puts what was reported in a project.
    fn nozzles_as(
        &self,
        id: u32,
        choices: &Choices,
        basis: &Basis,
        mut set: Set,
        found: &Reported,
    ) -> Result<(), String> {
        let mut next = choices.nozzles.clone();
        if set.alone() {
            // One nozzle's size is its printer preset's.
            let size = found.sizes[0].ok_or_else(|| tr(NO_SIZES))?;
            if !same(size, set.size(0)) {
                let variant = (self.variants(choices).into_iter())
                    .find(|(one, _)| same(*one, size))
                    .filter(|_| choices.printer_over.is_empty() && self.is_vendors(choices))
                    .ok_or_else(|| tr(NO_PRESET).replace("%s", &shown(size)))?;
                self.printer_select(&json!({ "project": id, "variant": variant.1 }))?;
            }
        }
        let before = (set.own.clone(), set.flows.clone());
        for nozzle in 0..set.preset.len() {
            let mut change = json!({});
            if let Some(size) = found.sizes[nozzle].filter(|_| !set.alone()) {
                change["size"] = json!(size);
            }
            // A kind the printer's presets have no settings for stays out.
            if let Some(flow) = found.flows[nozzle]
                && (flow == STANDARD || flow == HIGH_FLOW && set.high)
                && set.flows[nozzle] != flow
            {
                change["flow"] = json!(flow);
            }
            Self::nozzle_put(&mut next, &mut set, basis, nozzle, &change)?;
        }
        // What says the same stays as it was written.
        if set.own == before.0 {
            next.sizes.clone_from(&choices.nozzles.sizes);
        }
        if set.flows == before.1 {
            next.flows.clone_from(&choices.nozzles.flows);
        }
        self.nozzles_fit(id, choices, basis, next, &set)?;
        if found.racks.iter().all(|rack| rack.len() < 2) {
            return Ok(());
        }
        // The racks, on the preset the sizes chose.
        let (choices, file) = self.chosen_now(id)?;
        let basis = self.basis(&choices, file.as_deref())?;
        let mut set = Set::any(&choices, &basis).ok_or_else(|| tr(NO_SIZES))?;
        let holds = numbers(basis.printer(), "extruder_max_nozzle_count");
        let mut next = choices.nozzles.clone();
        for (nozzle, rack) in found.racks.iter().enumerate() {
            let holds = holds.get(nozzle).map_or(1, |holds| *holds as usize);
            // One nozzle is no rack to choose from.
            let Some(first) = (rack.iter().flatten().next()).filter(|_| rack.len() > 1) else {
                continue;
            };
            if holds < 2 {
                continue;
            }
            let held = set.places(&basis).swap_remove(nozzle);
            let has_own = !set.racks[nozzle].is_empty();
            let places: Vec<String> = (rack.iter().take(holds).enumerate())
                .map(|(at, place)| match (place, held.get(at)) {
                    (Some(place), _) => format!("{}:{}", shown(place.size), place.kind),
                    // One the printer says nothing usable of: as it was.
                    (None, Some(held)) if has_own => {
                        format!("{}:{}", shown(held.size), held.kind)
                    }
                    (None, _) => format!("{}:{}", shown(first.size), set.flows[nozzle]),
                })
                .collect();
            Self::rack_put(&mut next, &set, &basis, nozzle, &json!(places))?;
            set.racks = next.racks.clone().unwrap_or_default();
            set.racks.resize(set.preset.len(), String::new());
            if let Some(own) = &next.sizes {
                set.own.clone_from(own);
            }
        }
        self.nozzles_fit(id, &choices, &basis, next, &set)?;
        Ok(())
    }

    fn chosen_now(&self, id: u32) -> Result<(Choices, Option<Arc<File>>), String> {
        let state = lock(&self.state);
        let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
        let project = &state.projects[at];
        Ok((project.choices.clone(), project.file.clone()))
    }

    /// What the reference's window says when it is done.
    fn nozzles_said(
        &self,
        choices: &Choices,
        file: Option<Arc<File>>,
        found: &Reported,
    ) -> Result<Vec<String>, String> {
        let basis = self.basis(choices, file.as_deref())?;
        let Some(set) = Set::any(choices, &basis) else {
            return Ok(Vec::new());
        };
        let sizes: Vec<String> = (0..set.preset.len())
            .map(|at| shown(set.size(at)))
            .collect();
        let mut said =
            vec![tr("Nozzle sizes in this project: %s mm.").replacen("%s", &sizes.join(", "), 1)];
        for (nozzle, places) in set.places(&basis).iter().enumerate() {
            if found.racks[nozzle].len() < 2 || places.is_empty() {
                continue;
            }
            let text = match found.mounted[nozzle] {
                true => "Rack of extruder %d: %s mm (slot 1 is the mounted nozzle).",
                false => "Rack of extruder %d: %s mm (slots in rack order).",
            };
            let held = edge_engine::rack_text(places, &set.flows[nozzle]).replace(',', ", ");
            said.push(
                tr(text)
                    .replacen("%d", &(nozzle + 1).to_string(), 1)
                    .replacen("%s", &held, 1),
            );
        }
        Ok(said)
    }
}
