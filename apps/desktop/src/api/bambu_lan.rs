//! A Bambu Lab printer on the local network, through the UltraNet bridge
//! (ULTRANET_BRIDGE.md): the bridge's state, the printers added by
//! address ("Connect the printer using IP and access code",
//! ReleaseNote.cpp `InputIpAddressDialog`), the printer's state for Device
//! (StatusPanel.cpp), "Send print job to" (SelectMachine.cpp: its checks,
//! messages and AMS mapping) and the send (Jobs/PrintJob.cpp), pause,
//! resume and stop.
//!
//! The access code is the Rust side's alone: no answer here holds it (a
//! test searches every one), and whatever the bridge says is cleared of it
//! (`Client::scrub`). Nothing is asked of the bridge until the page asks
//! for something that needs it; with no bridge found, every answer says so
//! and nothing is started.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use edge_engine::{PrintAction, sliced_file::PrintedNozzle};
use serde_json::{Value, json};

use super::{
    Session, bambu_objects, lock, needed,
    print_history::{Way, plain_name},
    rack_request,
    sent::Carried,
};
use crate::api::i18n::tr;
use crate::ultranet::{
    client::{Client, Launcher, Remote, Session as Link, State, Timeouts, sequence},
    machine::{Machine, Nozzle, is_holder, time_dhm},
    mapping::{self, Filament, Mapped, Sides},
    nearby::{Listener, Place},
    printers::{self, Kept, Model, Options, Printer},
    send::{self, Plan, Progress},
};

/// The calls answered here.
pub(super) const JSON: [&str; 14] = [
    "bambu_bridge",
    "bambu_printers",
    "bambu_printer_add",
    "bambu_printer_remove",
    "bambu_printer_code",
    "bambu_select",
    "bambu_connect",
    "bambu_state",
    "bambu_send_prepare",
    "bambu_send",
    "bambu_task",
    "bambu_task_cancel",
    "bambu_control",
    "bambu_options",
];

/// Sends under way.
pub(super) type Task = (Arc<Mutex<Progress>>, Arc<AtomicBool>);

/// What the session keeps for Bambu Lab printers.
pub(super) struct Bambu {
    pub(super) client: Arc<Client>,
    pub(super) kept: Mutex<Kept>,
    /// The Bambu Lab account's sign-in (bambu_account.rs).
    pub(super) account: Mutex<super::bambu_account::AccountState>,
    pub(super) tasks: Mutex<HashMap<u64, Task>>,
    pub(super) next_task: AtomicU64,
    /// What the send dialog last asked a printer of its nozzles.
    asked: Mutex<Option<Asked>>,
    /// The printers on the local network.
    pub(super) nearby: Listener,
}

/// A `get_auto_nozzle_mapping` the send dialog asked.
struct Asked {
    /// The printer, the slice and the request but for its order, which
    /// comes from the slice.
    of: (String, u64, String),
    /// Its number; none where it could not be sent.
    sequence: Option<String>,
    at: std::time::Instant,
}

impl Bambu {
    /// The printers kept in `settings`, their codes in `secrets` (not read
    /// until one is needed).
    pub(super) fn new(
        launcher: Launcher,
        settings: Option<PathBuf>,
        timeouts: Timeouts,
        secrets: Box<dyn crate::secrets::Secrets>,
    ) -> Self {
        let kept = Kept::open(settings.clone(), secrets);
        let client = Arc::new(Client::new(launcher, settings, timeouts));
        Bambu {
            client,
            kept: Mutex::new(kept),
            account: Mutex::default(),
            tasks: Mutex::new(HashMap::new()),
            next_task: AtomicU64::new(1),
            asked: Mutex::default(),
            nearby: Listener::new(Place::found()),
        }
    }

    /// The bridge for this app: found where ULTRANET_BRIDGE.md section 2
    /// says, never started here. A test build finds none.
    pub(super) fn found(settings: Option<&std::path::Path>) -> Launcher {
        // No bridge is started in an agent's test copy.
        if crate::test_mode::enabled() {
            return Launcher::Made(Arc::new(|| crate::mcp::pretend::printer().start()));
        }
        if cfg!(test) {
            return Launcher::Absent;
        }
        match crate::ultranet::link::find(settings) {
            Some(path) => Launcher::Program(path),
            None => Launcher::Absent,
        }
    }
}

/// `get_stage_string`'s "Printing" and the states the Device page shows.
fn state_said(machine: &Machine) -> String {
    match machine.print_status.as_str() {
        "IDLE" => tr("Idle"),
        "PREPARE" => tr("Downloading..."),
        "SLICING" => tr("Cloud Slicing..."),
        "RUNNING" => tr("Printing"),
        "PAUSE" => tr("Paused"),
        "FINISH" => tr("Finished"),
        "FAILED" => tr("Failed"),
        "" => String::new(),
        other => other.to_owned(),
    }
}

/// `format_steel_name`.
fn steel(kind: &str) -> String {
    match kind {
        "hardened_steel" => tr("Hardened Steel"),
        "stainless_steel" => tr("Stainless Steel"),
        _ => tr("Unknown"),
    }
}

/// What "Send" asks before a plate goes to a printer. Nothing is sent
/// without one question answered: the reference's warning ("Please check
/// the following:", `on_ok_btn`) when it has lines, otherwise "Print this
/// plate on %s (%s)?" (the owner's decision: not both, the warning already
/// asks). `confirmed` is the `answer` of the question the person accepted
/// (`"warning"` or `"printer"`): a warning that appears after only the
/// plain question was answered is still shown.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SendAsk {
    /// The warning with a line that blocks: nothing to confirm.
    Blocked,
    /// "Please check the following:", then "Confirm".
    Warning,
    /// "Print this plate on %s (%s)?", then "Send".
    Printer,
    /// Asked and answered: sent.
    Send,
}

pub(super) fn send_ask(warned: bool, blocking: bool, confirmed: Option<&str>) -> SendAsk {
    match (blocking, warned, confirmed) {
        (true, _, _) => SendAsk::Blocked,
        (false, true, Some("warning")) => SendAsk::Send,
        (false, true, _) => SendAsk::Warning,
        // A warning accepted that has since gone (the tray now says what it
        // holds) was a question answered all the same.
        (false, false, Some("warning" | "printer")) => SendAsk::Send,
        (false, false, _) => SendAsk::Printer,
    }
}

/// "Print this plate on <name> (<address>)?": each `%s` once, in order,
/// whatever the name holds.
fn printer_question(name: &str, ip: &str) -> String {
    let template = tr("Print this plate on %s (%s)?");
    let mut parts = template.splitn(3, "%s");
    let (a, b, c) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    format!("{a}{name}{b}{ip}{c}")
}

/// `nozzle_info.json`'s `nozzle_hrc`.
fn nozzle_hrc(kind: &str) -> i64 {
    match kind {
        "hardened_steel" => 55,
        "stainless_steel" => 20,
        "brass" => 2,
        _ => 0,
    }
}

/// The bed as the G-code names it (`bed_type_to_gcode_string`).
fn bed_gcode(bed: &str) -> &'static str {
    match bed {
        "Supertack Plate" => "supertack_plate",
        "Cool Plate" => "cool_plate",
        "Textured Cool Plate" => "textured_cool_plate",
        "Engineering Plate" => "eng_plate",
        "High Temp Plate" => "hot_plate",
        "Textured PEI Plate" => "textured_plate",
        _ => "auto",
    }
}

/// The dialog's state: `PrintDialogStatus`, its message, whether it is a
/// warning, whether "Send" is on.
pub(super) struct Status {
    key: &'static str,
    pub(super) message: String,
    warning: bool,
    pub(super) can_send: bool,
}

impl Status {
    pub(super) fn json(&self) -> Value {
        json!({ "key": self.key, "message": self.message, "warning": self.warning, "can_send": self.can_send })
    }

    pub(super) fn new(key: &'static str, message: String, warning: bool, can_send: bool) -> Self {
        Status {
            key,
            message,
            warning,
            can_send,
        }
    }
}

/// A folder of its own for the files of one send, made.
pub(super) fn bambu_folder() -> Result<std::path::PathBuf, String> {
    static FOLDERS: AtomicU64 = AtomicU64::new(1);
    // An agent's test copy writes to its own folder alone.
    let folder = crate::test_mode::scratch()
        .map_or_else(std::env::temp_dir, |folder| folder.join("mcp"))
        .join("EdgeSlicerRS")
        .join("ultranet")
        .join(format!(
            "{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::SeqCst)
        ));
    std::fs::create_dir_all(&folder)
        .map_err(|_| tr("Abnormal print file data. Please slice again"))?;
    Ok(folder)
}

/// The plate as the dialog reads it.
struct PlateInfo {
    filaments: Vec<Filament>,
    /// The filament presets' ids, every project filament.
    filament_ids: Vec<String>,
    project_filaments: usize,
    /// `required_nozzle_HRC` of each used filament: (type, HRC).
    hrc: Vec<(String, i64)>,
    bed: String,
    /// The printer preset's model id ("C12").
    model_id: Option<String>,
    nozzle_diameter: Option<f64>,
    plate: u32,
    /// How many extruders its preset has, and whether they feed a rack of
    /// nozzles (`extruder_max_nozzle_count` over 1).
    extruders: usize,
    rack: bool,
    /// Of each used filament: 2.85 mm thick, and the size and flow of the
    /// rack nozzle it was sliced for.
    rack_needs: Vec<(bool, Option<f64>, Option<String>)>,
    /// Sliced for two extruders: which prints what, as far as the preset
    /// and the slice say, and each one's nozzle, left first.
    sides: Option<Sides>,
    diameters: Vec<f64>,
    flows: Vec<String>,
    /// With a rack, the nozzle the slice has each used filament on, and the
    /// filaments set to a place of the rack by its number.
    printed: Vec<PrintedNozzle>,
    pinned: Vec<usize>,
}

impl PlateInfo {
    /// Each extruder's own nozzle by the preset: the printer's number for
    /// the extruder, its size and kind.
    fn own_nozzles(&self) -> Vec<(i64, f64, String)> {
        let Some(sides) = &self.sides else {
            return Vec::new();
        };
        (self.diameters.iter().enumerate())
            .map(|(side, size)| {
                let kind = self.flows.get(side).map_or("Standard", |kind| kind.trim());
                (sides.physical(side), *size, kind.to_owned())
            })
            .collect()
    }
}

/// The extruder each filament prints from as the file itself says it, its
/// `; filament_map =` line (1 left, 2 right): the settings sliced with name
/// the project's map, which the grouping may have changed.
fn sliced_map(gcode: &[u8]) -> Vec<i64> {
    const LINE: &[u8] = b"\n; filament_map = ";
    let Some(at) = gcode.windows(LINE.len()).position(|w| w == LINE) else {
        return Vec::new();
    };
    let rest = &gcode[at + LINE.len()..];
    let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
    String::from_utf8_lossy(&rest[..end])
        .split(',')
        .map(|v| v.trim().parse().unwrap_or(-1))
        .collect()
}

/// What a slicer's extruder is called: 0 left, 1 right.
fn side_name(side: usize) -> String {
    tr(if side == 0 { "left" } else { "right" })
}

/// "Standard" and "High Flow" as the printer's letter for a nozzle names
/// it; the E3D one is a High Flow nozzle there.
fn same_flow(sliced: &str, nozzle: &Nozzle) -> bool {
    match sliced.trim() {
        "High Flow" | "E3D High Flow" => matches!(nozzle.flow, 'H' | 'E'),
        "TPU High Flow" => nozzle.flow == 'U',
        "Standard" => !matches!(nozzle.flow, 'H' | 'E' | 'U' | 'T'),
        _ => true,
    }
}

/// Why a plate cannot go to this printer from this app, in words. By the
/// report, the printer's model and the plate's preset, whichever says so: a
/// printer with two extruders needs all of them to agree on which side
/// each slot feeds, a rack that the printer has said which slot feeds which
/// nozzle. The H2C has both: any slot of the right side feeds any nozzle of
/// its rack, and which nozzle each filament prints from is the slice's.
fn not_sent_to(printer: &Printer, plate: &PlateInfo, machine: &Machine) -> Option<String> {
    const TWO: [&str; 4] = ["O1D", "O1E", "N6", "O1C2"];
    const RACK: [&str; 2] = ["N10", "N11"];
    let model = |ids: &[&str]| {
        ids.contains(&printer.model.as_str())
            || plate
                .model_id
                .as_deref()
                .is_some_and(|id| ids.contains(&id))
    };
    let two = machine.is_two() || plate.extruders > 1 || model(&TWO);
    if machine.ams.iter().any(|ams| ams.kind > 7) {
        return Some(tr(
            "The printer has an AMS this app does not know, so its slots cannot be chosen here.",
        ));
    }
    if two {
        if !machine.is_two() || plate.extruders != 2 {
            return Some(tr(
                "The printer and the plate do not both have two extruders, by what the printer reports and what the plate was sliced for.",
            ));
        }
        if plate.sides.is_none() || machine.mounted.len() != 2 {
            return Some(tr(
                "Which extruder prints each filament is not known, so the plate cannot be sent.",
            ));
        }
        if !machine.has_ams() && machine.offered().is_empty() {
            return Some(tr(
                "The printer names no AMS and no spool holder to print from.",
            ));
        }
        if machine.has_rack() && !plate.rack {
            return Some(tr(
                "The printer has a nozzle rack and the plate was sliced for a printer without one.",
            ));
        }
        // An H2C that does not name its rack's nozzles is sent to all the
        // same (`rack_untold`); any other printer has none for the plate.
        if plate.rack && !machine.has_rack() && printer.model != "O1C2" {
            return Some(tr(
                "The printer has not said which nozzles are in its rack, so the plate cannot be sent.",
            ));
        }
        // The slice's grouping and the side its file names must agree.
        let known = |f: &Filament| {
            let nozzle = plate.printed.iter().find(|n| n.filament == f.id);
            nozzle.map(|n| n.extruder) == plate.sides.as_ref().map(|sides| sides.side(f.id))
        };
        if plate.rack && !plate.filaments.iter().all(known) {
            return Some(tr(
                "Which nozzle prints each filament is not known, so the plate cannot be sent.",
            ));
        }
        return None;
    }
    if !(machine.is_rack() || plate.rack || model(&RACK)) {
        return None;
    }
    if !plate.rack {
        return Some(tr(
            "The printer has a nozzle rack and the plate was sliced for a printer without one.",
        ));
    }
    if !machine.is_rack() || machine.bound_slots().is_empty() {
        return Some(tr(
            "The printer has not said which slot feeds each nozzle of its rack, so the plate cannot be sent.",
        ));
    }
    if !machine.has_ams() {
        return Some(tr(
            "This app cannot send to a printer fed by spool holders alone yet.",
        ));
    }
    None
}

/// Whether each filament is matched to a slot. A rack has nothing to print
/// from without that, and of two extruders each has its own slots, be they
/// spool holders alone: those go out as `BambuSendMapping::use_ams` has it.
fn maps(machine: &Machine, enable_ams: bool) -> bool {
    machine.is_two() || (machine.has_ams() && (machine.is_rack() || enable_ams))
}

/// Whether the plate wants a rack whose nozzles the printer has not named.
fn rack_untold(plate: &PlateInfo, machine: &Machine) -> bool {
    plate.rack && machine.is_two() && !machine.rack_named()
}

/// What a printer with two extruders and a nozzle rack lacks for a plate: what
/// refuses the send, and what is only asked about. The sizes refuse it
/// (SelectMachine.cpp l.2385, NozzleOverride.cpp `rack_nozzle_size_mismatches`,
/// ToolSlots.cpp `rack_slot_send_problems`), on the rack's side only when the
/// printer has named its nozzles. Gone by is the nozzle the slice has each filament on; the reference takes
/// the filaments' numbers for extruders' in the first of the two.
fn rack_problems(
    plate: &PlateInfo,
    sides: &Sides,
    machine: &Machine,
) -> (Vec<String>, Vec<String>) {
    let same = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let mut lines = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    // By size, the rack's places the plate is set to: (place, set by number).
    let mut places: Vec<(f64, Vec<(usize, bool)>)> = Vec::new();
    let mut kinds: Vec<(f64, &str)> = Vec::new();
    let there = [0, 1].map(|side| rack_request::on_side(machine, sides, side));
    let untold = rack_untold(plate, machine);
    for nozzle in (plate.printed.iter()).filter(|n| n.extruder == 0 || !untold) {
        let side = nozzle.extruder.min(1);
        let has = |size: f64| there[side].iter().any(|n| same(n.diameter, size));
        let own = (plate.diameters.get(side)).is_none_or(|own| same(*own, nozzle.diameter));
        let pinned = plate.pinned.contains(&nozzle.filament);
        if side == 1 && (pinned || !own) {
            let at = places
                .iter()
                .position(|(size, _)| same(*size, nozzle.diameter));
            let at = at.unwrap_or_else(|| {
                places.push((nozzle.diameter, Vec::new()));
                places.len() - 1
            });
            let list = &mut places[at].1;
            match list.iter_mut().find(|(place, _)| *place == nozzle.place) {
                Some((_, by_number)) => *by_number |= pinned,
                None => list.push((nozzle.place, pinned)),
            }
        } else if let Some(first) = there[side].first().filter(|_| !has(nozzle.diameter)) {
            let said = format!(
                "T{} {} mm (printer: {} mm)",
                side + 1,
                nozzle.diameter,
                first.diameter
            );
            if !missing.contains(&said) {
                missing.push(said);
            }
        }
        // The reference does not look at the kind of a rack's nozzles. The
        // plate still prints, as on the left extruder, at speeds meant for
        // the other kind.
        if side == 1
            && has(nozzle.diameter)
            && !(there[side].iter())
                .any(|n| same(n.diameter, nozzle.diameter) && same_flow(nozzle.kind, n))
            && !kinds.contains(&(nozzle.diameter, nozzle.kind))
        {
            kinds.push((nozzle.diameter, nozzle.kind));
        }
    }
    if !missing.is_empty() {
        lines.push(
            tr("This job was sliced for nozzle sizes the printer does not have on that extruder: %s. Change the nozzle sizes in the Prepare sidebar (or sync them from the printer) and slice again.")
                .replacen("%s", &missing.join(", "), 1),
        );
    }
    let sizes: Vec<String> = (there[1].iter()).map(|n| n.diameter.to_string()).collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (size, mut list) in places {
        let have = there[1].iter().filter(|n| same(n.diameter, size)).count();
        // One set by number needs a nozzle of its own; the others of a size
        // can share one.
        let want = list.iter().filter(|(_, pinned)| *pinned).count().max(1);
        if sizes.is_empty() || have >= want {
            continue;
        }
        list.sort_unstable();
        let names: Vec<String> = (list.iter())
            .map(|(place, _)| format!("Right slot {place}"))
            .collect();
        let said = if have == 0 {
            tr(
                "%1% needs a %2% mm nozzle, but the printer reports none of that size on this extruder (it has %3% mm). Mount a %2% mm nozzle, or change the slot's size.",
            )
        } else {
            tr(
                "%1%: this job prints with %4% separate %2% mm nozzles, but the printer reports %5% (it has %3% mm). Mount another %2% mm nozzle, or pin those filaments to one slot.",
            )
        };
        lines.push(
            said.replace("%1%", &names.join(", "))
                .replace("%2%", &size.to_string())
                .replace("%3%", &sizes.join(", "))
                .replace("%4%", &want.to_string())
                .replace("%5%", &have.to_string()),
        );
    }
    let other = (kinds.into_iter())
        .map(|(size, kind)| {
            tr("The plate was sliced for a %s nozzle of %g mm on the right extruder, and the printer reports none of that kind there.")
                .replacen("%s", &tr(kind), 1)
                .replacen("%g", &size.to_string(), 1)
        })
        .collect();
    (lines, other)
}

/// The filament too hard for every nozzle of the right extruder it could be
/// printed from, and the nozzle; none while the steel of one is not told.
fn too_hard(plate: &PlateInfo, sides: &Sides, machine: &Machine) -> Option<(String, String)> {
    let there = rack_request::on_side(machine, sides, 1);
    (plate.filaments.iter().zip(&plate.hrc)).find_map(|(filament, (material, hrc))| {
        let nozzle = (plate.printed.iter())
            .find(|nozzle| nozzle.filament == filament.id && nozzle.extruder == 1)?;
        let fit: Vec<&&Nozzle> = (there.iter())
            .filter(|n| (n.diameter - nozzle.diameter).abs() < 1e-3 && same_flow(nozzle.kind, n))
            .collect();
        let soft = |n: &&&Nozzle| !n.steel.is_empty() && hrc.abs() > nozzle_hrc(n.steel);
        (!fit.is_empty() && fit.iter().all(soft)).then(|| (material.clone(), steel(fit[0].steel)))
    })
}

impl Session {
    pub(super) fn bambu_lan_json(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "bambu_bridge" => {
                if args.get("retry").and_then(Value::as_bool) == Some(true) {
                    self.bambu.client.retry();
                }
                if args.get("start").and_then(Value::as_bool) == Some(true) {
                    let _ = self.bambu.client.start();
                }
                Ok(self.bridge_json())
            }
            "bambu_printers" => self.bambu_printers(),
            "bambu_printer_add" => self.bambu_printer_add(args),
            "bambu_printer_remove" => {
                let dev_id = needed(args, "dev_id")?;
                lock(&self.bambu.kept).remove(dev_id)?;
                self.bambu.client.forget(dev_id);
                self.bambu.client.set_codes(lock(&self.bambu.kept).codes());
                self.bambu_printers()
            }
            "bambu_printer_code" => self.bambu_printer_code(args),
            "bambu_select" => {
                let dev_id = needed(args, "dev_id")?;
                let mut kept = lock(&self.bambu.kept);
                if kept.get(dev_id).is_none() {
                    return Err("There is no such printer.".into());
                }
                kept.select(dev_id)?;
                drop(kept);
                self.bambu_printers()
            }
            "bambu_connect" => self.bambu_connect(args),
            "bambu_state" => self.bambu_state(args),
            "bambu_send_prepare" => self.bambu_send_prepare(args),
            "bambu_send" => self.bambu_send(args),
            "bambu_task" => {
                let task = args
                    .get("task")
                    .and_then(Value::as_u64)
                    .ok_or("task was not given")?;
                let tasks = lock(&self.bambu.tasks);
                let (progress, _) = tasks.get(&task).ok_or("There is no such send.")?;
                let p = lock(progress).clone();
                Ok(json!({
                    "task": task, "percent": p.percent, "message": p.message, "done": p.done, "ok": p.ok,
                    "error": p.error, "detail": p.detail, "code": p.code, "refused": p.refused,
                    "ask_code": p.ask_code,
                }))
            }
            "bambu_task_cancel" => {
                let task = args
                    .get("task")
                    .and_then(Value::as_u64)
                    .ok_or("task was not given")?;
                if let Some((_, cancel)) = lock(&self.bambu.tasks).get(&task) {
                    cancel.store(true, Ordering::SeqCst);
                }
                Ok(json!({ "task": task }))
            }
            "bambu_control" => self.bambu_control(args),
            "bambu_options" => {
                let flag = |key: &str| args.get(key).and_then(Value::as_bool);
                let mut kept = lock(&self.bambu.kept);
                let was = kept.options.clone();
                kept.set_options(Options {
                    bed_leveling: flag("bed_leveling").or(was.bed_leveling),
                    flow_cali: flag("flow_cali").or(was.flow_cali),
                    timelapse: flag("timelapse").or(was.timelapse),
                    nozzle_offset_cali: flag("nozzle_offset_cali").or(was.nozzle_offset_cali),
                })?;
                Ok(json!({}))
            }
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// `{ state, said, found, bridge_version, plugin_version }`.
    fn bridge_json(&self) -> Value {
        let client = &self.bambu.client;
        let state = client.state();
        let (key, said) = match &state {
            State::Absent => (
                "absent",
                format!(
                    "{} {}",
                    tr("Network plug-in missing"),
                    "No UltraNet bridge was found, so this app cannot print to a Bambu Lab printer over the local network. Nothing is sent to one until the bridge is installed."
                ),
            ),
            State::Idle => ("idle", String::new()),
            State::Running => ("running", String::new()),
            State::Refused(why) => ("refused", why.clone()),
            State::Failed(why) => ("failed", why.clone()),
            State::GaveUp(why) => ("gave_up", why.clone()),
        };
        let hello = client.hello().unwrap_or_default();
        json!({
            "state": key,
            "said": client.scrub(&said),
            "found": client.found().is_some(),
            "bridge_version": hello.bridge_version,
            "plugin_version": hello.plugin_version,
            "protocol": [hello.protocol, hello.minor],
        })
    }

    /// The printer models the reference knows (`resources/printers`).
    pub(super) fn bambu_models(&self) -> Vec<Model> {
        let dir = lock(&self.state)
            .library
            .as_ref()
            .map(|library| library.dir().join("..").join("printers"));
        dir.map(|dir| printers::models(&dir)).unwrap_or_default()
    }

    /// `{ printers [{ dev_id, name, ip, model, model_name, has_access_code,
    /// selected }], selected, models [{ id, name }], problem }`.
    pub(super) fn bambu_printers(&self) -> Result<Value, String> {
        let models = self.bambu_models();
        // The account (section 16): who, and its printers without codes.
        let account = self.account_status();
        let account_printers = self.account_printers_json(&models);
        self.bambu_moved();
        let kept = lock(&self.bambu.kept);
        // "Other Device": those neither added nor in the account's list.
        let heard = self.bambu.nearby.printers();
        let nearby: Vec<Value> = (heard.iter())
            .filter(|one| {
                one.listed(kept.account.is_some())
                    && kept.get(&one.dev_id).is_none()
                    && kept.account_printer(&one.dev_id).is_none()
            })
            .map(|one| {
                json!({
                    "dev_id": one.dev_id,
                    "name": one.name,
                    "ip": one.ip,
                    "model": one.model,
                    "model_name": models.iter().find(|m| m.id == one.model).map(|m| m.name.clone()),
                    "lan": one.lan,
                })
            })
            .collect();
        let list: Vec<Value> = kept
            .printers
            .iter()
            .map(|p| {
                json!({
                    "dev_id": p.dev_id,
                    "name": p.name,
                    "ip": p.ip,
                    "model": p.model,
                    "model_name": models.iter().find(|m| m.id == p.model).map(|m| m.name.clone()),
                    "has_access_code": kept.has_code(&p.dev_id),
                    "selected": kept.selected.as_deref() == Some(p.dev_id.as_str()),
                    "in_account": kept.account_printer(&p.dev_id).is_some(),
                    // Heard of on the local network lately.
                    "heard": heard.iter().any(|one| one.dev_id == p.dev_id),
                })
            })
            .collect();
        Ok(json!({
            "printers": list,
            "selected": kept.selected,
            "models": models.iter().map(|m| json!({ "id": m.id, "name": m.name })).collect::<Vec<_>>(),
            "problem": kept.problem,
            // Where the codes are kept, said when it is not the system's
            // store as it should be; and whether a code can be had without
            // asking the system's store (which may ask the person), so the
            // page dials a printer by itself only then.
            "secrets": {
                "notice": kept.notice,
                "at_hand": kept.codes_at_hand(),
                "kept_in": match kept.store() {
                    crate::secrets::Kind::System | crate::secrets::Kind::Unavailable => "system",
                    crate::secrets::Kind::File => "file",
                    crate::secrets::Kind::Memory => "memory",
                },
            },
            "bridge": self.bridge_json(),
            "account": account,
            "account_printers": account_printers,
            "nearby": nearby,
        }))
    }

    /// A printer added that announces another address (`on_machine_alive`:
    /// "ip changed") is kept with it, but for one connected: that one is
    /// where it was. Their serials.
    fn bambu_moved(&self) -> Vec<String> {
        let mut moved = Vec::new();
        for one in self.bambu.nearby.printers() {
            let mut kept = lock(&self.bambu.kept);
            let Some(printer) = kept.get(&one.dev_id).filter(|p| p.ip != one.ip).cloned() else {
                continue;
            };
            if self.bambu.client.remote(&one.dev_id).session == Link::Connected {
                continue;
            }
            if kept
                .put(
                    Printer {
                        ip: one.ip,
                        ..printer
                    },
                    None,
                )
                .is_ok()
            {
                moved.push(one.dev_id);
            }
        }
        moved
    }

    /// "Connect the printer using IP and access code", "Manual Setup": the
    /// address, the access code, the serial, the model and a name, checked
    /// as the dialog checks them (`on_text`: a well-formed IP, eight
    /// letters or digits, fifteen characters of serial, eighteen of an
    /// A2L's, a name; a serial heard on the network is right), the serial
    /// put in upper case (`on_ok`). Kept and selected.
    fn bambu_printer_add(&self, args: &Value) -> Result<Value, String> {
        let field = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let (ip, code, name, serial, model) = (
            field("ip"),
            args.get("access_code")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            field("name"),
            field("serial").to_uppercase(),
            field("model"),
        );
        if !printers::is_ip(&ip) {
            return Err("The IP address is not valid.".into());
        }
        // A printer of the account may be added with its address alone: the
        // code the account gave is used (section 16.5); one typed wins.
        let account_code = code.is_empty()
            && lock(&self.bambu.kept)
                .account_printer(&serial)
                .is_some_and(|p| p.has_code);
        if !account_code && !printers::is_access_code(&code) {
            return Err("The access code is eight letters or digits.".into());
        }
        if !matches!(serial.chars().count(), 15 | 18)
            && !(self.bambu.nearby.printers().iter())
                .any(|one| one.dev_id.eq_ignore_ascii_case(&serial))
            && lock(&self.bambu.kept).account_printer(&serial).is_none()
        {
            return Err("The serial number is 15 or 18 characters.".into());
        }
        if name.is_empty() {
            return Err(tr("The name is not allowed to be empty."));
        }
        if !model.is_empty() && !self.bambu_models().iter().any(|m| m.id == model) {
            return Err("That printer model is not known.".into());
        }
        {
            let mut kept = lock(&self.bambu.kept);
            kept.put(
                Printer {
                    dev_id: serial.clone(),
                    name,
                    ip,
                    model,
                },
                (!account_code).then_some(code),
            )?;
            kept.select(&serial)?;
            self.bambu.client.set_codes(kept.codes());
        }
        self.bambu.client.forget(&serial);
        self.bambu_printers()
    }

    /// "The printer refused the access code. Re-enter it": a new code for
    /// a printer added.
    fn bambu_printer_code(&self, args: &Value) -> Result<Value, String> {
        let dev_id = needed(args, "dev_id")?;
        let code = needed(args, "access_code")?;
        if !printers::is_access_code(code) {
            return Err("The access code is eight letters or digits.".into());
        }
        let mut kept = lock(&self.bambu.kept);
        let printer = kept
            .get(dev_id)
            .cloned()
            .ok_or("There is no such printer.")?;
        kept.put(printer, Some(code.to_owned()))?;
        self.bambu.client.set_codes(kept.codes());
        drop(kept);
        self.bambu.client.forget(dev_id);
        self.bambu_printers()
    }

    /// The printer named, else the one selected.
    pub(super) fn bambu_printer(&self, args: &Value) -> Result<Printer, String> {
        let kept = lock(&self.bambu.kept);
        let dev_id = args
            .get("dev_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| kept.selected.clone())
            .ok_or_else(|| tr("No available printers"))?;
        kept.get(&dev_id)
            .cloned()
            .ok_or_else(|| "There is no such printer.".into())
    }

    /// A printer's access code, read from where codes are kept the first
    /// time one is needed (which may make the system ask the person), and
    /// handed to the bridge's list of what it must never say.
    pub(super) fn bambu_code(&self, dev_id: &str) -> Result<Option<String>, String> {
        let mut kept = lock(&self.bambu.kept);
        let code = kept.code(dev_id)?;
        self.bambu.client.set_codes(kept.codes());
        Ok(code)
    }

    /// Dials the printer (`MachineObject::connect`), starting the bridge if
    /// need be; answers as `bambu_state`.
    pub(super) fn bambu_connect(&self, args: &Value) -> Result<Value, String> {
        self.bambu_moved();
        let printer = self.bambu_printer(args)?;
        let Some(code) = self.bambu_code(&printer.dev_id)? else {
            return Err("Not sent: no access code has been entered for this printer.".into());
        };
        // Started here: a bridge that is absent or refused is said, nothing tried.
        if let Err(why) = self.bambu.client.start() {
            return Ok(
                json!({ "dev_id": printer.dev_id, "bridge": self.bridge_json(), "error": why }),
            );
        }
        let _ = self
            .bambu
            .client
            .connect(&printer.dev_id, &printer.ip, &code);
        // "Incorrect password": the code is forgotten, to be entered again
        // (GUI_App.cpp l.2690, `erase_user_access_code`).
        if self.bambu.client.remote(&printer.dev_id).refused {
            let mut kept = lock(&self.bambu.kept);
            kept.forget_code(&printer.dev_id)?;
            self.bambu.client.set_codes(kept.codes());
        }
        self.bambu_state(&json!({ "dev_id": printer.dev_id }))
    }

    /// The printer for Device: `{ dev_id, name, bridge, session (idle,
    /// connecting, connected, failed, lost), refused, said, machine
    /// { state, said, file, percent, left, left_text, layer, total_layers,
    /// nozzle, bed, chamber, sdcard, secured, ams [...] } }`. Asks nothing
    /// of the bridge, but re-dials a session that was lost, or that the
    /// printer did not answer (never one whose code it refused), when
    /// `redial` is given (the reference's reconnect, `LanReconnectLadder`).
    fn bambu_state(&self, args: &Value) -> Result<Value, String> {
        let moved = self.bambu_moved();
        let printer = self.bambu_printer(args)?;
        let client = &self.bambu.client;
        let remote = client.remote(&printer.dev_id);
        // A session lost was dialled with the code, which is at hand; one
        // that failed is dialled again where the printer is now.
        let elsewhere = moved.contains(&printer.dev_id)
            && matches!(remote.session, Link::Failed(_) | Link::Lost);
        if args.get("redial").and_then(Value::as_bool) == Some(true)
            && (elsewhere
                || remote.session == Link::Lost
                    && remote.since.elapsed() > client.timeouts.redial_lost
                || matches!(remote.session, Link::Failed(_))
                    && !remote.refused
                    && remote.since.elapsed() > client.timeouts.redial_failed)
            && client.state() == State::Running
            && let Some(code) = self.bambu_code(&printer.dev_id)?
        {
            client.forget(&printer.dev_id);
            let _ = client.connect(&printer.dev_id, &printer.ip, &code);
        }
        let remote = client.remote(&printer.dev_id);
        let m = &remote.machine;
        let (session, said) = match &remote.session {
            Link::Idle => ("idle", String::new()),
            Link::Connecting => ("connecting", tr("Synchronizing device information")),
            Link::Connected => ("connected", String::new()),
            Link::Failed(msg) if remote.refused => ("failed", {
                let _ = msg;
                tr("Incorrect password")
            }),
            Link::Failed(msg) if msg == "Synchronizing device information time out" => {
                ("failed", tr("Synchronizing device information time out"))
            }
            Link::Failed(msg) => (
                "failed",
                tr("Connect %s failed! [SN:%s, code=%s]")
                    .replacen("%s", &printer.name, 1)
                    .replacen("%s", &printer.dev_id, 1)
                    .replacen("%s", &client.scrub(msg), 1),
            ),
            Link::Lost => ("lost", tr("Offline")),
        };
        if remote.session == Link::Connected && m.ready() {
            self.ams_seen(&printer, m);
        }
        let ams: Vec<Value> = m
            .ams
            .iter()
            .map(|ams| {
                json!({
                    "id": ams.id,
                    "trays": ams.trays.iter().map(|tray| {
                        let id = m.number(&ams.id, &tray.id);
                        json!({
                            "tray": id, "name": m.tray_name(id), "type": tray.display_type(),
                            "color": tray.color, "exists": tray.exists, "remain": tray.remain,
                            "active": m.tray_now == id.to_string(),
                        })
                    }).collect::<Vec<_>>(),
                })
            })
            .collect();
        let percent = m.printing() || m.print_status == "FINISH";
        Ok(json!({
            "dev_id": printer.dev_id,
            "name": printer.name,
            "ip": printer.ip,
            "bridge": self.bridge_json(),
            "session": session,
            "refused": remote.refused,
            "said": said,
            "machine": {
                "ready": m.ready(),
                "state": m.print_status,
                "said": state_said(m),
                "file": client.scrub(if m.subtask.is_empty() { &m.gcode_file } else { &m.subtask }),
                "percent": if percent { m.percent } else { None },
                "left": m.left,
                "left_text": m.left.filter(|_| percent).map(time_dhm),
                "layer": m.layer,
                "total_layers": m.total_layers,
                "nozzle": m.nozzle.map(|(t, target)| json!([t, target])),
                "bed": m.bed.map(|(t, target)| json!([t, target])),
                "chamber": m.chamber,
                "sdcard": m.sdcard,
                "secured": m.secured,
                "can_pause": m.print_status == "RUNNING",
                "can_resume": m.paused(),
                "can_stop": m.print_status == "RUNNING" || m.paused(),
                "ams": ams,
            },
        }))
    }

    /// The plate as "Send print job to" reads it.
    fn bambu_plate(&self, args: &Value) -> Result<PlateInfo, String> {
        let (done, plate) = self.done(args)?;
        let gcode = done
            .gcode
            .as_ref()
            .map_err(|_| tr("Cannot send the print job for empty plate"))?;
        let used = super::print_host::printed_in(&done.sliced);
        let settings = &done.sliced.settings;
        let texts = |key: &str| {
            settings
                .texts(key)
                .map(<[String]>::to_vec)
                .unwrap_or_default()
        };
        let (colours, kinds, ids, vendors) = (
            texts("filament_colour"),
            texts("filament_type"),
            texts("filament_ids"),
            texts("filament_vendor"),
        );
        let hrc_of = texts("required_nozzle_HRC");
        let filaments: Vec<Filament> = used
            .iter()
            .map(|&index| Filament {
                id: index,
                color: colours.get(index).cloned().unwrap_or_default(),
                kind: kinds.get(index).cloned().unwrap_or_default(),
                filament_id: ids.get(index).cloned().unwrap_or_default(),
                brand: vendors.get(index).cloned().unwrap_or_default(),
            })
            .collect();
        let hrc = used
            .iter()
            .map(|&index| {
                (
                    kinds.get(index).cloned().unwrap_or_default(),
                    hrc_of
                        .get(index)
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0),
                )
            })
            .collect();
        let (diameters, pins, slots) = (
            texts("filament_diameter"),
            texts("filament_rack_nozzle_diameter"),
            texts("filament_rack_nozzle_slot"),
        );
        let places = edge_engine::rack_places(settings);
        let own: Option<f64> = settings
            .texts("nozzle_diameter")
            .and_then(|all| all.first().and_then(|d| d.trim().parse().ok()));
        // The flow of a filament set to no place, where the slice names no
        // nozzle: the rack's, where all its nozzles for 1.75 mm filament
        // have the same.
        let mut flows = (places.first().into_iter().flatten())
            .map(|place| place.kind)
            .filter(|kind| *kind != "TPU285");
        let shared = flows
            .next()
            .filter(|first| flows.all(|flow| flow == *first));
        let pinned = (used.iter().copied())
            .filter(|index| {
                (slots.get(*index)).is_some_and(|v| v.trim().parse::<f64>().is_ok_and(|v| v > 0.0))
            })
            .collect();
        let printed = done.sliced.printed_nozzles();
        let rack_needs = used
            .iter()
            .map(|&index| {
                // The nozzle the slice has it on; its place's kind is what
                // it was laid for, in a rack of several.
                let on = printed.iter().find(|nozzle| nozzle.filament == index);
                let number = |all: &[String]| {
                    all.get(index)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .filter(|v| *v > 0.0)
                };
                let place = number(&slots).and_then(|slot| places.first()?.get(slot as usize - 1));
                (
                    number(&diameters).is_some_and(|d| d > 2.0),
                    (on.map(|n| n.diameter).or(place.map(|p| p.size)))
                        .or(number(&pins))
                        .or(own),
                    (on.map(|n| n.kind).or(place.map(|p| p.kind)))
                        .or(shared)
                        .map(str::to_owned),
                )
            })
            .collect();
        let numbers = |key: &str| -> Vec<i64> {
            texts(key)
                .iter()
                .map(|v| v.trim().parse().unwrap_or(-1))
                .collect()
        };
        let sides = Sides::new(
            sliced_map(&gcode.text),
            &numbers("physical_extruder_map"),
            &used,
        );
        let diameters = (texts("nozzle_diameter").iter())
            .filter_map(|d| d.trim().parse().ok())
            .collect();
        let flows = texts("nozzle_volume_type");
        let extruders = settings.texts("nozzle_diameter").map_or(1, <[String]>::len);
        let rack = texts("extruder_max_nozzle_count")
            .iter()
            .any(|n| n.trim().parse::<i64>().is_ok_and(|n| n > 1));
        let model_id = {
            let state = lock(&self.state);
            state.library.as_ref().and_then(|library| {
                let model = settings.text("printer_model")?;
                library.model_id(model.trim())
            })
        };
        Ok(PlateInfo {
            project_filaments: colours
                .len()
                .max(kinds.len())
                .max(used.iter().map(|f| f + 1).max().unwrap_or(0)),
            filaments,
            filament_ids: ids,
            hrc,
            bed: settings
                .text("curr_bed_type")
                .unwrap_or_default()
                .trim()
                .to_owned(),
            model_id,
            nozzle_diameter: own,
            plate: plate.unwrap_or(1),
            extruders,
            rack,
            rack_needs,
            sides: sides.filter(|_| extruders == 2),
            diameters,
            flows,
            printed,
            pinned,
        })
    }

    /// The mapping shown: the one picked (a tray for each filament, -1
    /// none), else the reference's auto-match with the slots the plate was
    /// confirmed with. Its validity, and what is said of slots not taken.
    fn bambu_mapping(
        &self,
        args: &Value,
        dev_id: &str,
        machine: &Machine,
        plate: &PlateInfo,
    ) -> (Vec<Mapped>, bool, Vec<String>) {
        match args.get("mapping").and_then(Value::as_array) {
            Some(picked) => {
                let mut result: Vec<Mapped> = plate
                    .filaments
                    .iter()
                    .enumerate()
                    .map(|(at, f)| {
                        mapping::picked(
                            machine,
                            f.id,
                            picked.get(at).and_then(Value::as_i64).unwrap_or(-1),
                        )
                    })
                    .collect();
                let valid = mapping::is_valid(machine, &mut result, true);
                (result, valid, Vec::new())
            }
            None => {
                let mut result = match &plate.sides {
                    Some(sides) => mapping::auto_map_sides(machine, &plate.filaments, sides),
                    None => mapping::auto_map(machine, &plate.filaments).1,
                };
                let said = match plate.sides.as_ref().filter(|_| machine.is_two()) {
                    Some(sides) => self.confirmed_slots(
                        args,
                        plate.plate,
                        dev_id,
                        machine,
                        (&plate.filaments, sides),
                        &mut result,
                    ),
                    None => Vec::new(),
                };
                let valid = mapping::is_valid(machine, &mut result, false);
                (result, valid, said)
            }
        }
    }

    /// How the printer takes a plate's nozzles, asked while the dialog is
    /// open (`check_nozzle_mapping`): the note under the status and whether
    /// it warns. It never stops the send: the bridge asks again as it sends,
    /// and does without an answer.
    fn bambu_nozzle_note(
        &self,
        args: &Value,
        printer: &Printer,
        machine: &Machine,
        plate: &PlateInfo,
        mapped: &[Mapped],
    ) -> Option<(String, bool)> {
        // A printer out of Developer Mode takes no such message unsigned.
        if machine.secured == Some(true) || !rack_request::applies(machine, &plate.printed, mapped)
        {
            return None;
        }
        let (done, _) = self.done(args).ok()?;
        let flow_cali = (args.get("flow_cali").and_then(Value::as_bool))
            .or(lock(&self.bambu.kept).options.flow_cali)
            .unwrap_or(true);
        let request = |order: &[u32]| {
            rack_request::build(&rack_request::Request {
                calibration: flow_cali,
                order,
                mapped,
                printed: &plate.printed,
                nozzles: &machine.nozzles,
                preset: &plate.own_nozzles(),
            })
        };
        let of = (printer.dev_id.clone(), done.number, request(&[]));
        let mut asked = lock(&self.bambu.asked);
        if asked.as_ref().is_none_or(|asked| asked.of != of) {
            // Its order is read from the G-code, once for each question.
            let order = edge_engine::sliced_file::filament_order(&done.gcode.as_ref().ok()?.text);
            let mut message: Value = serde_json::from_str(&request(&order)).ok()?;
            let number = sequence();
            message["print"]["sequence_id"] = json!(number);
            let sent = self.bambu.client.publish(&printer.dev_id, &message, 0) == Ok(0);
            *asked = Some(Asked {
                of,
                sequence: sent.then_some(number),
                at: std::time::Instant::now(),
            });
        }
        let asked = asked.as_ref()?;
        let number = asked.sequence.as_ref()?;
        match &machine.nozzle_reply {
            Some(reply) if reply.sequence == *number => reply.refused.then(|| {
                let mut said = tr("The printer did not confirm how it maps the filaments to its nozzles");
                if !reply.reason.is_empty() {
                    said = format!("{said} ({})", reply.reason);
                }
                let after = tr("The job can still be sent: it goes out without a nozzle mapping, as before. To use other extruders or AMS slots, change the filament arrangement.");
                (format!("{said}. {after}"), true)
            }),
            _ if asked.at.elapsed() > Duration::from_secs(15) => None,
            _ => Some((
                tr("Asking the printer how it maps the filaments to its nozzles..."),
                false,
            )),
        }
    }

    /// What is said while the printer has not said how it stands (no
    /// bridge, no session, no report yet); none once it has.
    pub(super) fn bambu_reading(&self, remote: &Remote) -> Option<Status> {
        match self.bambu.client.state() {
            State::Running => {}
            State::Idle => {
                return Some(Status::new(
                    "reading",
                    tr("Synchronizing device information"),
                    false,
                    false,
                ));
            }
            _ => {
                return Some(Status::new(
                    "bridge",
                    self.bridge_json()["said"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    true,
                    false,
                ));
            }
        }
        match &remote.session {
            Link::Connected => {}
            Link::Failed(_) if remote.refused => {
                return Some(Status::new(
                    "refused",
                    tr("The printer refused the access code. Re-enter it"),
                    true,
                    false,
                ));
            }
            Link::Failed(_) | Link::Lost => {
                return Some(Status::new(
                    "timeout",
                    tr("Synchronizing device information time out"),
                    true,
                    false,
                ));
            }
            Link::Idle | Link::Connecting => {
                return Some(Status::new(
                    "reading",
                    tr("Synchronizing device information"),
                    false,
                    false,
                ));
            }
        }
        if !remote.machine.ready() {
            return Some(Status::new(
                "reading",
                tr("Synchronizing device information"),
                false,
                false,
            ));
        }
        None
    }

    /// `update_show_status`, for a printer in LAN mode with one extruder.
    fn bambu_status(
        &self,
        printer: &Printer,
        remote: &Remote,
        plate: Option<&PlateInfo>,
        use_ams: bool,
        timelapse: bool,
        (mapped, valid): (&[Mapped], bool),
    ) -> Status {
        let plate = match plate {
            Some(plate) => plate,
            None => {
                return Status::new(
                    "blank_plate",
                    tr("Cannot send the print job for empty plate"),
                    true,
                    false,
                );
            }
        };
        if let Some(reading) = self.bambu_reading(remote) {
            return reading;
        }
        let m = &remote.machine;
        // `is_blocking_printing`: the file's model against the printer's.
        let models = self.bambu_models();
        if let Some(profile) = &plate.model_id
            && !printer.model.is_empty()
            && !printers::matches(profile, &printer.model, &models)
        {
            let name_of = |id: &str| {
                models
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| m.name.replace("Bambu Lab ", ""))
                    .unwrap_or_else(|| {
                        tr("%s, no printer definition in this build").replace("%s", id)
                    })
            };
            return Status::new(
                "unsupported_printer",
                tr("The selected printer (%s) is incompatible with the chosen printer profile in the slicer (%s).")
                    .replacen("%s", &name_of(&printer.model), 1)
                    .replacen("%s", &name_of(profile), 1),
                true,
                false,
            );
        }
        if let Some(why) = not_sent_to(printer, plate, m) {
            return Status::new("not_sent_to", why, true, false);
        }
        if m.printing() {
            return Status::new(
                "in_printing",
                tr("The printer is busy on other print job"),
                true,
                false,
            );
        }
        if !m.without_sd && m.sdcard == Some(false) && !m.emmc {
            return Status::new(
                "no_sdcard",
                tr("An SD card needs to be inserted before printing."),
                true,
                false,
            );
        }
        if m.sdcard == Some(false) && !m.emmc {
            return Status::new(
                "lan_no_sdcard",
                tr("An SD card needs to be inserted before printing via LAN."),
                true,
                true,
            );
        }
        // `has_tips`.
        let tips = timelapse && m.sdcard == Some(false);
        if !use_ams {
            return if tips {
                Status::new(
                    "timelapse_no_sdcard",
                    tr("An SD card needs to be inserted to record timelapse."),
                    true,
                    true,
                )
            } else {
                Status::new("ready", String::new(), false, true)
            };
        }
        // `PrintStatusAmsMappingWrongExtruder`: the printer would otherwise
        // share the filaments out anew by itself.
        if let Some(sides) = &plate.sides {
            let wrong = mapping::wrong_side(m, mapped, sides);
            if let Some(first) = wrong.first() {
                let list: Vec<String> = wrong.iter().map(|id| (id + 1).to_string()).collect();
                let side = side_name(sides.side(*first));
                return Status::new(
                    "ams_mapping_wrong_extruder",
                    tr("Filament %s was sliced for the %s extruder, but its AMS slot feeds the other extruder. Pick a slot on the %s extruder's AMS, or re-slice with the printer connected so the grouping follows the AMS.")
                        .replacen("%s", &list.join(", "), 1)
                        .replacen("%s", &side, 1)
                        .replacen("%s", &side, 1),
                    true,
                    false,
                );
            }
        }
        if valid {
            if tips {
                return Status::new(
                    "timelapse_no_sdcard",
                    tr("An SD card needs to be inserted to record timelapse."),
                    true,
                    true,
                );
            }
            return Status::new(
                "ams_mapping_success",
                tr(
                    "Filaments to AMS slots mappings have been established. You can click a filament above to change its mapping AMS slot",
                ),
                false,
                true,
            );
        }
        Status::new(
            "ams_mapping_invalid",
            tr(
                "Please click each filament above to specify its mapping AMS slot before sending the print job",
            ),
            true,
            false,
        )
    }

    /// "Send print job to": `{ printers, account_printers (the account's
    /// not added yet, as `bambu_printers` lists them), printer, ip, bridge, plate, bed, bed_gcode,
    /// filaments [{ id, color, type, tray, tray_name, tray_color, tray_type }],
    /// trays [{ tray, name, type, color, exists }], options { bed_leveling,
    /// flow_cali, timelapse, use_ams: { shown, value } }, status { key,
    /// message, warning, can_send }, note { message, warning }, unslotted
    /// [what is said of confirmed slots not taken], arrange (whether the
    /// filament arrangement is offered), refused }`. `use_ams`, `flow_cali` and `mapping` as
    /// the page has them; else the reference's first offer.
    fn bambu_send_prepare(&self, args: &Value) -> Result<Value, String> {
        self.bambu_project(args)?;
        let printers_list = self.bambu_printers()?;
        let printer = self.bambu_printer(args).ok();
        let plate = self.bambu_plate(args).ok();
        let options = lock(&self.bambu.kept).options.clone();
        let on = |o: Option<bool>| o.unwrap_or(true);
        // The account's printers not added yet (section 16.5), beside those
        // added (SelectMachine.cpp lists the account's machines with the LAN
        // ones): the cloud gives no address, so choosing one asks for it,
        // after which it is a printer added like any other. Never a code.
        let account_printers: Vec<Value> = printers_list["account_printers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["added"] != true)
            .cloned()
            .collect();
        let Some(printer) = printer else {
            return Ok(json!({
                "printers": printers_list["printers"], "account_printers": account_printers,
                "nearby": printers_list["nearby"],
                "printer": null, "bridge": self.bridge_json(),
                "status": { "key": "invalid_printer", "message": tr("No available printers"), "warning": true, "can_send": false },
            }));
        };
        // Synchronized with the printer when the dialog opens.
        if args.get("connect").and_then(Value::as_bool) == Some(true)
            && self.bambu.client.remote(&printer.dev_id).session != Link::Connected
        {
            let _ = self.bambu_connect(&json!({ "dev_id": printer.dev_id }));
        }
        // One look at the printer for the mapping and the checks alike.
        let remote = self.bambu.client.remote(&printer.dev_id);
        let machine = &remote.machine;
        let use_ams = maps(
            machine,
            args.get("use_ams").and_then(Value::as_bool).unwrap_or(true),
        );
        let timelapse = args
            .get("timelapse")
            .and_then(Value::as_bool)
            .unwrap_or(on(options.timelapse));
        let (mapped, valid, unslotted) = match &plate {
            Some(plate) if use_ams => self.bambu_mapping(args, &printer.dev_id, machine, plate),
            _ => (Vec::new(), false, Vec::new()),
        };
        let status = self.bambu_status(
            &printer,
            &remote,
            plate.as_ref(),
            use_ams,
            timelapse,
            (&mapped, valid),
        );
        let note = (plate.as_ref())
            .filter(|_| status.can_send && use_ams)
            .and_then(|plate| self.bambu_nozzle_note(args, &printer, machine, plate, &mapped))
            .map(|(message, warning)| json!({ "message": message, "warning": warning }));
        let filaments: Vec<Value> = plate
            .as_ref()
            .map(|plate| {
                plate
                    .filaments
                    .iter()
                    .enumerate()
                    .map(|(at, f)| {
                        let m = mapped.get(at);
                        json!({
                            "id": f.id, "color": f.color, "type": f.kind,
                            "side": plate.sides.as_ref().filter(|_| machine.is_two()).map(|s| ["left", "right"][s.side(f.id)]),
                            "tray": m.map_or(-1, |m| m.tray_id),
                            "tray_name": machine.tray_name(m.map_or(-1, |m| m.tray_id)),
                            "tray_color": m.map(|m| m.color.clone()),
                            "tray_type": m.map(|m| m.kind.clone()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Of two extruders, the one a slot feeds and a filament is printed
        // by ("left", "right"): the page offers a filament its own side's.
        let sides = plate
            .as_ref()
            .and_then(|p| p.sides.as_ref())
            .filter(|_| machine.is_two());
        let side = |physical: Option<i64>| {
            let side = sides?.side_of(physical?)?;
            Some(if side == 0 { "left" } else { "right" })
        };
        let trays: Vec<Value> = machine
            .offered()
            .into_iter()
            .filter_map(|id| {
                let tray = machine.tray(id)?;
                Some(json!({ "tray": id, "name": machine.tray_name(id), "type": tray.display_type(), "color": tray.color, "exists": tray.exists, "side": side(machine.extruder_of(id)) }))
            })
            .collect();
        let bed = plate.as_ref().map(|p| p.bed.clone()).unwrap_or_default();
        // `show_nozzle_mapping_note`: offered once it comes to the slots.
        let arrange = plate.as_ref().is_some_and(|p| p.extruders == 2)
            && matches!(
                status.key,
                "ams_mapping_success"
                    | "ams_mapping_invalid"
                    | "ams_mapping_wrong_extruder"
                    | "timelapse_no_sdcard"
            );
        Ok(json!({
            "printers": printers_list["printers"],
            "account_printers": account_printers,
            "nearby": printers_list["nearby"],
            "printer": printer.dev_id,
            "ip": printer.ip,
            "bridge": self.bridge_json(),
            "plate": plate.as_ref().map(|p| p.plate),
            "bed": bed,
            "bed_gcode": bed_gcode(&bed),
            "filaments": filaments,
            "trays": trays,
            "options": {
                "bed_leveling": { "shown": true, "value": on(options.bed_leveling) },
                "flow_cali": { "shown": true, "value": on(options.flow_cali) },
                "timelapse": { "shown": true, "value": timelapse },
                "nozzle_offset_cali": { "shown": machine.is_two(), "value": on(options.nozzle_offset_cali) },
                "use_ams": { "shown": machine.has_ams() && !machine.is_rack() && !machine.is_two(), "value": use_ams },
            },
            "status": status.json(),
            "note": note,
            "unslotted": unslotted,
            "arrange": arrange,
            "refused": remote.refused,
        }))
    }

    /// The project's printer is Bambu Lab's.
    pub(super) fn bambu_project(&self, args: &Value) -> Result<(), String> {
        let bambu = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            super::export::is_bambu(&project.choices, project.file.as_deref())
        };
        if bambu {
            Ok(())
        } else {
            Err("This is for a Bambu Lab printer.".into())
        }
    }

    /// "Send": the checks of `on_ok_btn`, then one question (`{ confirm {
    /// title, lines, blocking, ok, answer } }`, `send_ask`) until
    /// `confirmed` is its `answer`, or at once a blocking one; then the
    /// sliced file written and the send started: `{ task }`. Never sent
    /// without a question answered.
    fn bambu_send(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        self.bambu_project(args)?;
        let printer = self.bambu_printer(args)?;
        let code = self
            .bambu_code(&printer.dev_id)?
            .ok_or("Not sent: no access code has been entered for this printer.")?;
        let plate = self.bambu_plate(args)?;
        let remote = self.bambu.client.remote(&printer.dev_id);
        let machine = &remote.machine;
        let flag = |key: &str, default: bool| args["options"][key].as_bool().unwrap_or(default);
        let options = lock(&self.bambu.kept).options.clone();
        let use_ams = maps(machine, flag("use_ams", true));
        let (bed_leveling, flow_cali, timelapse) = (
            flag("bed_leveling", options.bed_leveling.unwrap_or(true)),
            flag("flow_cali", options.flow_cali.unwrap_or(true)),
            flag("timelapse", options.timelapse.unwrap_or(true)),
        );
        let offset_cali = flag(
            "nozzle_offset_cali",
            options.nozzle_offset_cali.unwrap_or(true),
        );
        let (mapped, valid, unslotted) = if use_ams {
            self.bambu_mapping(args, &printer.dev_id, machine, &plate)
        } else {
            (Vec::new(), false, Vec::new())
        };
        let status = self.bambu_status(
            &printer,
            &remote,
            Some(&plate),
            use_ams,
            timelapse,
            (&mapped, valid),
        );
        if !status.can_send {
            return Err(status.message);
        }
        // Reckoned anew here: only the slots the dialog showed are sent from.
        // Those picked by hand are the ones asked for.
        if use_ams
            && args.get("mapping").is_none()
            && let Some(shown) = args.get("shown").and_then(Value::as_array)
            && !(shown.iter().map(Value::as_i64)).eq(mapped.iter().map(|m| Some(m.tray_id)))
        {
            return Ok(json!({ "confirm": {
                "title": tr("Send print job to"),
                "lines": [tr("The filament slots have changed since they were shown. Nothing was sent: check them and send again.")],
                "blocking": true,
            } }));
        }
        // `on_ok_btn`.
        let mut lines: Vec<String> = unslotted;
        let mut blocking = false;
        if let Some(profile) = &plate.model_id
            && !printer.model.is_empty()
            && profile != &printer.model
        {
            // Orca: a P1P and a P1S are the same here.
            let p1 = |id: &str| id == "C11" || id == "C12";
            if !(p1(profile) && p1(&printer.model)) {
                lines.push(tr("The printer type selected when generating G-code is not consistent with the currently selected printer. It is recommended that you use the same printer type for slicing."));
            }
        }
        let blacklist = self.bambu_blacklist();
        let mut prohibited: Option<String> = None;
        let mut unknown = false;
        for (at, m) in mapped.iter().enumerate() {
            let brand = plate
                .filaments
                .get(at)
                .map(|f| f.brand.as_str())
                .unwrap_or_default();
            if let Some(entry) = mapping::blacklisted(&blacklist, brand, &m.kind.to_uppercase()) {
                if entry.action == "warning" {
                    lines.push(tr(&entry.said));
                } else if entry.action == "prohibition"
                    // About feeding through an AMS, which a spool holder
                    // does not.
                    && !((machine.is_rack() || machine.is_two()) && is_holder(m.tray_id))
                {
                    prohibited = Some(tr(&entry.said));
                }
            }
            // A tray that does not say what it holds (`TrayType::THIRD`, `EMPTY`).
            if m.tray_id >= 0
                && machine
                    .tray(m.tray_id)
                    .is_none_or(|tray| !tray.ready() || !tray.exists)
            {
                unknown = true;
            }
        }
        if let Some(prohibited) = prohibited
            && use_ams
        {
            // `show_errors`: "Errors", the one sentence, nothing to confirm.
            return Ok(
                json!({ "confirm": { "title": tr("Errors"), "lines": [prohibited], "blocking": true } }),
            );
        }
        if unknown {
            lines.push(tr("There are some unknown filaments in the AMS mappings. Please check whether they are the required filaments. If they are okay, press \"Confirm\" to start printing."));
        }
        // The one nozzle: as the list of them has it, else the report's own
        // (DeviceManager.cpp `current_nozzle_type`, `current_nozzle_diameter`).
        let (kind, memorized) = match machine.nozzle_on(0).filter(|one| !one.steel.is_empty()) {
            Some(one) => (Some(one.steel), Some(one.diameter)),
            None => (machine.nozzle_type.as_deref(), machine.nozzle_diameter),
        };
        if let Some(kind) = kind.filter(|k| {
            !k.is_empty() && *k != "undefine" && !machine.is_rack() && !machine.is_two()
        }) {
            if let (Some(sliced), Some(memorized)) = (plate.nozzle_diameter, memorized)
                && memorized > 0.0
                && (sliced - memorized).abs() > 1e-6
            {
                lines.push(format!(
                    "{}\n    {}\n    {}\n",
                    tr("Your nozzle diameter in sliced file is not consistent with memorized nozzle. If you changed your nozzle lately, please go to Device > Printer Parts to change settings."),
                    tr("nozzle in preset: %.1f %s").replace("%.1f", &format!("{sliced:.1}")).replace(" %s", ""),
                    tr("nozzle memorized: %.1f %s").replace("%.1f", &format!("{memorized:.1}")).replace(" %s", ""),
                ));
            }
            let printer_hrc = nozzle_hrc(kind);
            if let Some((material, _)) = plate
                .hrc
                .iter()
                .find(|(_, hrc)| hrc.abs() > printer_hrc.abs())
            {
                blocking = true;
                lines.push(
                    tr("Printing high temperature material (%s material) with %s may cause nozzle damage")
                        .replacen("%s", material, 1)
                        .replacen("%s", &steel(kind), 1),
                );
            }
        }
        // Of two extruders each has its own nozzle (`is_same_nozzle_diameters`,
        // `is_same_nozzle_type`), looked at when it prints anything.
        if let Some(sides) = plate.sides.as_ref().filter(|_| machine.is_two()) {
            // One extruder has a rack beside it: any of its nozzles will do,
            // and a size it lacks altogether refuses the send.
            let racked = plate.rack;
            let untold = rack_untold(&plate, machine);
            if untold && plate.printed.iter().any(|nozzle| nozzle.extruder == 1) {
                lines.push(tr("The printer has not said which nozzles are in its rack. Check that it has those this plate was sliced for."));
            }
            if racked {
                let (lacks, other) = rack_problems(&plate, sides, machine);
                blocking |= !lacks.is_empty();
                lines.extend(lacks);
                lines.extend(other);
                if let Some((material, kind)) = too_hard(&plate, sides, machine).filter(|_| !untold)
                {
                    blocking = true;
                    lines.push(
                        tr("Printing high temperature material (%s material) with %s may cause nozzle damage")
                            .replacen("%s", &material, 1)
                            .replacen("%s", &kind, 1),
                    );
                }
            }
            for side in 0..2 {
                if racked && sides.physical(side) == 0 {
                    continue;
                }
                let own = |f: &Filament| sides.side(f.id) == side;
                let Some(nozzle) = machine.nozzle_on(sides.physical(side)) else {
                    continue;
                };
                if !plate.filaments.iter().any(own) {
                    continue;
                }
                if let Some(sliced) = plate.diameters.get(side)
                    && !racked
                    && nozzle.diameter > 0.0
                    && (sliced - nozzle.diameter).abs() > 1e-6
                {
                    lines.push(format!(
                        "{}\n    {}\n    {}\n",
                        tr("Your nozzle diameter in sliced file is not consistent with memorized nozzle. If you changed your nozzle lately, please go to Device > Printer Parts to change settings."),
                        tr("nozzle in preset: %.1f %s").replace("%.1f", &format!("{sliced:.1}")).replace("%s", &side_name(side)),
                        tr("nozzle memorized: %.1f %s").replace("%.1f", &format!("{:.1}", nozzle.diameter)).replace("%s", &side_name(side)),
                    ));
                }
                // The reference does not look at the flow.
                if let Some(flow) = plate.flows.get(side)
                    && !same_flow(flow, nozzle)
                {
                    lines.push(
                        tr("The plate was sliced for a %s nozzle on the %s extruder, and the printer reports another kind.")
                            .replacen("%s", &tr(flow.trim()), 1)
                            .replacen("%s", &side_name(side), 1),
                    );
                }
                let hard = plate
                    .filaments
                    .iter()
                    .zip(&plate.hrc)
                    .find(|(f, (_, hrc))| own(f) && hrc.abs() > nozzle_hrc(nozzle.steel));
                if let Some((_, (material, _))) = hard.filter(|_| !nozzle.steel.is_empty()) {
                    blocking = true;
                    lines.push(
                        tr("Printing high temperature material (%s material) with %s may cause nozzle damage")
                            .replacen("%s", material, 1)
                            .replacen("%s", &steel(nozzle.steel), 1),
                    );
                }
            }
        }
        // The nozzle of a rack each filament is fed to (the reference looks
        // at the extruder's one nozzle only, which a rack does not name).
        if machine.is_rack() {
            for (at, m) in mapped.iter().enumerate() {
                let Some(nozzle) = machine.nozzle_of(m.tray_id) else {
                    continue;
                };
                let slot = machine.tray_name(m.tray_id);
                let (thick, size, flow) = plate.rack_needs.get(at).cloned().unwrap_or_default();
                if thick != nozzle.thick() {
                    blocking = true;
                    let said = if thick {
                        "Slot %s feeds a nozzle for 1.75 mm filament, and its filament is 2.85 mm thick. Choose a slot that feeds a TPU285 nozzle."
                    } else {
                        "Slot %s feeds a TPU285 nozzle, which takes 2.85 mm filament only. Choose another slot."
                    };
                    lines.push(tr(said).replacen("%s", &slot, 1));
                }
                if let Some(size) = size
                    && nozzle.diameter > 0.0
                    && (size - nozzle.diameter).abs() > 1e-6
                {
                    blocking = true;
                    lines.push(
                        tr("Slot %s feeds a %g mm nozzle, and its filament was sliced for one of %g mm.")
                            .replacen("%s", &slot, 1)
                            .replacen("%g", &nozzle.diameter.to_string(), 1)
                            .replacen("%g", &size.to_string(), 1),
                    );
                }
                // A warning, as for two extruders: the plate still prints,
                // at speeds meant for the other kind.
                if let Some(flow) = flow
                    && !thick
                    && !nozzle.thick()
                    && !same_flow(&flow, nozzle)
                {
                    lines.push(
                        tr("Slot %s feeds another kind of nozzle than the %s one its filament was sliced for.")
                            .replacen("%s", &slot, 1)
                            .replacen("%s", &tr(flow.trim()), 1),
                    );
                }
                if let Some((material, hrc)) = plate.hrc.get(at)
                    && !nozzle.steel.is_empty()
                    && hrc.abs() > nozzle_hrc(nozzle.steel)
                {
                    blocking = true;
                    lines.push(
                        tr("Printing high temperature material (%s material) with %s may cause nozzle damage")
                            .replacen("%s", material, 1)
                            .replacen("%s", &steel(nozzle.steel), 1),
                    );
                }
            }
        }
        let ask = send_ask(
            !lines.is_empty(),
            blocking,
            args.get("confirmed").and_then(Value::as_str),
        );
        if ask == SendAsk::Printer {
            return Ok(json!({ "confirm": {
                "title": tr("Send print job to"),
                "lines": [printer_question(&printer.name, &printer.ip)],
                "blocking": false,
                "ok": tr("Send"),
                "answer": "printer",
            } }));
        }
        if ask != SendAsk::Send {
            let mut shown = vec![tr("Please check the following:")];
            shown.extend(
                lines
                    .iter()
                    .enumerate()
                    .map(|(at, line)| format!("{}. {line}", at + 1)),
            );
            shown.push(if blocking {
                tr("Please fix the error above, otherwise printing cannot continue.")
            } else {
                tr("Please click the confirm button if you still want to proceed with printing.")
            });
            return Ok(json!({ "confirm": {
                "title": tr("Warning"),
                "lines": shown,
                "blocking": blocking,
                "ok": tr("Confirm"),
                "answer": "warning",
            } }));
        }
        // The options are remembered (`app_config` "print").
        lock(&self.bambu.kept).set_options(Options {
            bed_leveling: Some(bed_leveling),
            flow_cali: Some(flow_cali),
            timelapse: Some(timelapse),
            nozzle_offset_cali: match machine.is_two() {
                true => Some(offset_cali),
                false => options.nozzle_offset_cali,
            },
        })?;
        // The sliced file, as "Export plate sliced file" writes it.
        let task = self.bambu.next_task.fetch_add(1, Ordering::SeqCst);
        let folder = bambu_folder()?;
        let ready = self.sliced_project(args, false)?;
        let project_name: String = {
            let (file, name, _) = ready.naming();
            let stem = super::export::suggested_sliced(file, name, None, false, false);
            stem.trim_end_matches(".gcode.3mf")
                .chars()
                .take(100)
                .collect()
        };
        let path = folder.join(format!("{project_name}.gcode.3mf"));
        let saving = self.saving(&ready.choices, Some(&ready.file))?;
        let pictures = super::export::pictures(args)?;
        // Shown on Device while it is printed, whatever the printer keeps.
        let picture = (pictures.get(&plate.plate))
            .filter(|drawn| !drawn.plate.is_empty())
            .map(|drawn| super::printers::base64(&drawn.plate));
        ready
            .write(
                &path,
                saving,
                false,
                pictures,
                // A Bambu Lab printer's G-code has none of its own.
                &Default::default(),
            )
            .map_err(|_| tr("Abnormal print file data. Please slice again"))?;
        let verify = folder.join("check_access_code.txt");
        std::fs::write(&verify, "just a test file")
            .map_err(|_| tr("Abnormal print file data. Please slice again"))?;
        // `get_ams_mapping_result`; with "Enable AMS" off, the first
        // filament's colour and type only (`on_send_print`).
        let (ams_mapping, ams_mapping2, ams_mapping_info) = if use_ams {
            mapping::compose(
                &mapped,
                &plate.filaments,
                plate.project_filaments,
                &plate.filament_ids,
                plate.sides.as_ref(),
            )
            .map(|(a, b, c, _)| (a, b, c))
            .unwrap_or_default()
        } else {
            let info = plate.filaments.first().map(|f| {
                json!([{ "sourceColor": f.color.trim_start_matches('#').chars().take(8).collect::<String>(), "filamentType": f.kind }]).to_string()
            });
            (String::new(), String::new(), info.unwrap_or_default())
        };
        // Asked of a printer with a rack beside two extruders alone.
        let nozzle_mapping_request =
            match use_ams && rack_request::applies(machine, &plate.printed, &mapped) {
                true => {
                    let (done, _) = self.done(args)?;
                    let gcode = (done.gcode.as_ref())
                        .map_err(|_| tr("Cannot send the print job for empty plate"))?;
                    rack_request::build(&rack_request::Request {
                        calibration: flow_cali,
                        order: &edge_engine::sliced_file::filament_order(&gcode.text),
                        mapped: &mapped,
                        printed: &plate.printed,
                        nozzles: &machine.nozzles,
                        preset: &plate.own_nozzles(),
                    })
                }
                false => String::new(),
            };
        let models = self.bambu_models();
        let ftp_folder = models
            .iter()
            .find(|m| m.id == printer.model)
            .map(|m| m.ftp_folder.clone())
            .unwrap_or_default();
        let params = json!({
            "dev_id": printer.dev_id,
            "task_name": "",
            "project_name": project_name,
            "preset_name": format!("{project_name}_plate_{}", plate.plate),
            "filename": path.to_string_lossy(),
            "config_filename": "",
            "plate_index": plate.plate,
            "ftp_folder": ftp_folder,
            "ftp_file": "", "ftp_file_md5": "",
            "ams_mapping": ams_mapping,
            "ams_mapping2": ams_mapping2,
            "ams_mapping_info": ams_mapping_info,
            "nozzles_info": mapping::nozzles_info(&plate.diameters, &plate.flows),
            "connection_type": "lan",
            "comments": "",
            "origin_profile_id": 0, "stl_design_id": 0, "origin_model_id": "",
            "print_type": "from_normal",
            "dst_file": "",
            "dev_name": printer.name,
            "use_ssl_for_ftp": true,
            "use_ssl_for_mqtt": true,
            "task_bed_leveling": bed_leveling,
            "task_flow_cali": flow_cali,
            "task_vibration_cali": false,
            "task_layer_inspect": true,
            "task_record_timelapse": timelapse,
            "task_use_ams": use_ams && (!machine.is_two() || mapping::uses_ams(&mapped)),
            "task_bed_type": bed_gcode(&plate.bed),
            "extra_options": "",
            "auto_bed_leveling": 0, "auto_flow_cali": 0, "auto_offset_cali": if machine.is_two() && offset_cali { 2 } else { 0 },
            "nozzle_mapping_request": nozzle_mapping_request,
            "extruder_cali_manual_mode": 0,
        });
        // No card, and the printer prints from its internal storage: no
        // check (PrintJob.cpp l.217).
        let verify = (!(machine.sdcard == Some(false) && machine.emmc)).then_some(verify);
        let plan = Plan {
            dev_id: printer.dev_id.clone(),
            ip: printer.ip.clone(),
            code,
            params,
            verify,
            file: path,
        };
        let progress = Arc::new(Mutex::new(Progress::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&self.bambu.tasks).insert(task, (progress.clone(), cancel.clone()));
        let client = self.bambu.client.clone();
        let way = Way {
            action: PrintAction::SentAndStarted,
            connection: "bambu_lan",
            // Never its serial number, which stands for a name it has not
            // (plain_name).
            printer: plain_name(&printer.name, &printer.ip, &[&printer.dev_id, &plan.code]),
            file: project_name.clone(),
        };
        let sending = (self.sending(args, &ready.plates(), &way)?)
            .carrying(self.sent_store(), || Carried::passing(&plan.file));
        let used = self.spools_used(&ready.plates());
        let session = Arc::downgrade(self);
        let shown = (client.clone(), printer.dev_id.clone(), plate.plate);
        let name = project_name.clone();
        let sent = move || {
            if let Some(picture) = picture {
                let (client, dev_id, plate) = shown;
                client.sent_picture(&dev_id, &project_name, plate, picture);
            }
            if let Some(session) = session.upgrade() {
                session.sent(sending, None);
                session.take_off_spools(used);
            }
        };
        let language = lock(&self.language).clone();
        std::thread::spawn(move || {
            crate::api::i18n::with(language, || {
                // Read before it is sent: it is gone afterwards.
                let objects = bambu_objects::of_file(&plan.file, &plan.dev_id, &name, true);
                client.starts(&plan.dev_id, &name);
                let sent = || {
                    client.sent_jobs(objects);
                    sent();
                };
                send::run(&client, plan, &progress, &cancel, sent);
            });
            let _ = std::fs::remove_dir_all(folder);
        });
        Ok(json!({ "task": task }))
    }

    /// Pause, resume, stop (`command_task_pause`, `_resume`, `_abort`):
    /// stop only once confirmed ("Cancel print", "Are you sure you want to
    /// cancel this print?").
    fn bambu_control(&self, args: &Value) -> Result<Value, String> {
        let printer = self.bambu_printer(args)?;
        let action = needed(args, "action")?;
        let command = match action {
            "pause" => "pause",
            "resume" => "resume",
            "stop" => {
                if args.get("confirmed").and_then(Value::as_bool) != Some(true) {
                    return Ok(
                        json!({ "confirm": { "title": tr("Cancel print"), "lines": [tr("Are you sure you want to cancel this print?")], "blocking": false } }),
                    );
                }
                "stop"
            }
            other => return Err(format!("{other} is not pause, resume or stop")),
        };
        let remote = self.bambu.client.remote(&printer.dev_id);
        if remote.session != Link::Connected {
            return Err(tr("Offline"));
        }
        if remote.machine.secured == Some(true) {
            return Err(tr(
                "This printer is not in Developer Mode, so it rejects commands from EdgeSlicer. Turn on LAN Only + Developer Mode on the printer.",
            ));
        }
        let message =
            json!({ "print": { "command": command, "param": "", "sequence_id": sequence() } });
        let ret = self.bambu.client.publish(&printer.dev_id, &message, 1)?;
        if ret != 0 {
            return Err(format!("The printer was not sent the command ({ret})."));
        }
        Ok(json!({ "sent": command }))
    }
}

#[cfg(test)]
#[path = "bambu_lan_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "bambu_rack_tests.rs"]
mod rack_tests;

#[cfg(test)]
#[path = "arrangement_tests.rs"]
mod arrangement_tests;

#[cfg(test)]
#[path = "ams_sync_tests.rs"]
mod ams_sync_tests;
