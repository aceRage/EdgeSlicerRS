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

use serde_json::{Value, json};

use super::bambu_ams::{external, tray};
use crate::ultranet::{client::sequence, machine::Machine, pa_profiles::Profile};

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
