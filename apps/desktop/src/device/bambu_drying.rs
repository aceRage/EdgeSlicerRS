//! "AMS Dryness Control" (AMSDryCtrlDialog.cpp, AmsDrying.cpp): an AMS 2
//! Pro or an AMS HT warms its filament. Every bound is checked here again
//! when it is confirmed, whatever the page let through.
//!
//! **Differs** from the reference, on purpose: a unit that has not said
//! whether it is drying, or what keeps it from it, is not started (the
//! reference takes both as "nothing"), and counts as feeding the print that
//! runs while the printer does not say which slot does. The question names
//! a filament in the unit that softens below the temperature asked for; the
//! reference looks at the filament picked alone.

use serde_json::{Value, json};

use super::Confirm;
use crate::api::i18n::{fill, tr};
use crate::ultranet::{
    client::sequence,
    machine::{Ams, Machine},
};

/// `UNIT_N3F`, `UNIT_N3S`: the AMS 2 Pro and the AMS HT, the two with a
/// heater told from here.
const PRO: i64 = 3;
const HT: i64 = 4;
/// `limits_for`: °C from, and hours from and to.
const COOLEST: i64 = 45;
const HOURS: (i64, i64) = (1, 24);

/// `k_presets`: a filament's drying. The pairs are of the AMS 2 Pro and the
/// AMS HT.
struct Preset {
    kind: &'static str,
    /// Whether it dries fully there.
    full: (bool, bool),
    idle: (i64, i64),
    printing: (i64, i64),
    /// The same hours idle and printing.
    hours: (i64, i64),
    /// `heat_distortion`, `softening`.
    heat: i64,
    soft: i64,
}

const fn preset(
    kind: &'static str,
    full: (bool, bool),
    idle: (i64, i64),
    printing: (i64, i64),
    hours: (i64, i64),
    heat: i64,
    soft: i64,
) -> Preset {
    Preset {
        kind,
        full,
        idle,
        printing,
        hours,
        heat,
        soft,
    }
}

const ALL: (bool, bool) = (true, true);
const ONLY_HT: (bool, bool) = (false, true);
const NONE: (bool, bool) = (false, false);
const HALF_DAY: (i64, i64) = (12, 12);

const PRESETS: [Preset; 32] = [
    preset("PLA", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("PLA-CF", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("PETG", ALL, (65, 65), (55, 55), HALF_DAY, 75, 60),
    preset("PETG-CF", ALL, (65, 65), (55, 55), HALF_DAY, 75, 60),
    preset("PCTG", ALL, (65, 65), (55, 55), HALF_DAY, 75, 60),
    preset("PET-CF", ONLY_HT, (65, 80), (65, 80), HALF_DAY, 165, 150),
    preset("ABS", ONLY_HT, (65, 80), (65, 75), (12, 8), 90, 80),
    preset("ABS-GF", ONLY_HT, (65, 80), (65, 75), (12, 8), 90, 80),
    preset("ASA", ONLY_HT, (65, 80), (65, 80), (12, 8), 100, 85),
    preset("ASA-CF", ONLY_HT, (65, 80), (65, 80), (12, 8), 100, 85),
    preset("ASA-AERO", ONLY_HT, (65, 80), (65, 80), (12, 8), 100, 85),
    preset("HIPS", ONLY_HT, (65, 80), (65, 75), HALF_DAY, 90, 80),
    preset("PC", ONLY_HT, (65, 80), (65, 80), (12, 8), 105, 90),
    preset("PA", ONLY_HT, (65, 80), (65, 80), HALF_DAY, 90, 85),
    preset("PA-CF", ONLY_HT, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PA-GF", ONLY_HT, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PA6-CF", ONLY_HT, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PAHT-CF", ONLY_HT, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PPA-CF", NONE, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PPA-GF", NONE, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PPS", ONLY_HT, (65, 80), (65, 80), HALF_DAY, 90, 85),
    preset("PPS-CF", NONE, (65, 85), (65, 85), HALF_DAY, 165, 150),
    preset("PP", ALL, (60, 60), (50, 50), HALF_DAY, 60, 55),
    preset("PP-CF", ALL, (60, 60), (50, 50), HALF_DAY, 60, 55),
    preset("PP-GF", ALL, (60, 60), (50, 50), HALF_DAY, 60, 55),
    preset("PE", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("PE-CF", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("EVA", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("PHA", ALL, (45, 45), (45, 45), HALF_DAY, 45, 50),
    preset("PVA", ONLY_HT, (65, 85), (65, 70), (12, 18), 75, 75),
    preset("BVOH", ALL, (60, 60), (45, 45), HALF_DAY, 65, 50),
    preset("TPU", ONLY_HT, (65, 75), (45, 45), (12, 18), 45, 50),
];

/// `preset_for_type`: by its whole name, else by its family's ("PLA-S" is
/// PLA's).
fn preset_of(kind: &str) -> Option<&'static Preset> {
    let kind = kind.to_uppercase();
    let named = |name: &str| PRESETS.iter().find(|one| one.kind == name);
    named(&kind).or_else(|| named(kind.split_once('-')?.0))
}

/// What the unit is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Dry {
    pub unit: i64,
    /// None stops it.
    pub start: Option<Start>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub kind: String,
    pub degrees: i64,
    pub hours: i64,
    pub rotate: bool,
}

/// The arguments of the page's `dry`: `unit`, `stop`, or `filament`,
/// `degrees`, `hours` and `rotate`.
pub fn read(args: &Value) -> Result<Dry, String> {
    let number = |key: &str| (args[key].as_i64()).ok_or(format!("{key} was not given"));
    let start = if args["stop"] == true {
        None
    } else {
        Some(Start {
            kind: (args["filament"].as_str())
                .ok_or("filament was not given")?
                .to_owned(),
            degrees: number("degrees")?,
            hours: number("hours")?,
            rotate: args["rotate"] == true,
        })
    };
    Ok(Dry {
        unit: number("unit")?,
        start,
    })
}

fn on(ams: &Ams, of: (i64, i64)) -> i64 {
    if ams.kind == HT { of.1 } else { of.0 }
}

/// `max_temp`.
fn hottest(ams: &Ams) -> i64 {
    on(ams, (65, 85))
}

/// `is_idle`: off, or cooling down after it.
fn idle(status: i64) -> bool {
    matches!(status, 0 | 3)
}

/// A job is running and this unit feeds it; counts as one while the printer
/// does not say which unit does.
fn feeds_print(m: &Machine, ams: &Ams) -> bool {
    let unit = ams.id.parse().unwrap_or(-1);
    m.printing()
        && (ams.trays.is_empty()
            || (ams.trays.iter())
                .any(|tray| m.feeding(unit, tray.id.parse().unwrap_or(-1)) != Some(false)))
}

fn degrees_of(ams: &Ams, one: &Preset, printing: bool) -> i64 {
    if printing {
        on(ams, one.printing)
    } else {
        on(ams, one.idle)
    }
}

/// `recommended_temp`: the lowest any filament in the unit takes, and that
/// filament.
fn recommended(ams: &Ams, printing: bool) -> (&'static Preset, i64) {
    let of = |one: &'static Preset| {
        let degrees = degrees_of(ams, one, printing);
        let bound = if printing {
            degrees.min(one.soft).min(one.heat)
        } else {
            degrees
        };
        (one, bound)
    };
    (ams.trays.iter())
        .filter(|tray| tray.there())
        .map(|tray| of(preset_of(&tray.kind).unwrap_or(&PRESETS[0])))
        .min_by_key(|(_, degrees)| *degrees)
        .unwrap_or_else(|| of(&PRESETS[0]))
}

/// `cannot_reason_text`.
fn reason(code: i64) -> String {
    let (what, more) = match code {
        1 => (
            tr("Insufficient power"),
            tr(
                "Too many AMS drying simultaneously. Please plug in the power or stop other drying processes before starting.",
            ),
        ),
        2 => (
            tr("AMS is busy"),
            tr("AMS is calibrating | reading RFID | loading/unloading material, please wait."),
        ),
        3 => (
            tr("Filament in AMS outlet"),
            tr("The high drying temperature may cause AMS blockage, please unload first."),
        ),
        4 => return tr("Initiating AMS drying"),
        5 => return tr("Not supported in 2D mode"),
        6 => (
            tr("Task in progress"),
            tr("The AMS might be in use during Task."),
        ),
        7 => (
            tr("Upgrading"),
            tr("Firmware update in progress, please wait..."),
        ),
        8 => (
            tr("Insufficient power"),
            tr("Please plug in the power and then use the drying function."),
        ),
        10 => (
            tr("Filament in AMS outlet"),
            tr(
                "The high drying temperature may cause AMS blockage. Please unload the filament manually before proceeding.",
            ),
        ),
        _ => (
            tr("System is busy"),
            tr("Initiating other drying processes, please wait a few seconds..."),
        ),
    };
    format!("{what}: {more}")
}

/// Why the unit cannot be told to dry or to stop, whatever the values.
fn cannot(m: &Machine, ams: &Ams, start: bool) -> Option<String> {
    if !m.remote_dry {
        return Some(tr(
            "This printer's firmware does not start drying from here.",
        ));
    }
    let Some(status) = ams.dry.status else {
        return Some(tr("The printer has not said whether this AMS is drying."));
    };
    if !start {
        return idle(status).then(|| tr("This AMS is not drying."));
    }
    if !idle(status) {
        return Some(tr("This AMS is drying already."));
    }
    if m.print_status.is_empty() {
        return Some(tr("The printer has not said what it is doing yet."));
    }
    match &ams.dry.reasons {
        None => Some(tr("The printer has not said whether this AMS can dry now.")),
        // Alone it says that it dries already, which `status` tells better.
        Some(codes) if codes.is_empty() || codes[..] == [6] => None,
        Some(codes) => Some(
            (codes.iter().map(|code| reason(*code)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

/// The status in words (`AMSDryCtrlDialog::update`).
fn said(ams: &Ams) -> String {
    match (ams.dry.status, ams.dry.part) {
        (None, _) => tr("N/A"),
        (Some(0 | 3), _) => tr("Idle"),
        (Some(5), _) => tr("Drying Error"),
        (Some(6), _) => tr("The AMS reports that it cannot stop heating."),
        (_, 1) => tr("Drying-Heating"),
        (_, 2) => tr("Drying-Dehumidifying"),
        (Some(1), _) => tr("Checking"),
        (Some(4), _) => tr("Stopping"),
        _ => tr("Drying"),
    }
}

/// Every unit for the page: its humidity and temperature, and of one with a
/// heater what the dialog shows.
pub fn units(m: &Machine) -> Value {
    (m.ams.iter())
        .map(|ams| {
            let busy = ams.dry.status.map(|status| !idle(status));
            let heater = matches!(ams.kind, PRO | HT).then(|| {
                let printing = feeds_print(m, ams);
                let (first, bound) = recommended(ams, printing);
                json!({
                    "start": cannot(m, ams, true),
                    "stop": cannot(m, ams, false),
                    "min": COOLEST, "max": hottest(ams), "hours": [HOURS.0, HOURS.1],
                    "bound": printing.then_some(bound),
                    "first": first.kind,
                    "set": { "filament": ams.dry.filament, "degrees": ams.dry.degrees, "hours": ams.dry.hours },
                    "filaments": PRESETS.iter().map(|one| json!({
                        "type": one.kind, "degrees": degrees_of(ams, one, printing), "hours": on(ams, one.hours),
                    })).collect::<Vec<_>>(),
                })
            });
            json!({
                "unit": ams.id.parse::<i64>().unwrap_or(0),
                "name": m.unit_name(ams),
                "humidity": ams.humidity, "percent": ams.damp, "temp": ams.temp,
                "drying": busy, "said": said(ams),
                "left": ams.dry.left.filter(|_| busy != Some(false)).filter(|left| *left > 0),
                "heater": heater,
            })
        })
        .collect()
}

/// `check_request`: what is wrong with the values, or what to be warned of.
fn check(m: &Machine, ams: &Ams, start: &Start) -> Result<(&'static Preset, Vec<String>), String> {
    let one = (PRESETS.iter())
        .find(|one| one.kind == start.kind)
        .ok_or_else(|| tr("Pick the filament to dry."))?;
    let mut wrong = Vec::new();
    if start.degrees > hottest(ams) {
        wrong.push(
            fill(
                &tr("The maximum drying temperature of this AMS is %d"),
                &[&hottest(ams)],
            ) + " °C.",
        );
    }
    if start.degrees < COOLEST {
        wrong.push(
            fill(
                &tr("The minimum drying temperature of this AMS is %d"),
                &[&COOLEST],
            ) + " °C.",
        );
    }
    let printing = feeds_print(m, ams);
    let (_, bound) = recommended(ams, printing);
    if printing && start.degrees > bound {
        wrong.push(format!(
            "{} ({bound} °C)",
            tr("This AMS is currently printing. To ensure print quality, the drying temperature cannot exceed the recommended drying temperature.")
        ));
    }
    if start.degrees > one.heat && ams.trays.iter().any(|tray| tray.there()) {
        wrong.push(format!(
            "{} ({} °C).",
            tr("The temperature shall not exceed the filament's heat distortion temperature"),
            one.heat
        ));
    }
    if start.hours < HOURS.0 {
        wrong.push(tr("Minimum time value cannot be less than 1."));
    }
    if start.hours > HOURS.1 {
        wrong.push(fill(
            &tr("Maximum time value cannot be greater than %d."),
            &[&HOURS.1],
        ));
    }
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    let full = if ams.kind == HT {
        one.full.1
    } else {
        one.full.0
    };
    let mut warned: Vec<String> = (!full)
        .then(|| tr("This filament may not be completely dried."))
        .into_iter()
        .collect();
    let softest = (ams.trays.iter())
        .filter(|tray| tray.there())
        .filter_map(|tray| preset_of(&tray.kind))
        .min_by_key(|held| held.soft)
        .filter(|held| held.soft < start.degrees);
    if let Some(held) = softest {
        warned.push(fill(
            &tr("There is %s in this AMS, which softens at %s °C."),
            &[&held.kind, &held.soft],
        ));
    }
    Ok((one, warned))
}

/// The question and the message (`build_start`, `build_stop`).
pub fn order(m: &Machine, dry: &Dry, printer: &str) -> Result<(Confirm, Value), String> {
    let ams = (m.ams.iter())
        .find(|ams| ams.id == dry.unit.to_string() && matches!(ams.kind, PRO | HT))
        .ok_or_else(|| tr("This AMS has no heater."))?;
    if let Some(why) = cannot(m, ams, dry.start.is_some()) {
        return Err(why);
    }
    let name = m.unit_name(ams);
    let (lines, soft, start) = match &dry.start {
        Some(start) => {
            let (one, mut lines) = check(m, ams, start)?;
            lines.push(fill(
                &tr("Dry the filament in %s of %s at %s °C for %s hours? The AMS heats."),
                &[&name, &printer, &start.degrees, &start.hours],
            ));
            if start.rotate {
                lines.push(tr(
                    "The AMS will automatically rotate the stored filament slots to enhance the drying performance.",
                ));
            }
            (lines, one.soft, start.clone())
        }
        None => (
            vec![fill(&tr("Stop drying in %s of %s?"), &[&name, &printer])],
            0,
            Start {
                kind: String::new(),
                degrees: 0,
                hours: 0,
                rotate: false,
            },
        ),
    };
    Ok((
        Confirm {
            title: tr("AMS Dryness Control"),
            lines,
            ok: if dry.start.is_some() {
                tr("Start")
            } else {
                tr("Stop")
            },
        },
        json!({ "print": {
            "command": "ams_filament_drying", "sequence_id": sequence(),
            "ams_id": dry.unit, "mode": i64::from(dry.start.is_some()),
            "filament": start.kind, "temp": start.degrees, "duration": start.hours,
            "humidity": 0, "rotate_tray": start.rotate, "cooling_temp": soft,
            "close_power_conflict": false,
        } }),
    ))
}

#[cfg(test)]
#[path = "bambu_drying_tests.rs"]
mod tests;
