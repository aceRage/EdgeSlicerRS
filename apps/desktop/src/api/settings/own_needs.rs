//! What a change of a filament's or a printer's setting brings with it: a
//! value looked at as it is typed, and the settings that need one another.
//! The process settings' are in [`super::needs`]. A port of
//!
//! - the checks of `ConfigManipulation` that `TabFilament::build` and
//!   `TabFilament::update` call: the nozzle's temperature and its range,
//!   the chamber's temperature, the volumetric speed and the pressure
//!   advance model (src/slic3r/GUI/ConfigManipulation.cpp,
//!   src/libslic3r/GCode/AdaptivePAProcessor.cpp
//!   `validate_adaptive_pa_model`);
//! - the filament's and the printer's part of `Tab::on_value_change`, and
//!   what `TabFilament::toggle_options`, `TabPrinter::toggle_options` and
//!   `TabPrinter::update_input_shaper_menu` change by themselves
//!   (src/slic3r/GUI/Tab.cpp);
//! - `Preset::convert_pellet_flow_to_filament_diameter` and its reverse
//!   (src/libslic3r/Preset.hpp).
//!
//! The reference also corrects a preset that was read, or a filament whose
//! page is only looked at; here a value is changed with an edit alone, and
//! never without one.

use std::collections::BTreeMap;

use edge_config::Settings;

use super::filament_rules::entry;
use super::needs::Question;
use super::{tr, unescaped};
use crate::api::i18n::fill;

/// Chamber temperatures a filament goes soft above (ConfigManipulation.cpp
/// `check_chamber_temperature`).
const SAFE_CHAMBER: [(&str, i64); 7] = [
    ("PLA", 45),
    ("PLA-CF", 45),
    ("PVA", 45),
    ("TPU", 50),
    ("PETG", 55),
    ("PCTG", 55),
    ("PETG-CF", 55),
];

/// The least a filament may flow, in mm³/s.
const LEAST_FLOW: f64 = 0.5;

/// An edit of a filament's or a printer's page, once made.
pub(super) struct Edit<'a> {
    /// The setting, without its extruder.
    pub key: &'a str,
    /// The filament or the extruder it is of, from 0.
    pub index: usize,
    /// What the slice would get with the edit made, over the reference's
    /// defaults.
    pub settled: &'a Settings,
}

type Changes = BTreeMap<String, String>;

struct Pass<'a> {
    edit: Edit<'a>,
    answers: std::slice::Iter<'a, bool>,
    changes: Changes,
}

impl Pass<'_> {
    fn text(&self, key: &str) -> &str {
        entry(self.edit.settled, self.edit.index, key)
    }

    /// The printer's setting while a filament's is edited: its one value.
    fn printer(&self, key: &str) -> &str {
        entry(self.edit.settled, 0, key)
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.text(key).trim_end_matches('%').parse().ok()
    }

    fn whole(&self, key: &str) -> Option<i64> {
        self.number(key).map(|number| number as i64)
    }

    /// A notice, with one button. The same call comes again when it was
    /// read, with one answer more.
    fn tell(&mut self, title: &str, text: String) -> Result<(), Question> {
        match self.answers.next() {
            Some(_) => Ok(()),
            None => Err(Question {
                title: title.to_owned(),
                text,
                yes: tr("OK"),
                no: None,
            }),
        }
    }

    fn set(&mut self, key: &str, value: String) {
        if self.text(key) != value {
            self.changes.insert(key.to_owned(), value);
        }
    }
}

fn on(text: &str) -> bool {
    matches!(text, "1" | "true")
}

/// What an edit of a filament brings, or what to say first.
pub(super) fn filament(edit: Edit<'_>, answers: &[bool]) -> Result<Changes, Question> {
    let key = edit.key;
    let mut pass = Pass {
        edit,
        answers: answers.iter(),
        changes: Changes::new(),
    };
    let range = pass
        .whole("nozzle_temperature_range_low")
        .zip(pass.whole("nozzle_temperature_range_high"));
    match key {
        "nozzle_temperature_range_low" | "nozzle_temperature_range_high" => {
            if let Some((low, high)) = range {
                let mut said = String::new();
                if low < 190 || high > 300 {
                    said += &tr(
                        "The recommended minimum temperature is less than 190°C or the recommended maximum temperature is greater than 300°C.\n",
                    );
                }
                if low > high {
                    said += &tr(
                        "The recommended minimum temperature cannot be higher than the recommended maximum temperature.\n",
                    );
                }
                if !said.is_empty() {
                    said += &tr("Please check.\n");
                    pass.tell("", said)?;
                }
            }
        }
        "nozzle_temperature" | "nozzle_temperature_initial_layer" => {
            if let (Some((low, high)), Some(set)) = (range, pass.whole(key))
                && (set < low || set > high)
            {
                let mut said = tr(
                    "Nozzle may be blocked when the temperature is out of recommended range.\nPlease make sure whether to use the temperature to print.\n\n",
                );
                said += &tr("The recommended nozzle temperature for this filament type is [%d, %d] degrees Celsius.")
                    .replacen("%d", &low.to_string(), 1)
                    .replacen("%d", &high.to_string(), 1);
                pass.tell("", said)?;
            }
        }
        "adaptive_pressure_advance_model" => {
            if let Err(why) = pressure_model(&unescaped(pass.text(key))) {
                let said = tr("Adaptive Pressure Advance model validation failed:\n") + &why;
                pass.tell("", said)?;
            }
        }
        "chamber_temperature" | "chamber_minimal_temperature" => chamber(&mut pass, key)?,
        "filament_max_volumetric_speed" => {
            if pass.number(key).is_some_and(|flow| flow < LEAST_FLOW) {
                pass.tell("", tr("Too small max volumetric speed.\nReset to 0.5."))?;
                pass.set(key, LEAST_FLOW.to_string());
            }
        }
        "close_fan_the_first_x_layers" => {
            if pass.whole(key).is_some_and(|layers| layers > 0) {
                pass.set("initial_layer_fan_speed", "-1".to_owned());
            }
        }
        // A pellet's flow says how thick a filament it would be, and the
        // other way round.
        "pellet_flow_coefficient" => {
            if let Some(flow) = pass.number(key).filter(|flow| *flow > 0.0) {
                let diameter = (4.0 / (flow * std::f64::consts::PI)).sqrt();
                pass.set("filament_diameter", plain((diameter * 1e4).round() / 1e4));
            }
        }
        "filament_diameter" => {
            if let Some(diameter) = pass.number(key).filter(|diameter| *diameter > 0.0) {
                let flow = 4.0 / (diameter * diameter * std::f64::consts::PI);
                pass.set("pellet_flow_coefficient", plain(flow));
            }
        }
        "filament_long_retractions_when_cut" if on(pass.text(key)) => {
            pass.tell("", tr("Experimental feature: Retracting and cutting off the filament at a greater distance during filament changes to minimize flush. Although it can notably reduce flush, it may also elevate the risk of nozzle clogs or other printing complications. Please use with the latest printer firmware."))?;
        }
        _ => {}
    }
    Ok(pass.changes)
}

/// A number with no more than six digits behind the point.
fn plain(number: f64) -> String {
    format!("{}", (number * 1e6).round() / 1e6)
}

fn chamber(pass: &mut Pass<'_>, key: &str) -> Result<(), Question> {
    let Some(target) = pass.whole("chamber_temperature") else {
        return Ok(());
    };
    if key == "chamber_temperature" && on(pass.printer("support_chamber_temp_control")) {
        let kind = pass.text("filament_type");
        let safe = SAFE_CHAMBER.iter().find(|(name, _)| *name == kind);
        if let Some((_, most)) = safe
            && *most < target
        {
            let said = tr(
                "Current chamber temperature is higher than the material's safe temperature, this may result in material softening and clogging. The maximum safe temperature for the material is %d",
            );
            pass.tell("", said.replacen("%d", &most.to_string(), 1))?;
        }
    }
    if let Some(least) = pass.whole("chamber_minimal_temperature")
        && least > target
    {
        let said = tr(
            "The minimal chamber temperature (%d℃) is higher than the target chamber temperature (%d℃). The minimal value is the threshold at which printing starts while the chamber keeps heating toward the target, so it should not exceed it. It will be clamped to the target.",
        );
        let said =
            said.replacen("%d", &least.to_string(), 1)
                .replacen("%d", &target.to_string(), 1);
        pass.tell("", said)?;
        pass.set("chamber_minimal_temperature", target.to_string());
    }
    Ok(())
}

/// What is wrong with a pressure advance model, line by line: three
/// numbers, the pressure advance, the flow and the acceleration
/// (AdaptivePAProcessor.cpp `validate_adaptive_pa_model`).
fn pressure_model(model: &str) -> Result<(), String> {
    for (at, line) in model.lines().enumerate() {
        let line = line.trim_matches([' ', '\t', '\r', '\n']);
        if line.is_empty() {
            continue;
        }
        let wrong = |what: &str| Err(fill(&tr(what), &[&(at + 1)]));
        if !(line.chars()).all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' ' | '\t')) {
            return wrong("Line %1%: only numbers, commas and dots are allowed");
        }
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() != 3 {
            return wrong(
                "Line %1%: must contain exactly 3 comma-separated values (PA, flow, acceleration)",
            );
        }
        let numbers: Option<Vec<f64>> = (parts.iter())
            .map(|part| part.trim_matches([' ', '\t']).parse().ok())
            .collect();
        let Some([advance, flow, acceleration]) = numbers.as_deref().and_then(|n| n.first_chunk())
        else {
            return wrong("Line %1%: invalid numeric value");
        };
        if *advance >= 2.0 {
            return wrong("Line %1%: PA value must be less than 2");
        }
        if flow <= advance {
            return wrong("Line %1%: flow value must be greater than PA value");
        }
        if acceleration <= flow {
            return wrong("Line %1%: acceleration value must be greater than flow value");
        }
    }
    Ok(())
}

/// What an edit of a printer brings, or what to say first.
pub(super) fn printer(edit: Edit<'_>, answers: &[bool]) -> Result<Changes, Question> {
    let key = edit.key;
    let mut pass = Pass {
        edit,
        answers: answers.iter(),
        changes: Changes::new(),
    };
    match key {
        // Both need the filaments to come through one nozzle.
        "single_extruder_multi_material" if !on(pass.text(key)) => {
            pass.set("manual_filament_change", "0".to_owned());
            pass.set("purge_in_prime_tower", "0".to_owned());
        }
        "long_retractions_when_cut" if on(pass.text(key)) => {
            pass.tell("", tr("Experimental feature: Retracting and cutting off the filament at a greater distance during filament changes to minimize flush. Although it can notably reduce flush, it may also elevate the risk of nozzle clogs or other printing complications."))?;
        }
        // The flavor's own shapers, while one is written at all.
        "gcode_flavor" | "input_shaping_emit" if on(pass.text("input_shaping_emit")) => {
            let shapers = shapers(pass.text("gcode_flavor"));
            if !shapers.contains(&pass.text("input_shaping_type")) {
                pass.set("input_shaping_type", shapers[0].to_owned());
            }
        }
        // The flush reaches the tower through the printer's own G-code
        // (GCode/RequiredPlaceholders.cpp).
        "wipe_tower_type"
            if pass.text(key) == "type1"
                && !pass.text("change_filament_gcode").contains("flush_length") =>
        {
            let title = tr("Wipe tower type");
            let said = fill(
                &tr("%1%: this printer's %2% does not use the %3% placeholder, so %4%."),
                &[
                    &title,
                    &tr("Change filament G-code"),
                    &"flush_length",
                    &tr(
                        "Type 1 purges only the prime volume at a filament change and colours may bleed",
                    ),
                ],
            ) + "\n\n"
                + &tr(
                    "Add the placeholder to that G-code, or compare it with the system printer's in Machine G-code (Compare with system, and Review update when one is offered).",
                );
            pass.tell(&title, said)?;
        }
        _ => {}
    }
    Ok(pass.changes)
}

/// The input shapers a kind of firmware has (Tab.cpp
/// `input_shaper_types_for_flavor`), the one to begin with first.
fn shapers(flavor: &str) -> &'static [&'static str] {
    match flavor {
        "klipper" => &[
            "Default", "ZV", "MZV", "ZVD", "EI", "2HUMP_EI", "3HUMP_EI", "Disable",
        ],
        "reprapfirmware" => &[
            "Default", "MZV", "ZVD", "ZVDD", "ZVDDD", "EI2", "EI3", "DAA", "Disable",
        ],
        "marlin2" => &["ZV", "Disable"],
        _ => &["Default", "Disable"],
    }
}

#[cfg(test)]
mod tests;
