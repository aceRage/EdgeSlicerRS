//! "Calibration" (Calibration.cpp) and "Printer Parts"
//! (PrintOptionsDialog.cpp `PrinterPartsDialog`) of a Bambu Lab printer.
//!
//! **Differs** from the reference, on purpose:
//! - A calibration is refused while the printer prints; the reference
//!   turns its button off and, two lines on, on again.
//! - What the printer has not told (what it does, its firmware, which
//!   decides the message) starts none.
//! - The nozzle is sent once its material and size are both picked; the
//!   reference sends the first size of a material when that is picked.
//! - On two extruders and on a rack no nozzle is set: the message names
//!   none, and the reference sends it for the right one without a word.

use serde_json::{Value, json};

use super::{Confirm, bambu::stage};
use crate::api::i18n::{fill, tr};
use crate::ultranet::{client::sequence, machine::Machine};

/// The first firmware of an X1's `rv1126` that takes `calibration`
/// (`is_support_command_calibration`).
const TAKES_CALIBRATION: &str = "00.00.15.79";
/// What an older one is sent.
const CALIBRATION_FILE: &str = "/usr/etc/print/auto_cali_for_user.gcode";

/// The nozzles "Printer Parts" knows: their sizes in millimetres.
const NOZZLES: [(&str, &str, &[f64]); 2] = [
    ("hardened_steel", "Hardened Steel", &[0.4, 0.6, 0.8]),
    ("stainless_steel", "Stainless Steel", &[0.2, 0.4]),
];

/// The steps, with the bit of each in `option`.
const STEPS: [(&str, &str, i64); 4] = [
    ("lidar", "Micro lidar calibration", 1),
    ("leveling", "Bed leveling", 2),
    ("vibration", "Vibration compensation", 4),
    ("noise", "Motor noise cancellation", 8),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Nozzle {
    pub steel: String,
    pub size: f64,
}

/// `calibrate`: `steps`, their keys.
pub fn read_steps(args: &Value) -> Result<Vec<String>, String> {
    (args["steps"]
        .as_array()
        .ok_or("steps was not given")?
        .iter())
    .map(|step| step.as_str().map(str::to_owned))
    .collect::<Option<_>>()
    .ok_or("steps are names".into())
}

/// `nozzle`: `steel` and `size`.
pub fn read_nozzle(args: &Value) -> Result<Nozzle, String> {
    Ok(Nozzle {
        steel: (args["steel"].as_str().ok_or("steel was not given")?).to_owned(),
        size: args["size"].as_f64().ok_or("size was not given")?,
    })
}

/// `update_cali`: the steps this printer reports it has.
fn has(m: &Machine, key: &str) -> bool {
    match key {
        "lidar" => m.watch.has_ai && m.calibration.lidar,
        "leveling" => m.calibration.leveling,
        "noise" => m.calibration.noise,
        _ => true,
    }
}

/// Whether the firmware takes the steps one by one; none while its versions
/// are not known.
fn takes_steps(m: &Machine) -> Option<bool> {
    m.versions.then(|| {
        !(m.modules.iter())
            .any(|(name, version, ..)| name == "rv1126" && &**version < TAKES_CALIBRATION)
    })
}

/// Why no calibration can be started now.
fn cannot_calibrate(m: &Machine) -> Option<String> {
    if m.print_status.is_empty() {
        return Some(tr("The printer has not said what it is doing yet."));
    }
    if m.calibrating() {
        return Some(tr("The printer is calibrating already."));
    }
    if m.printing() {
        return Some(tr("The printer is printing: it cannot be calibrated now."));
    }
    takes_steps(m)
        .is_none()
        .then(|| tr("The printer has not said its firmware version yet."))
}

/// "Calibration" for the page.
pub fn calibration(m: &Machine) -> Value {
    let running = m.calibrating();
    json!({
        "why": cannot_calibrate(m),
        "running": running,
        "done": m.calibration.done,
        "steps": (STEPS.iter())
            .filter(|(key, ..)| has(m, key))
            .map(|(key, label, _)| json!({ "key": key, "label": tr(label) }))
            .collect::<Vec<_>>(),
        // `stg`: what it goes through, and where it is.
        "flow": (m.calibration.stages.iter())
            .filter(|_| running || m.calibration.done)
            .filter_map(|at| Some(json!({ "name": stage(*at)?, "now": running && m.stage == Some(*at) })))
            .collect::<Vec<_>>(),
    })
}

/// `command_start_calibration`.
pub fn calibrate(m: &Machine, steps: &[String], printer: &str) -> Result<(Confirm, Value), String> {
    if let Some(why) = cannot_calibrate(m) {
        return Err(why);
    }
    let picked: Vec<_> = (STEPS.iter())
        .filter(|(key, ..)| steps.iter().any(|step| step == key))
        .collect();
    if picked.is_empty() || picked.len() != steps.len() {
        return Err(tr("No step selected"));
    }
    if picked.iter().any(|(key, ..)| !has(m, key)) {
        return Err(tr(super::NOT_HERE));
    }
    let mut lines = vec![fill(
        &tr("Calibrate %s now? It moves and heats by itself until it is done."),
        &[&printer],
    )];
    let message = if takes_steps(m) == Some(true) {
        lines.push(
            (picked.iter().map(|(_, label, _)| tr(label)))
                .collect::<Vec<_>>()
                .join(", "),
        );
        json!({ "print": {
            "command": "calibration", "sequence_id": sequence(),
            "option": picked.iter().map(|(.., bit)| bit).sum::<i64>(),
        } })
    } else {
        lines.push(tr(
            "Its firmware does not take single steps: it runs its whole calibration.",
        ));
        json!({ "print": {
            "command": "gcode_file", "sequence_id": sequence(), "param": CALIBRATION_FILE,
        } })
    };
    lines.push(tr(super::CHECK));
    Ok((
        Confirm {
            title: tr("Calibration"),
            lines,
            ok: tr("Start Calibration"),
        },
        message,
    ))
}

fn cannot_set_nozzle(m: &Machine) -> Option<String> {
    (m.is_two() || m.is_rack()).then(|| {
        tr(
            "This printer has more than one nozzle, and the message does not say which one is meant. Set them on the printer.",
        )
    })
}

/// "Printer Parts" for the page: the nozzle the printer reports, and those
/// it can be told.
pub fn parts(m: &Machine) -> Value {
    let (steel, size) = match m.nozzle_on(0) {
        Some(nozzle) => (Some(nozzle.steel.to_owned()), Some(nozzle.diameter)),
        None => (m.nozzle_type.clone(), m.nozzle_diameter),
    };
    json!({
        "why": cannot_set_nozzle(m),
        "steel": steel.filter(|steel| NOZZLES.iter().any(|(id, ..)| id == steel)),
        "size": size.filter(|size| *size > 0.0).map(|size| (size * 10.0).round() / 10.0),
        "nozzles": NOZZLES.iter().map(|(id, label, sizes)| json!({
            "steel": id, "label": tr(label), "sizes": sizes,
        })).collect::<Vec<_>>(),
    })
}

/// `command_set_printer_nozzle`.
pub fn set_nozzle(m: &Machine, nozzle: &Nozzle, printer: &str) -> Result<(Confirm, Value), String> {
    if let Some(why) = cannot_set_nozzle(m) {
        return Err(why);
    }
    let (_, label, size) = (NOZZLES.iter())
        .find(|(id, ..)| *id == nozzle.steel)
        .and_then(|(id, label, sizes)| {
            let size = sizes
                .iter()
                .find(|size| (**size - nozzle.size).abs() < 0.01)?;
            Some((id, label, size))
        })
        .ok_or_else(|| tr("There is no such nozzle for this printer."))?;
    Ok((
        Confirm {
            title: tr("Printer Parts"),
            lines: vec![
                fill(
                    &tr("Tell %s that its nozzle is %s, %s mm?"),
                    &[&printer, &tr(label), size],
                ),
                tr("It goes by this for every print. Only say what is really in it."),
            ],
            ok: tr("Confirm"),
        },
        json!({ "system": {
            "command": "set_accessories", "sequence_id": sequence(), "accessory_type": "nozzle",
            "nozzle_type": nozzle.steel, "nozzle_diameter": size,
        } }),
    ))
}

#[cfg(test)]
#[path = "bambu_service_tests.rs"]
mod tests;
