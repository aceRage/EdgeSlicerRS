//! "PA Profile" of a slot (AMSMaterialsSetting.cpp `on_select_cali_result`):
//! which of the printer's own flow dynamics results its filament is printed
//! with, or "Default".
//!
//! **Differs** from the reference, on purpose:
//! - The results are asked for with the size of the nozzle the slot feeds,
//!   and on two extruders those of that extruder and nozzle are listed. The
//!   reference takes the first nozzle, extruder 0 and "Standard" always.
//! - "Default" of an external spool is sent with its filament; the
//!   reference sends none.
//! - Nothing is sent of it while the printer has not answered: the slot
//!   keeps the profile it has.
//! - A new result is kept with the extruder and the nozzle of the slot it
//!   is made from. The reference's "New Flow Dynamic Calibration" names
//!   extruder -1 and leaves the nozzle's flow to chance.

use serde_json::{Value, json};

use super::bambu_ams::{external, tray};
use crate::ultranet::{client::sequence, machine::Machine, pa_profiles::Profile};
use crate::words::{fill, tr};

/// "Default": the printer goes by the filament alone.
pub const DEFAULT: i64 = -1;

/// The profile a slot is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub index: i64,
    /// As the list names it.
    pub name: String,
    /// The filament's id ("GFA00").
    pub filament: String,
}

/// A result to keep on the printer ("New Flow Dynamic Calibration",
/// CaliHistoryDialog.cpp; "Factor K" and "Name" of the wizard's save page).
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub name: String,
    pub k: f64,
    /// The filament's id ("GFA00") and its preset's own ("GFSA00_02").
    pub filament: String,
    pub setting_id: String,
}

/// CalibUtils.cpp `MIN_PA_K_VALUE`, `MAX_PA_K_VALUE`.
const FACTORS: std::ops::RangeInclusive<f64> = 0.0..=1.0;

/// How many a P1 or an A1 holds for a nozzle (`MAX_PA_HISTORY_RESULTS_NUMS`).
pub const MOST: usize = 16;

impl New {
    /// Why it cannot be kept (`CalibUtils::validate_input_name`,
    /// `validate_input_k_value`).
    pub fn wrong(&self) -> Option<String> {
        if self.name.chars().count() > 40 {
            return Some(tr("The name cannot exceed 40 characters."));
        }
        if self.name.trim().is_empty() {
            return Some(tr("The name cannot be empty."));
        }
        if !FACTORS.contains(&self.k) {
            let [least, most] = [FACTORS.start(), FACTORS.end()].map(|own| format!("{own:.1}"));
            let said = tr("Please input a valid value (K in %.1f~%.1f)");
            return Some(fill(&said, &[&least, &most]));
        }
        (self.filament.is_empty()).then(|| tr("The filament must be selected."))
    }
}

/// `command_set_pa_calibration` of one result measured by hand, for the
/// nozzle a slot feeds; `generate_nozzle_id` writes the nozzle.
pub fn keep(m: &Machine, unit: i64, new: &New) -> Value {
    let size = written(m, unit);
    let flow = match m.nozzle_on(side(m, unit)).map(|nozzle| nozzle.flow) {
        None | Some('S') => 'S',
        Some(_) => 'H',
    };
    json!({ "print": {
        "command": "extrusion_cali_set", "sequence_id": sequence(),
        "nozzle_diameter": size,
        "filaments": [{
            "tray_id": -1, "ams_id": 0, "slot_id": 0,
            "extruder_id": side(m, unit), "nozzle_id": format!("H{flow}00-{size}"),
            "nozzle_diameter": size,
            "filament_id": new.filament, "setting_id": new.setting_id, "name": new.name,
            "k_value": format!("{:.6}", new.k), "n_coef": "0.0",
        }],
    } })
}

/// Whether the printer keeps such results, and takes a question about them
/// (`cali_version`, `skip_auto_command_if_secured`).
pub fn has(m: &Machine) -> bool {
    m.cali_version.is_some_and(|version| version >= 0) && m.secured != Some(true)
}

/// The extruder a slot feeds.
fn side(m: &Machine, unit: i64) -> i64 {
    m.extruder_of(m.number(&unit.to_string(), "0")).unwrap_or(0)
}

/// The size of the nozzle a slot feeds.
pub fn diameter(m: &Machine, unit: i64) -> Option<f64> {
    (m.nozzle_on(side(m, unit)).map(|nozzle| nozzle.diameter))
        .filter(|size| *size > 0.0)
        .or(m.nozzle_diameter)
}

/// `to_string_nozzle_diameter`.
fn written(m: &Machine, unit: i64) -> String {
    format!("{:.1}", diameter(m, unit).unwrap_or(0.4))
}

/// `command_get_pa_calibration_tab`, as the reference's Device page asks.
pub fn question(m: &Machine, unit: i64) -> Value {
    json!({ "print": {
        "command": "extrusion_cali_get", "sequence_id": sequence(),
        "filament_id": "", "nozzle_diameter": written(m, unit),
    } })
}

/// Those of the printer's results that are of the slot's extruder and its
/// nozzle. What a result does not say does not rule it out.
pub fn listed(m: &Machine, unit: i64) -> Vec<&Profile> {
    let own = side(m, unit);
    let size = diameter(m, unit);
    let flow = m.nozzle_on(own).map(|nozzle| nozzle.flow);
    let fits = |profile: &&Profile| {
        !m.is_two()
            || (profile.extruder.is_none_or(|of| of == own)
                && (profile.flow.zip(flow)).is_none_or(|(of, flow)| of == flow))
    };
    let same = (m.pa.diameter.zip(size)).is_none_or(|(of, size)| (of - size).abs() < 0.01);
    m.pa.list.iter().filter(|_| same).filter(fits).collect()
}

/// The profile the slot has.
pub fn chosen(m: &Machine, unit: i64, slot: i64) -> i64 {
    (tray(m, unit, slot).and_then(|tray| tray.cali_idx)).unwrap_or(DEFAULT)
}

/// `commnad_select_pa_calibration`. An external spool is 255 and 0 to it,
/// and `tray_id` says which.
pub fn select(m: &Machine, unit: i64, slot: i64, choice: &Choice) -> Value {
    let (number, ams, slot) = if external(m, unit) {
        let own = if m.is_two() || m.is_rack() { unit } else { 254 };
        (own, 255, 0)
    } else {
        (m.number(&unit.to_string(), &slot.to_string()), unit, slot)
    };
    json!({ "print": {
        "command": "extrusion_cali_sel", "sequence_id": sequence(),
        "tray_id": number, "ams_id": ams, "slot_id": slot,
        "cali_idx": choice.index, "filament_id": choice.filament,
        "nozzle_diameter": written(m, unit),
    } })
}
