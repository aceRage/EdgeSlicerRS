//! The switches a Bambu Lab printer keeps: "AMS Settings" (AMSSetting.cpp).
//! The page draws whatever is listed here, a switch each.
//!
//! **Differs** from the reference, on purpose: a switch whose state the
//! printer has not told is off with that reason, where the reference shows
//! it as not set; and each is asked first.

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
}

/// The arguments of the page's `set`.
pub fn read(args: &Value) -> Result<Set, String> {
    Ok(Set {
        key: args["key"].as_str().ok_or("key was not given")?.to_owned(),
        on: args["on"].as_bool().ok_or("on was not given")?,
        unit: args["unit"].as_i64(),
    })
}

/// A switch as the page draws it.
struct Switch {
    key: &'static str,
    label: String,
    /// None: the printer has not said.
    on: Option<bool>,
    note: String,
}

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
            note: tr(
                "AMS will continue to another spool with matching filament properties automatically when current filament runs out.",
            ),
        });
    }
    all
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
        })).collect::<Vec<_>>(),
    })
}

/// "AMS Settings", null without an AMS.
pub fn ams(m: &Machine) -> Value {
    json_of(tr("AMS Settings"), ams_switches(m))
}

/// The question and the message (`command_ams_user_settings`,
/// `command_ams_switch_filament`).
pub fn order(m: &Machine, set: &Set, printer: &str) -> Result<(Confirm, Value), String> {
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
    let ask = if set.on {
        tr("Turn on \"%s\" on %s?")
    } else {
        tr("Turn off \"%s\" on %s?")
    };
    Ok((
        Confirm {
            title: tr("AMS Settings"),
            lines: vec![fill(&ask, &[&switch.label, &printer])],
            ok: tr("Confirm"),
        },
        json!({ "print": print }),
    ))
}

#[cfg(test)]
#[path = "bambu_options_tests.rs"]
mod tests;
