//! The switches a Bambu Lab printer keeps: "AMS Settings" (AMSSetting.cpp)
//! and "Print Options" (PrintOptionsDialog.cpp). The page draws whatever is
//! listed here, a switch each.
//!
//! **Differs** from the reference, on purpose: a switch whose state the
//! printer has not told is off with that reason, where the reference shows
//! it as not set; and each is asked first. "Sensitivity of pausing is" has
//! no pick where the printer names none of the three, where the reference
//! would send "Low".

use serde_json::{Value, json};

use super::Confirm;
use crate::api::i18n::{fill, tr};
use crate::ultranet::{client::sequence, machine::Machine};

/// `AMS_F1_SUPPORT_INSERTION_UPDATE_DEFAULT`: an AMS lite from here on
/// reads a new spool always.
const LITE_READS: &str = "00.00.07.89";

/// A switch turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub key: String,
    pub on: bool,
    /// The AMS it is sent for.
    pub unit: Option<i64>,
    /// "low", "medium" or "high", of the one that has it.
    pub level: Option<String>,
}

/// The arguments of the page's `set`.
pub fn read(args: &Value) -> Result<Set, String> {
    Ok(Set {
        key: args["key"].as_str().ok_or("key was not given")?.to_owned(),
        on: args["on"].as_bool().ok_or("on was not given")?,
        unit: args["unit"].as_i64(),
        level: (args["level"].as_str())
            .filter(|level| !level.is_empty())
            .map(str::to_owned),
    })
}

/// A switch as the page draws it.
struct Switch {
    key: &'static str,
    label: String,
    /// None: the printer has not said.
    on: Option<bool>,
    note: String,
    /// "Sensitivity of pausing is", of AI monitoring: what it is now.
    level: Option<String>,
}

/// `AiMonitorSensitivityLevel`.
const LEVELS: [(&str, &str); 3] = [("low", "Low"), ("medium", "Medium"), ("high", "High")];

/// The switches of "AMS Settings" this printer has.
fn ams_switches(m: &Machine) -> Vec<Switch> {
    let mut all = Vec::new();
    if !m.ams.iter().any(|ams| ams.exists || !ams.trays.is_empty()) {
        return all;
    }
    if !lite_reads(m) {
        all.push(Switch {
            key: "insert",
            label: tr("Insertion update"),
            on: m.read_insert,
            level: None,
            note: if m.read_insert == Some(false) {
                tr(
                    "When inserting a new filament, the AMS will not automatically read its information, leaving it blank for you to enter manually.",
                )
            } else {
                format!(
                    "{} {}",
                    tr(
                        "The AMS will automatically read the filament information when inserting a new Bambu Lab filament. This takes about 20 seconds."
                    ),
                    tr(
                        "Note: if a new filament is inserted during printing, the AMS will not automatically read any information until printing is completed."
                    ),
                )
            },
        });
    }
    all.push(Switch {
        key: "start",
        label: tr("Power on update"),
        on: m.read_start,
        level: None,
        note: if m.read_start == Some(false) {
            tr(
                "The AMS will not automatically read information from inserted filament during startup and will continue to use the information recorded before the last shutdown.",
            )
        } else {
            tr(
                "The AMS will automatically read the information of inserted filament on start-up. It will take about 1 minute. The reading process will roll the filament spools.",
            )
        },
    });
    if m.has_remain {
        all.push(Switch {
            key: "remain",
            label: tr("Update remaining capacity"),
            on: m.read_remain,
            level: None,
            note: tr(
                "The AMS will estimate Bambu filament's remaining capacity after the filament info is updated. During printing, remaining capacity will be updated automatically.",
            ),
        });
    }
    if m.has_backup {
        all.push(Switch {
            key: "backup",
            label: tr("AMS filament backup"),
            on: m.backup,
            level: None,
            note: tr(
                "AMS will continue to another spool with matching filament properties automatically when current filament runs out.",
            ),
        });
    }
    all
}

/// The switches of "Print Options" this printer has. Clumping detection
/// is left out, as the reference's own code leaves it out.
fn print_switches(m: &Machine) -> Vec<Switch> {
    let w = &m.watch;
    let one = |key, label: String, on, note: String| Switch {
        key,
        label,
        on,
        note,
        level: None,
    };
    [
        w.has_ai.then(|| Switch {
            level: Some(w.level.clone().unwrap_or_default()),
            ..one(
                "ai",
                tr("Enable AI monitoring of printing"),
                w.ai,
                String::new(),
            )
        }),
        w.has_plate.then(|| {
            one(
                "plate",
                tr("Enable detection of build plate position"),
                w.plate,
                tr(
                    "The localization tag of build plate is detected, and printing is paused if the tag is not in predefined range.",
                ),
            )
        }),
        w.has_first_layer.then(|| {
            one(
                "first_layer",
                tr("First Layer Inspection"),
                w.first_layer,
                String::new(),
            )
        }),
        w.has_recovery.then(|| {
            one(
                "recovery",
                tr("Auto-recovery from step loss"),
                w.recovery,
                String::new(),
            )
        }),
        w.has_sound
            .then(|| one("sound", tr("Allow Prompt Sound"), w.sound, String::new())),
        w.has_tangle.then(|| {
            one(
                "tangle",
                tr("Filament Tangle Detect"),
                w.tangle,
                String::new(),
            )
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// `update_insert_material_read_mode`: the switch is gone, and on.
fn lite_reads(m: &Machine) -> bool {
    (m.modules.iter()).any(|(name, version, ..)| name == "ams_f1/0" && &**version >= LITE_READS)
}

const UNSAID: &str = "The printer has not said how this is set.";

fn json_of(title: String, switches: Vec<Switch>) -> Value {
    if switches.is_empty() {
        return Value::Null;
    }
    json!({
        "title": title,
        "switches": switches.iter().map(|one| json!({
            "key": one.key, "label": one.label, "on": one.on, "note": one.note,
            "why": one.on.is_none().then(|| tr(UNSAID)),
            "level": one.level,
            "levels": one.level.as_ref().map(|_| json!({
                "label": tr("Sensitivity of pausing is"),
                "values": LEVELS.iter().map(|(value, label)| json!({ "value": value, "label": tr(label) })).collect::<Vec<_>>(),
            })),
        })).collect::<Vec<_>>(),
    })
}

/// "AMS Settings", null without an AMS.
pub fn ams(m: &Machine) -> Value {
    json_of(tr("AMS Settings"), ams_switches(m))
}

/// "Print Options", null where the printer has none of them.
pub fn print(m: &Machine) -> Value {
    json_of(tr("Print Options"), print_switches(m))
}

/// The question and the message of a switch of "Print Options"
/// (`command_xcam_control`, `command_set_printing_option`,
/// `command_set_prompt_sound`, `command_set_filament_tangle_detect`).
fn watched(switch: &Switch, set: &Set, printer: &str) -> Result<(Confirm, Value), String> {
    let now = switch.on.ok_or_else(|| tr(UNSAID))?;
    let mut lines = vec![turned(&switch.label, set.on, printer)];
    let camera = |module: &str| {
        json!({ "xcam": {
            "command": "xcam_control_set", "sequence_id": sequence(), "module_name": module,
            "control": set.on, "enable": set.on, "print_halt": true,
        } })
    };
    let option = |mut print: Value| {
        print["command"] = json!("print_option");
        print["sequence_id"] = json!(sequence());
        json!({ "print": print })
    };
    let message = match switch.key {
        "ai" => {
            let level = (set.level.as_deref().or(switch.level.as_deref()))
                .and_then(|level| LEVELS.iter().find(|(value, _)| *value == level))
                .ok_or_else(|| tr("Pick how easily it pauses a print first."))?;
            let mut message = camera("printing_monitor");
            message["xcam"]["halt_print_sensitivity"] = json!(level.0);
            if set.on {
                let line = format!("{}: {}.", tr("Sensitivity of pausing is"), tr(level.1));
                if now {
                    lines = vec![fill(&tr("Change how %s watches a print?"), &[&printer])];
                }
                lines.push(line);
            }
            message
        }
        "plate" => camera("buildplate_marker_detector"),
        "first_layer" => camera("first_layer_inspector"),
        "recovery" => option(json!({ "option": i64::from(set.on), "auto_recovery": set.on })),
        "sound" => option(json!({ "sound_enable": set.on })),
        _ => option(json!({ "filament_tangle_detect": set.on })),
    };
    Ok((
        Confirm {
            title: tr("Print Options"),
            lines,
            ok: tr("Confirm"),
        },
        message,
    ))
}

fn turned(label: &str, on: bool, printer: &str) -> String {
    let ask = if on {
        tr("Turn on \"%s\" on %s?")
    } else {
        tr("Turn off \"%s\" on %s?")
    };
    fill(&ask, &[&label, &printer])
}

/// The question and the message (`command_ams_user_settings`,
/// `command_ams_switch_filament`).
pub fn order(m: &Machine, set: &Set, printer: &str) -> Result<(Confirm, Value), String> {
    if let Some(switch) = print_switches(m).iter().find(|one| one.key == set.key) {
        return watched(switch, set, printer);
    }
    let switch = (ams_switches(m).into_iter())
        .find(|one| one.key == set.key)
        .ok_or_else(|| tr(super::NOT_HERE))?;
    let unsaid = || tr(UNSAID);
    switch.on.ok_or_else(unsaid)?;
    let print = if set.key == "backup" {
        json!({ "command": "print_option", "sequence_id": sequence(), "auto_switch_filament": set.on })
    } else {
        let unit = (set.unit)
            .filter(|unit| m.ams.iter().any(|ams| ams.id == unit.to_string()))
            .ok_or_else(|| tr("The printer does not report this AMS."))?;
        // All three go out each time: one that is not known would be set
        // to a guess.
        let value = |key: &str, now: Option<bool>| {
            if set.key == key {
                Ok(set.on)
            } else {
                now.ok_or_else(unsaid)
            }
        };
        let insert = if lite_reads(m) {
            true
        } else {
            value("insert", m.read_insert)?
        };
        let remain = if m.has_remain {
            value("remain", m.read_remain)?
        } else {
            m.read_remain.unwrap_or(false)
        };
        json!({
            "command": "ams_user_setting", "sequence_id": sequence(), "ams_id": unit,
            "startup_read_option": value("start", m.read_start)?,
            "tray_read_option": insert,
            "calibrate_remain_flag": remain,
        })
    };
    Ok((
        Confirm {
            title: tr("AMS Settings"),
            lines: vec![turned(&switch.label, set.on, printer)],
            ok: tr("Confirm"),
        },
        json!({ "print": print }),
    ))
}

#[cfg(test)]
#[path = "bambu_options_tests.rs"]
mod tests;
