//! What a Bambu Lab printer's AMS is told from its Device page: "Load" and
//! "Unload" (StatusPanel.cpp `on_ams_load_curr`, `on_ams_unload`,
//! `rack_slot_action`, `on_start_unload`), and what a slot is said to hold
//! (AMSMaterialsSetting.cpp). The messages are FilamentCommands.hpp's.
//!
//! **Differs** from the reference, on purpose:
//! - A slot whose state the printer has not told (what is loaded, whether
//!   filament is at the extruder, what the AMS is doing) can be neither
//!   loaded nor unloaded, and the page says which is missing. The reference
//!   counts an unknown filament switch as "filament is there".
//! - An external spool the printer has no filament for is not loaded: the
//!   reference sends it with a temperature of -1. Its phone page refuses it
//!   as here.
//! - While paused, only the external spool of a printer with one extruder
//!   is loaded and unloaded, as there; on two extruders the reference goes by
//!   `tray_now`, which names neither.
//! - "Edit" of an external spool on two extruders is of that spool; the
//!   reference's dialog shows and judges the one-extruder field `vt_tray`.

use serde_json::{Value, json};

use super::{
    Confirm,
    bambu_pa::{self, Choice},
};
use crate::ultranet::{
    client::sequence,
    machine::{Machine, Tray, holder_extruder, is_holder},
};
use crate::words::{fill, tr};

/// The temperatures a slot may be said to take (DeviceManager.hpp
/// `FILAMENT_MIN_TEMP`, `FILAMENT_MAX_TEMP`).
const COOLEST: i64 = 120;
const HOTTEST: i64 = 300;

/// A filament preset as a slot is told it.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    /// As the list names it.
    pub name: String,
    /// `tray_info_idx`: the filament's id ("GFA00").
    pub id: String,
    /// The preset's own ("GFSA00_02"), "" for a person's.
    pub setting_id: String,
    /// As `get_filament_type` gives it ("PLA", "PLA-S").
    pub kind: String,
    /// `nozzle_temperature_range_low`, `_high`.
    pub range: (i64, i64),
    /// What the reference's list of filaments an AMS does not take warns
    /// of, in the page's language.
    pub warning: Option<String>,
    /// Or that it does not go through an AMS at all.
    pub refused: Option<String>,
}

/// What only a Bambu Lab printer can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// A slot by the unit's id (0 to 3, 128 on for an AMS HT, 32 a rack's,
    /// 254 and 255 the external spools, 247 on a rack's) and its own.
    Load {
        unit: i64,
        slot: i64,
    },
    Unload {
        unit: i64,
        slot: i64,
    },
    /// "Unload" beside the extruder's buttons: whatever is in it.
    Withdraw,
    /// What a slot holds; none clears it ("Reset").
    Holds {
        unit: i64,
        slot: i64,
        /// "RRGGBBAA".
        filament: Option<(Filament, String)>,
        /// Its "PA Profile", none to leave the one it has.
        profile: Option<Choice>,
    },
    /// The "PA Profile" alone, of a Bambu spool read by its tag.
    Profile {
        unit: i64,
        slot: i64,
        choice: Choice,
    },
    /// A flow dynamics result to keep on the printer, for the nozzle a slot
    /// feeds. No slot goes by it yet.
    Keep {
        unit: i64,
        slot: i64,
        new: bambu_pa::New,
    },
    /// "AMS Dryness Control".
    Dry(super::bambu_drying::Dry),
    /// A switch of "AMS Settings" or "Print Options".
    Set(super::bambu_options::Set),
    /// "Calibration": the steps.
    Calibrate(Vec<String>),
    /// "Printer Parts".
    Nozzle(super::bambu_service::Nozzle),
}

/// What can be done with a slot: why not, or nothing where it can.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Allowed {
    pub unit: i64,
    pub slot: i64,
    pub load: Option<String>,
    pub unload: Option<String>,
    pub edit: Option<String>,
}

impl Allowed {
    pub fn json(&self) -> Value {
        json!({ "unit": self.unit, "slot": self.slot, "load": self.load, "unload": self.unload, "edit": self.edit })
    }
}

/// An external spool holder: a rack's, or a printer's with one or two
/// extruders.
pub(super) fn external(m: &Machine, unit: i64) -> bool {
    is_holder(unit) && (m.is_rack() || holder_extruder(unit).is_some())
}

/// A slot of a rack's own AMS, or one of its spool holders.
fn of_rack(m: &Machine, unit: i64) -> bool {
    m.is_rack()
        && (is_holder(unit)
            || (m.ams.iter()).any(|ams| ams.is_rack() && ams.id == unit.to_string()))
}

/// The tray of a slot by the ids the page names it by.
pub fn tray(m: &Machine, unit: i64, slot: i64) -> Option<&Tray> {
    if external(m, unit) {
        if m.is_two() || m.is_rack() {
            return m.holders.iter().find(|tray| tray.id == unit.to_string());
        }
        return m.external.as_ref().filter(|_| unit == 254);
    }
    let ams = m.ams.iter().find(|ams| ams.id == unit.to_string())?;
    ams.trays.iter().find(|tray| tray.id == slot.to_string())
}

/// What a slot is called.
pub fn name(m: &Machine, unit: i64, slot: i64) -> String {
    if external(m, unit) && !m.is_two() && !m.is_rack() {
        return tr("Ext Spool");
    }
    m.tray_name(m.number(&unit.to_string(), &slot.to_string()))
}

/// `tray_mid_temp`: the middle of a tray's range, -1 when it has none.
fn middle(tray: Option<&Tray>) -> i64 {
    tray.and_then(|tray| tray.range)
        .map_or(-1, |(low, high)| (low + high) / 2)
}

/// Why no filament can be moved now, whichever slot
/// (`update_ams_control_state`).
fn busy(m: &Machine, unit: i64) -> Option<String> {
    if m.print_status.is_empty() {
        return Some(tr("The printer has not said what it is doing yet."));
    }
    if m.printing() && !m.paused() {
        return Some(tr(
            "The printer is printing: filament cannot be loaded or unloaded now.",
        ));
    }
    if m.paused() && (m.is_two() || m.is_rack() || unit != 254) {
        return Some(tr(
            "A print is paused: only the external spool of a printer with one extruder can be loaded or unloaded now.",
        ));
    }
    match m.ams_doing() {
        None if m.has_ams() => Some(tr("The printer has not said what its AMS is doing.")),
        Some(1) => Some(tr("The AMS is already changing filament.")),
        _ => None,
    }
}

/// Whether filament is at the extruder a loaded slot feeds.
fn at_extruder(m: &Machine, unit: i64, slot: i64) -> Option<bool> {
    if (m.newer || m.is_two()) && !m.hotends.is_empty() {
        return (m.hotends.iter())
            .find(|e| (e.loaded).is_some_and(|(u, s)| u == unit && (s == slot || is_holder(unit))))
            .and_then(|e| e.filament);
    }
    m.at_the_extruder()
}

fn cannot_load(m: &Machine, unit: i64, slot: i64) -> Option<String> {
    let Some(held) = tray(m, unit, slot) else {
        return Some(tr("The printer does not report this slot."));
    };
    if let Some(why) = busy(m, unit) {
        return Some(why);
    }
    if !held.there() {
        return Some(if external(m, unit) {
            tr("Set what this spool is first: the printer does not know its filament.")
        } else {
            tr("The slot is empty.")
        });
    }
    match m.feeding(unit, slot) {
        None => Some(tr("The printer has not said which filament is loaded.")),
        Some(true) => Some(tr("This filament is loaded already.")),
        // l.3340: paused, only with nothing else in the extruder.
        Some(false) if m.paused() && m.tray_now != "255" => {
            Some(tr("Another filament is loaded. Unload it first."))
        }
        Some(false) => None,
    }
}

fn cannot_unload(m: &Machine, unit: i64, slot: i64) -> Option<String> {
    if tray(m, unit, slot).is_none() {
        return Some(tr("The printer does not report this slot."));
    }
    if let Some(why) = busy(m, unit) {
        return Some(why);
    }
    // A rack's slot draws back into its own feeder, whatever is loaded
    // (RemoteControl.cpp l.1026).
    if of_rack(m, unit) {
        return None;
    }
    match m.feeding(unit, slot) {
        None => return Some(tr("The printer has not said which filament is loaded.")),
        Some(false) => return Some(tr("This filament is not the one loaded.")),
        Some(true) => {}
    }
    match at_extruder(m, unit, slot) {
        None => Some(tr(
            "The printer has not said whether filament is at the extruder.",
        )),
        Some(false) => Some(tr("There is no filament at the extruder.")),
        Some(true) => None,
    }
}

const TAGGED: &str =
    "This Bambu spool's colour and type are read from its RFID tag and cannot be changed here.";

/// `AMSMaterialsSetting::enable_confirm_button`, `on_clr_picker`.
fn cannot_edit(m: &Machine, unit: i64, slot: i64) -> Option<String> {
    let Some(held) = tray(m, unit, slot) else {
        return Some(tr("The printer does not report this slot."));
    };
    // Its "PA Profile" can still be chosen.
    if held.tagged() && !bambu_pa::has(m) {
        return Some(tr(TAGGED));
    }
    if m.print_status.is_empty() {
        return Some(tr("The printer has not said what it is doing yet."));
    }
    if m.printing() && !m.edit_in_print {
        return Some(tr(if external(m, unit) {
            "Setting Virtual slot information while printing is not supported"
        } else {
            "Setting AMS slot information while printing is not supported"
        }));
    }
    // `slot_has_spool`: an external spool counts as there.
    (!external(m, unit) && !held.there()).then(|| tr("The slot is empty."))
}

pub fn allowed(m: &Machine, unit: i64, slot: i64) -> Allowed {
    Allowed {
        unit,
        slot,
        load: cannot_load(m, unit, slot),
        unload: cannot_unload(m, unit, slot),
        edit: cannot_edit(m, unit, slot),
    }
}

/// Whether "Unload" stands beside the extruder's buttons
/// (`can_unload_filament`), and why it cannot be pressed: on a printer with
/// one extruder and no rack, without an AMS, or when filament is in the
/// extruder that no slot is known for.
pub fn withdraw(m: &Machine) -> Option<Option<String>> {
    if m.is_two() || m.is_rack() {
        return None;
    }
    let orphan =
        m.ams_doing() == Some(0) && m.at_the_extruder() == Some(true) && m.tray_now == "255";
    if m.has_ams() && !orphan {
        return None;
    }
    let why = if m.print_status.is_empty() {
        Some(tr("The printer has not said what it is doing yet."))
    } else if m.printing() && !m.paused() {
        Some(tr(super::MOVING))
    } else {
        match m.at_the_extruder() {
            None => Some(tr(
                "The printer has not said whether filament is at the extruder.",
            )),
            Some(false) => Some(tr("There is no filament at the extruder.")),
            Some(true) => None,
        }
    };
    Some(why)
}

/// `ams_change_filament_json`, `rack_change_filament_json`.
fn change(m: &Machine, load: bool, unit: i64, slot: i64) -> Value {
    let rack = of_rack(m, unit);
    let holder = is_holder(unit);
    let target = tray(m, unit, slot);
    let current = m.current_tray();
    let (now, then) = match () {
        () if rack => (middle(current), middle(target)),
        // `command_ams_change_filament`'s defaults, which an unload keeps.
        () if !load => (210, 210),
        () if holder => (middle(target), middle(target)),
        // Both or neither: with nothing loaded the printer picks.
        () if current.is_none() => (-1, -1),
        () => (middle(current), middle(target)),
    };
    // The one spool holder of a printer with one extruder is 255 to it.
    let id = if unit == 254 && !rack && !m.is_two() {
        255
    } else {
        unit
    };
    let mut order = json!({
        "command": "ams_change_filament", "sequence_id": sequence(),
        "curr_temp": now, "tar_temp": then, "ams_id": id,
    });
    if load {
        // AMS 1's first slot is 0 either way.
        order["target"] = json!(if unit < 16 { unit * 4 + slot } else { id });
        order["slot_id"] = json!(if holder { 0 } else { slot });
    } else {
        order["target"] = json!(255);
        order["slot_id"] = json!(if rack && !holder { 255 - slot } else { 255 });
    }
    if rack {
        order["extruder_id"] = json!(0);
    }
    json!({ "print": order })
}

/// `ams_filament_setting_json`.
fn holds(m: &Machine, unit: i64, slot: i64, filament: Option<&(Filament, String)>) -> Value {
    let spool = unit == 254 || unit == 255;
    let ams = if spool && !m.is_two() { 255 } else { unit };
    let (id, setting, kind, range, color) = match filament {
        Some((f, color)) => (&*f.id, &*f.setting_id, &*f.kind, f.range, color.as_str()),
        // `on_select_reset`.
        None => ("", "", "", (0, 0), "FFFFFF00"),
    };
    json!({ "print": {
        "command": "ams_filament_setting", "sequence_id": sequence(),
        "ams_id": ams, "slot_id": slot, "tray_id": if spool { 254 } else { slot },
        "tray_info_idx": id, "setting_id": setting, "tray_color": color,
        "nozzle_temp_min": range.0, "nozzle_temp_max": range.1, "tray_type": kind,
    } })
}

/// What a slot holds, for a question: "A1 (PLA)".
fn said(m: &Machine, unit: i64, slot: i64) -> String {
    let name = name(m, unit, slot);
    match tray(m, unit, slot).map(Tray::display_type) {
        Some(kind) if !kind.is_empty() => format!("{name} ({kind})"),
        _ => name,
    }
}

/// The question an order asks first and the message it is, or why it cannot
/// be done now. Asked again when it is confirmed.
pub fn order(m: &Machine, order: &Order, printer: &str) -> Result<(Confirm, Value), String> {
    let refuse = |why: Option<String>| why.map_or(Ok(()), Err);
    let confirm = |title: &str, mut lines: Vec<String>, check: bool| {
        if check {
            lines.push(tr(super::CHECK));
        }
        Confirm {
            title: tr(title),
            lines,
            ok: tr("Confirm"),
        }
    };
    Ok(match order {
        Order::Dry(dry) => return super::bambu_drying::order(m, dry, printer),
        Order::Set(set) => return super::bambu_options::order(m, set, printer),
        Order::Calibrate(steps) => return super::bambu_service::calibrate(m, steps, printer),
        Order::Nozzle(nozzle) => return super::bambu_service::set_nozzle(m, nozzle, printer),
        Order::Load { unit, slot } => {
            refuse(cannot_load(m, *unit, *slot))?;
            let line = fill(
                &tr(
                    "Load %s on %s? The nozzle heats, and any other filament in it is drawn back first.",
                ),
                &[&said(m, *unit, *slot), &printer],
            );
            (
                confirm("Load", vec![line], true),
                change(m, true, *unit, *slot),
            )
        }
        Order::Unload { unit, slot } => {
            refuse(cannot_unload(m, *unit, *slot))?;
            let line = fill(
                &tr("Unload %s on %s? The nozzle heats, and the filament is cut and drawn back."),
                &[&said(m, *unit, *slot), &printer],
            );
            (
                confirm("Unload", vec![line], true),
                change(m, false, *unit, *slot),
            )
        }
        Order::Profile { unit, slot, choice } => {
            refuse(cannot_edit(m, *unit, *slot))?;
            let line = fill(&tr("%s on %s."), &[&name(m, *unit, *slot), &printer]);
            (
                confirm("AMS Materials Setting", vec![line, named(choice)], false),
                bambu_pa::select(m, *unit, *slot, choice),
            )
        }
        Order::Keep { unit, slot, new } => {
            refuse(new.wrong())?;
            if !bambu_pa::has(m) {
                return Err(tr("The printer keeps no flow dynamics results."));
            }
            refuse(cannot_edit(m, *unit, *slot))?;
            let listed = bambu_pa::listed(m, *unit);
            let mut lines = vec![fill(
                &tr("Save %s with factor K %s for the %s mm nozzle on %s?"),
                &[
                    &new.name,
                    &format!("{:.3}", new.k),
                    &bambu_pa::diameter(m, *unit).unwrap_or(0.4),
                    &printer,
                ],
            )];
            if (listed.iter()).any(|own| own.name == new.name && own.filament == new.filament) {
                lines.push(fill(
                    &tr(
                        "There is already a historical calibration result with the same name: %s. Only one of the results with the same name is saved. Are you sure you want to override the historical result?",
                    ),
                    &[&new.name],
                ));
            } else if listed.len() >= bambu_pa::MOST {
                lines.push(fill(
                    &tr(
                        "The printer has %s results for this nozzle already. A P1 or A1 holds no more and would not save this one.",
                    ),
                    &[&listed.len()],
                ));
            }
            (
                confirm("New Flow Dynamic Calibration", lines, false),
                bambu_pa::keep(m, *unit, new),
            )
        }
        Order::Withdraw => {
            refuse(withdraw(m).unwrap_or_else(|| Some(tr(super::NOT_HERE))))?;
            let line = fill(
                &tr(
                    "Unload the filament in the extruder of %s? The nozzle heats, and the filament is drawn back.",
                ),
                &[&printer],
            );
            // `command_ams_change_filament(false, "255", "255")`.
            (
                confirm("Unload", vec![line], true),
                change(m, false, 255, 255),
            )
        }
        Order::Holds {
            unit,
            slot,
            filament,
            profile,
        } => {
            refuse(cannot_edit(m, *unit, *slot))?;
            if tray(m, *unit, *slot).is_some_and(Tray::tagged) {
                return Err(tr(TAGGED));
            }
            let name = name(m, *unit, *slot);
            let mut lines = match filament {
                None => vec![
                    tr("Are you sure you want to clear the filament information?"),
                    fill(&tr("%s on %s."), &[&name, &printer]),
                ],
                Some((f, color)) => {
                    // The reference only warns of a range outside this.
                    let (low, high) = f.range;
                    if low < COOLEST || high > HOTTEST || low > high {
                        return Err(fill(
                            &tr("%s has no nozzle temperature range between %s and %s °C."),
                            &[&f.name, &COOLEST, &HOTTEST],
                        ));
                    }
                    if f.id.is_empty() || f.kind.is_empty() {
                        return Err(tr("You need to select the material type and color first."));
                    }
                    if let Some(why) = &f.refused {
                        return Err(why.clone());
                    }
                    if color.len() != 8 || !color.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(tr("You need to select the material type and color first."));
                    }
                    let set = fill(
                        &tr("Set %s on %s to %s, #%s, %s-%s °C?"),
                        &[&name, &printer, &f.name, &&color[..6], &low, &high],
                    );
                    f.warning.iter().cloned().chain([set]).collect()
                }
            };
            lines.extend(profile.as_ref().map(named));
            (
                confirm("AMS Materials Setting", lines, false),
                holds(m, *unit, *slot, filament.as_ref()),
            )
        }
    })
}

/// "PA Profile: Default", for a question.
fn named(choice: &Choice) -> String {
    format!("{}: {}", tr("PA Profile"), choice.name)
}

/// What is sent after an order's own message: the "PA Profile" of what the
/// slot has just been said to hold.
pub fn after(m: &Machine, order: &Order) -> Option<Value> {
    match order {
        Order::Holds {
            unit,
            slot,
            profile: Some(choice),
            ..
        } => Some(bambu_pa::select(m, *unit, *slot, choice)),
        _ => None,
    }
}

/// An order read from the page's arguments, but what a slot holds, which
/// needs the presets (`api/bambu_ams.rs`).
pub fn read(action: &str, args: &Value) -> Result<Option<Order>, String> {
    let number = |key: &str| (args[key].as_i64()).ok_or(format!("{key} was not given"));
    Ok(Some(match action {
        "load" => Order::Load {
            unit: number("unit")?,
            slot: number("slot")?,
        },
        "unload" => Order::Unload {
            unit: number("unit")?,
            slot: number("slot")?,
        },
        "withdraw" => Order::Withdraw,
        "dry" => Order::Dry(super::bambu_drying::read(args)?),
        "calibrate" => Order::Calibrate(super::bambu_service::read_steps(args)?),
        "nozzle" => Order::Nozzle(super::bambu_service::read_nozzle(args)?),
        "set" => Order::Set(super::bambu_options::read(args)?),
        _ => return Ok(None),
    }))
}

#[cfg(test)]
#[path = "bambu_ams_tests.rs"]
mod tests;
