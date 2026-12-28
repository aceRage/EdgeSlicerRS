//! What holds "Slice" back before anything is sliced (MainFrame.cpp
//! `get_enable_slice_status`, Plater.cpp `is_plate_sliceable`): filaments
//! of very different temperatures on one plate, a filament the build plate
//! is too cold for, one of no flow, an object over the plate's edge or
//! higher than the printer prints. Which filaments a plate prints in, and
//! which a plate has no heat for, the engine says. What the file has on a
//! plate but stands wholly off it holds nothing back: it is left out, which
//! is said.

use std::collections::BTreeMap;

use edge_config::Settings;
use edge_engine::Overrides;
use serde_json::{Value, json};

use super::settings::{Basis, overrides};
use super::{Choices, File, Session, bed_of, edit, height_of, i18n::tr, lock, prefs, slot};

/// Why each plate, by number (0 for a file without any), is not sliced as
/// it is, and what is said of one that is.
#[derive(Default)]
pub(super) struct Held {
    pub(super) plates: BTreeMap<u32, String>,
    pub(super) warned: BTreeMap<u32, String>,
}

/// What is said of filaments of high and of low temperature on one plate
/// (`filament_temp_mixing_error_text`, `filament_temp_mixing_warning_text`).
fn mixed(high: &str, low: &str, allowed: bool) -> String {
    let said = format!(
        "{}\n\n{} {high}\n{} {low}",
        tr(
            "Detected both high and low temperature materials. Mixed printing may result in extruder clogging, nozzle damage, or layer adhesion issues."
        ),
        tr("High temperature:"),
        tr("Low temperature:"),
    );
    if allowed {
        return said;
    }
    format!(
        "{said}\n\n{}",
        tr(
            "To continue printing, enable \"Allow high/low temperature filament mixing\" in Preferences."
        )
    )
}

/// `text` in the call's language with `%1%` filled in.
fn filled(text: &str, with: &str) -> String {
    tr(text).replace("%1%", with)
}

/// What is said of the filaments the plates of `file` print in.
pub(super) fn by_filaments(choices: &Choices, basis: &Basis, file: &File, mixing: bool) -> Held {
    let settled = edge_engine::settled(
        &basis.chosen,
        &Overrides {
            profiles: None,
            ..overrides(choices, basis)
        },
        basis.project.as_deref(),
    );
    // What cannot be settled is said when slicing.
    let Ok(mut settled) = settled else {
        return Held::default();
    };
    let bed = settled.get("curr_bed_type").cloned();
    let mut held = Held::default();
    let plates: Vec<Option<u32>> = match file.plates.len() {
        0 => vec![None],
        _ => file.plates.iter().map(|plate| Some(plate.id)).collect(),
    };
    for plate in plates {
        let used = file.model.filaments_printed(plate, &settled);
        // A plate may have a bed type of its own. The reference goes by the
        // project's for all of them (`get_cold_plate_compat_state`).
        let own = (file.model.plates().iter())
            .find(|one| Some(one.id()) == plate)
            .and_then(|one| one.settings().bed_type);
        if let Some(bed) = own.map(edge_config::Value::One).or_else(|| bed.clone()) {
            settled.insert("curr_bed_type", bed);
        }
        let said = of_plate(&settled, plate, &used, mixing);
        for (list, said) in [(&mut held.plates, said.0), (&mut held.warned, said.1)] {
            if !said.is_empty() {
                list.insert(slot(plate), said.join("\n\n"));
            }
        }
    }
    held
}

/// Why a plate that prints in `used` is held back, and what is said of it
/// besides.
fn of_plate(
    settled: &Settings,
    plate: Option<u32>,
    used: &[usize],
    mixing: bool,
) -> (Vec<String>, Vec<String>) {
    let (mut held, mut warned) = (Vec::new(), Vec::new());
    let names = settled.texts("filament_settings_id").unwrap_or_default();
    let labels = |filaments: &[usize], between: &str| {
        let label = |filament: &usize| {
            let name = names.get(filament - 1).cloned();
            format!("[{filament}] {}", name.unwrap_or_else(|| tr("unknown")))
        };
        let all: Vec<String> = filaments.iter().map(label).collect();
        all.join(between)
    };
    let number = |key: &str, filament: usize| -> Option<f64> {
        let values = settled.floats(key).ok().flatten()?;
        *values.get(filament - 1)?
    };

    // Plater.cpp `check_filament_temp_mixing`.
    let hot = settled.texts("filament_is_high_temperature");
    let hot = |filament: &usize| {
        (hot.as_ref())
            .and_then(|hot| hot.get(filament - 1))
            .is_some_and(|value| matches!(value.trim(), "1" | "true"))
    };
    let (high, low): (Vec<usize>, Vec<usize>) = used.iter().copied().partition(hot);
    if !high.is_empty() && !low.is_empty() {
        let said = mixed(&labels(&high, ", "), &labels(&low, ", "), mixing);
        if mixing { &mut warned } else { &mut held }.push(said);
    }

    // What the engine refuses a Bambu Lab printer (Print.cpp `validate`),
    // and `get_cold_plate_compat_state`.
    let unheated = edge_engine::unheated(settled, used).unwrap_or_default();
    if unheated.refused {
        let shown = super::plate_label(&unheated.plate);
        let label = |filament: &usize| {
            tr("Plate %d: %s does not support filament %s")
                .replacen("%d", &plate.unwrap_or(1).to_string(), 1)
                .replacen("%s", &tr(shown), 1)
                .replacen("%s", &labels(&[*filament], ""), 1)
        };
        let all: Vec<String> = unheated.filaments.iter().map(label).collect();
        held.push(all.join("\n"));
    } else if settled.text("curr_bed_type") == Some("Supertack Plate") {
        let cold = |filament: &usize| {
            ["supertack_plate_temp_initial_layer", "supertack_plate_temp"]
                .iter()
                .any(|key| number(key, *filament).unwrap_or(0.0) <= 0.0)
        };
        let types = settled.texts("filament_type").unwrap_or_default();
        let soft = |filament: &usize| types.get(filament - 1).is_some_and(|kind| kind == "TPU");
        let cold: Vec<usize> = used.iter().copied().filter(cold).collect();
        let soft: Vec<usize> = used.iter().copied().filter(soft).collect();
        if !cold.is_empty() {
            held.push(filled(
                "The Cool Steel Plate is not recommended for %1%. To continue printing, set the bed temperature above 0°C for this filament.",
                &labels(&cold, ", "),
            ));
        } else if !soft.is_empty() {
            warned.push(filled(
                "The Cool Steel Plate is not recommended for %1%. It may be hard to remove. Use a textured PEI plate or heat the bed.",
                &labels(&soft, ", "),
            ));
        }
    }

    // `check_flow_ratio_zero`, `flow_ratio_zero_error_text`.
    let dry =
        |filament: &usize| number("filament_flow_ratio", *filament).is_some_and(|flow| flow <= 0.0);
    let dry: Vec<usize> = used.iter().copied().filter(dry).collect();
    if !dry.is_empty() {
        held.push(format!(
            "{}{} {}. {}",
            tr("Flow ratio is 0%, resulting in zero extrusion and no valid toolpath. "),
            tr("Filament(s):"),
            labels(&dry, "; "),
            tr("Please set the flow ratio to a value greater than 0.")
        ));
    }
    (held, warned)
}

impl Session {
    /// The plates that cannot be sliced as they are, by number (0 for a file
    /// without any), and why: the page's "Slice" is off for them. And what
    /// is said of others before they are sliced (`warned`).
    pub(super) fn held(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file, mixing) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let mixing = prefs::on(&state.store.data.prefs, prefs::MIXING);
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                mixing,
            )
        };
        let Some(file) = file else {
            return Ok(json!({ "project": id, "plates": {}, "warned": {}, "standing": [] }));
        };
        let printer = self.printer_of(&choices, Some(&file))?;
        let printer = printer.as_ref().map(|(_, printer)| printer);
        let bed = printer
            .and_then(|printer| bed_of(printer))
            .map(edge_engine::Bed::of);
        let edge = printer.and_then(|printer| edge_engine::BedEdge::in_settings(printer));
        let height = printer.and_then(|printer| height_of(printer));
        let towers = self.reckoner(id, &choices, &file);
        // A preset that is not found is said when slicing.
        let mut held = match self.fitted(id, choices, Some(&file)) {
            Ok((choices, basis)) => by_filaments(&choices, &basis, &file, mixing),
            Err(_) => Held::default(),
        };
        // The plates whose text goes by where their objects stand, which
        // may be out of date while one is dragged.
        let mut standing: Vec<u32> = Vec::new();
        for plate in &file.plates {
            let beside = |held: &mut Held, said: String| {
                held.warned
                    .entry(plate.id)
                    .and_modify(|text| *text = format!("{text}\n\n{said}"))
                    .or_insert(said);
            };
            if edit::over_the_edge(&file, bed.as_ref(), edge.as_ref(), height, Some(plate.id)) {
                held.plates.insert(plate.id, tr(edit::OVER_THE_EDGE));
                standing.push(plate.id);
            }
            // Where the head would strike what stands on it (Print.cpp
            // `Print::validate`), by the rule the slice refuses it by.
            if let (Some(bed), None) = (&bed, held.plates.get(&plate.id)) {
                let at = (file.model.plates().iter()).position(|own| own.id() == plate.id);
                let found = at
                    .zip(self.room_of(id, &file, plate.id))
                    .and_then(|(at, room)| file.model.clearances(bed, at, &room, &[]).ok());
                if let Some(found) = &found {
                    let (refused, advice) = super::clearances::said_of(found);
                    if !refused.is_empty() {
                        held.plates.insert(plate.id, refused);
                        standing.push(plate.id);
                    } else if !advice.is_empty() {
                        beside(&mut held, advice);
                        standing.push(plate.id);
                    }
                }
                // Printed layer by layer they may stand in one another's
                // outline, but seldom are meant to.
                if found.is_none_or(|found| !found.by_object) {
                    let close = file.model.crowded(bed, plate.id).unwrap_or_default();
                    let said: Vec<String> = (close.iter())
                        .map(|name| {
                            let said =
                                " is too close to others, there may be collisions when printing.";
                            format!("{name}{}", tr(said))
                        })
                        .collect();
                    if !said.is_empty() {
                        beside(&mut held, said.join("\n"));
                    }
                }
            }
            // Where its prime tower stands, by the rule the slice goes by.
            if let Some((refused, said)) = (towers.as_ref())
                .and_then(|towers| towers.tower(plate.id, &file.model))
                .and_then(|tower| super::plate_towers::said_of(&tower))
            {
                if refused {
                    (held.plates.entry(plate.id))
                        .and_modify(|text| *text = format!("{text}\n{said}"))
                        .or_insert(said);
                } else {
                    beside(&mut held, said);
                }
                standing.push(plate.id);
            }
            let strays = file.model.strays(bed.as_ref(), plate.id);
            if !strays.is_empty() {
                let said = filled(
                    "Off the plate, so left out of the print: %1%",
                    &strays.join(", "),
                );
                beside(&mut held, said);
            }
        }
        Ok(json!({
            "project": id, "plates": held.plates, "warned": held.warned, "standing": standing,
        }))
    }
}
