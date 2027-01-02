//! "Print history": when, where and as what each plate of a project was
//! sent or written to a file (PlatePrintHistoryDialog.cpp,
//! PlatePrintHistoryRecorder.cpp; the file's side is
//! `edge_engine::PrintHistory`).
//!
//! A plate's history goes with the plate, by its key
//! (`edge_engine::ModelPlate::key`), and is no part of undo: a send stays
//! on the list whatever is taken back after it, and a plate that undo
//! brings back has its list again. It is unsaved work until the project
//! is saved.
//!
//! What a plate was is taken down as it is sent ([`Session::sending`]) and
//! put on its list once that went through ([`Session::sent`]). The
//! reference takes it all down at the end, by the plate's place in the
//! list, so that one moved or changed meanwhile gets another's entry or
//! passes as what was sent. An address is never kept in a printer's
//! place, as the reference has it for a U1: a project is handed on.

use std::{
    collections::{BTreeMap, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use edge_engine::{Bed, Model, PrintAction, PrintEntry, PrintHistory};
use serde_json::{Value, json};

use super::{
    Done, File, Project, Session, costs,
    i18n::tr,
    lock, preset_files,
    print_host::printed_in,
    sent::{self, Carried, Entry, Film, Gone, Shelf, Store},
};
use crate::hosts::snapmaker;

/// The calls answered here.
pub(super) const JSON: [&str; 2] = ["print_history", "print_history_clear"];

/// What the plates of a project have been through, by their keys: now,
/// and as its file has it.
#[derive(Debug, Default)]
pub(super) struct Prints {
    now: BTreeMap<u64, PrintHistory>,
    saved: BTreeMap<u64, PrintHistory>,
}

impl Prints {
    /// Of a model as it was read.
    pub(super) fn of(model: &Model) -> Self {
        let now = model.print_histories();
        Self {
            saved: now.clone(),
            now,
        }
    }

    /// Whether something was put on a list or taken off since it was saved.
    pub(super) fn unsaved(&self) -> bool {
        self.now != self.saved
    }

    /// The lists, to be written with a model and then to be the ones
    /// [`Self::wrote`].
    pub(super) fn lists(&self) -> BTreeMap<u64, PrintHistory> {
        self.now.clone()
    }

    pub(super) fn wrote(&mut self, lists: BTreeMap<u64, PrintHistory>) {
        self.saved = lists;
    }

    /// Whether a plate was sent to a printer.
    pub(super) fn was_sent(&self, key: Option<u64>) -> bool {
        (key.and_then(|key| self.now.get(&key))).is_some_and(|list| list.last_sent().is_some())
    }
}

/// How plates leave: what is done, and with which file on which printer.
pub(super) struct Way {
    pub(super) action: PrintAction,
    /// The reference's word for the way (`connection_label`).
    pub(super) connection: &'static str,
    /// What the printer goes by; empty for a file.
    pub(super) printer: String,
    /// The file's name, without its folder.
    pub(super) file: String,
}

impl Way {
    /// To a file: `path` may have folders before the name.
    pub(super) fn file(path: &std::path::Path) -> Self {
        Self {
            action: PrintAction::Exported,
            connection: "file",
            printer: String::new(),
            file: (path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}

/// Plates on their way, as they were when they left.
pub(super) struct Sending {
    project: u32,
    plates: Vec<(u64, PrintEntry)>,
    /// For the list of every project's sends (`sent.rs`): the project's file,
    /// what was used, a cover, and what goes, where a copy of it is kept.
    path: Option<String>,
    filaments: Vec<Film>,
    cover: Option<Vec<u8>>,
    carried: Option<(Carried, Store)>,
}

impl Sending {
    /// With the file that goes, where a copy of it is wanted.
    pub(super) fn carrying(
        mut self,
        store: Option<Store>,
        carried: impl FnOnce() -> Option<Carried>,
    ) -> Self {
        self.carried = store.and_then(|store| Some((carried()?, store)));
        self
    }

    /// The one entry of this send among those of every project.
    fn gone(&mut self, shelf: Shelf, most: usize) -> Option<Gone> {
        let (_, first) = self.plates.first()?;
        if !first.action.is_send() {
            return None;
        }
        let one = self.plates.len() == 1;
        let entry = Entry {
            id: first.uid.clone(),
            project: first.title.clone(),
            path: self.path.take(),
            plates: (self.plates.iter())
                .map(|(_, plate)| plate.plate_number)
                .collect(),
            plate_name: match one {
                true => first.plate_name.trim().to_owned(),
                false => String::new(),
            },
            printer: first.printer_name.clone(),
            model: first.printer_model.clone(),
            connection: first.connection.clone(),
            action: first.action.key().to_owned(),
            file: first.file_name.clone(),
            seconds: self.plates.iter().map(|(_, it)| it.time_estimate_s).sum(),
            grams: self.plates.iter().map(|(_, it)| it.filament_g).sum(),
            offset: first.utc_offset_min,
            filaments: std::mem::take(&mut self.filaments),
            time: 0,
            kept: None,
        };
        Some(Gone {
            shelf,
            entry,
            cover: self.cover.take(),
            carried: self.carried.take(),
            most,
        })
    }
}

/// A printer's name, unless it is what the printer is reached or told by:
/// its host alone, or a serial number or key anywhere in it.
pub(super) fn plain_name(name: &str, host: &str, secrets: &[&str]) -> String {
    let (low, host) = (name.trim().to_lowercase(), host.trim().to_lowercase());
    let host = host.split("://").last().unwrap_or_default();
    let told = (secrets.iter())
        .map(|secret| secret.trim().to_lowercase())
        .any(|secret| secret.len() >= 6 && low.contains(&secret));
    match told || low == host.trim_end_matches('/') {
        true => String::new(),
        false => name.to_owned(),
    }
}

/// Whether a word of a printer's name is an address rather than a name
/// (GcodeArchive.cpp `word_is_address`).
fn is_address(word: &str) -> bool {
    let word = word
        .trim_end_matches(['(', ')', '[', '<', '>', ',', ';', '"', '\''])
        .trim_start_matches(['(', '<', ',', ';', '"', '\'']);
    if word.contains("://") || word.starts_with('[') && word.contains(']') {
        return true;
    }
    let word = word.to_ascii_lowercase();
    // "pi@printer.local"
    let word = word.rsplit('@').next().unwrap_or_default();
    let plain = |text: &str| {
        !text.is_empty()
            && (text.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    if let Some((host, port)) = word.rsplit_once(':')
        && (2..=5).contains(&port.len())
        && port.chars().all(|c| c.is_ascii_digit())
        && plain(host)
    {
        return true;
    }
    let host = word.trim_end_matches('.');
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let Some((before, last)) = host.rsplit_once('.').filter(|_| plain(host)) else {
        return false;
    };
    ["local", "lan", "home", "internal", "arpa"].contains(&last)
        || before.contains('.') && last.len() >= 2 && last.chars().all(|c| c.is_ascii_alphabetic())
}

/// What a printer is put down as: its name, unless that is where it is.
/// Its model, which is put down beside it, then stands for it.
fn name_of(printer: &str, model: &str) -> String {
    let name = printer.trim();
    if name.is_empty() || name.split_whitespace().any(is_address) {
        model.to_owned()
    } else {
        name.to_owned()
    }
}

/// A new entry's own name: twelve digits of chance.
fn uid() -> String {
    format!("{:012x}", RandomState::new().build_hasher().finish() >> 16)
}

/// How far the clock here is from UTC at `at`, in minutes.
fn offset_at(at: i64) -> i32 {
    let Some(at) = u64::try_from(at)
        .ok()
        .and_then(|at| UNIX_EPOCH.checked_add(Duration::from_secs(at)))
    else {
        return 0;
    };
    let here: chrono::DateTime<chrono::Local> = at.into();
    here.offset().local_minus_utc() / 60
}

/// `2026-10-05T14:03:22Z`.
fn utc(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|at| at.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// Where a bare model of a project would be put, for its fingerprint.
fn bed_of(project: &Project) -> Option<Bed> {
    project.bed.map(Bed::of)
}

impl Session {
    /// Takes down plates of the project `args` names as they are now that
    /// they are on their way: each by its number (none in a file without
    /// plates) with its slice.
    pub(super) fn sending(
        &self,
        args: &Value,
        plates: &[(Option<u32>, Arc<Done>)],
        way: &Way,
    ) -> Result<Sending, String> {
        let (project, title, file, bed) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.name.clone(),
                project.file.clone(),
                bed_of(project),
            )
        };
        let path = (file.as_deref())
            .and_then(|file| file.path.as_deref())
            .map(super::shown);
        let cover = (plates.iter()).find_map(|(plate, _)| sent::cover_of(args, plate.unwrap_or(1)));
        let filaments = sent::together(plates.iter().flat_map(|(_, done)| films_of(done)));
        let plates = (file.as_deref().into_iter())
            .flat_map(|file| plates.iter().map(move |plate| (file, plate)))
            .filter_map(|(file, (plate, done))| {
                let key = file.model.plate_key(*plate)?;
                let entry = entry_of(file, *plate, done, bed.as_ref(), &title, way);
                Some((key, entry))
            })
            .collect();
        Ok(Sending {
            project,
            plates,
            path,
            filaments,
            cover,
            carried: None,
        })
    }

    /// Puts plates that left on their lists: with what became of them
    /// where it is not what was meant. A project closed since has none. What
    /// went to a printer is also on the list of every project's sends, which
    /// is written apart from this.
    pub(super) fn sent(&self, mut sending: Sending, became: Option<PrintAction>) {
        let at = preset_files::now();
        let (time, offset) = (utc(at), offset_at(at));
        for (_, entry) in &mut sending.plates {
            entry.uid = uid();
            entry.time_utc.clone_from(&time);
            entry.utc_offset_min = offset;
            entry.action = became.unwrap_or(entry.action);
        }
        let most = self.sent_most();
        if let Some(mut gone) = (self.sent_shelf()).and_then(|shelf| sending.gone(shelf, most)) {
            gone.entry.time = at;
            self.sent_list.note(gone);
        }
        let mut state = lock(&self.state);
        let Some(index) = state.index_of(sending.project) else {
            return;
        };
        let lists = &mut state.projects[index].prints.now;
        for (key, entry) in sending.plates {
            lists.entry(key).or_default().add(entry);
        }
    }

    pub(super) fn print_history_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "print_history" => self.print_history(args),
            "print_history_clear" => self.print_history_clear(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The history of a plate (the one named, else the one shown), as its
    /// window shows it: `{ plate, title, changed, entries: [{ time, action,
    /// said, printer, lines: [[label, value]] }] }`, the newest first.
    /// `printer`: whether it went to one. `changed`: a sentence, when the
    /// plate is not what was last sent of it.
    fn print_history(&self, args: &Value) -> Result<Value, String> {
        let (file, plate, bed, list) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let plate = plate_of(project, args);
            let file = project.file.clone().ok_or("There is no such plate.")?;
            let key = (file.model.plate_key(plate)).ok_or("There is no such plate.")?;
            let list = project.prints.now.get(&key).cloned().unwrap_or_default();
            (file, plate, bed_of(project), list)
        };
        let named = (file.plates.iter())
            .find(|own| Some(own.id) == plate)
            .map(|own| own.name.trim())
            .filter(|name| !name.is_empty())
            .map_or_else(
                || tr("Plate %d").replace("%d", &plate.unwrap_or(1).to_string()),
                str::to_owned,
            );
        // Only a plate that was sent is measured.
        let changed = list.last_sent().is_some()
            && list.changed_since_sent(&file.model.plate_fingerprint(bed.as_ref(), plate));
        Ok(json!({
            "plate": plate,
            "title": tr("Print history - %s").replace("%s", &named),
            "changed": changed.then(|| {
                tr("This plate was changed after it was last sent to a printer.")
            }),
            "entries": list.entries().iter().rev().map(shown).collect::<Vec<_>>(),
        }))
    }

    /// "Clear history", once the page has asked.
    fn print_history_clear(&self, args: &Value) -> Result<Value, String> {
        {
            let mut state = lock(&self.state);
            let at = state.target(args)?;
            let project = &mut state.projects[at];
            let plate = plate_of(project, args);
            let key = (project.file.as_ref())
                .and_then(|file| file.model.plate_key(plate))
                .ok_or("There is no such plate.")?;
            project.prints.now.remove(&key);
        }
        self.print_history(args)
    }
}

fn plate_of(project: &Project, args: &Value) -> Option<u32> {
    (args.get("plate").and_then(Value::as_u64))
        .and_then(|plate| u32::try_from(plate).ok())
        .filter(|plate| *plate > 0)
        .or(project.plate)
}

/// The filaments a plate is printed in, with what each comes to.
fn films_of(done: &Done) -> Vec<Film> {
    let settings = &done.sliced.settings;
    let own = |key: &str, slot: usize| {
        (settings.texts(key).and_then(|all| all.get(slot)))
            .cloned()
            .unwrap_or_default()
    };
    let grams = (done.gcode.as_ref().ok())
        .map(|gcode| costs::grams_each(&gcode.summary, settings))
        .unwrap_or_default();
    (printed_in(&done.sliced).into_iter())
        .map(|slot| Film {
            colour: own("filament_colour", slot),
            kind: own("filament_type", slot),
            grams: grams.get(slot).copied().unwrap_or_default(),
        })
        .collect()
}

/// What is put down of a plate that leaves, but when it did.
fn entry_of(
    file: &File,
    plate: Option<u32>,
    done: &Done,
    bed: Option<&Bed>,
    title: &str,
    way: &Way,
) -> PrintEntry {
    let settings = &done.sliced.settings;
    let model = (settings.text("printer_model"))
        .unwrap_or_default()
        .to_owned();
    let summary = done.gcode.as_ref().ok().map(|gcode| &gcode.summary);
    PrintEntry {
        printer_name: match way.action {
            PrintAction::Exported => String::new(),
            _ => name_of(&way.printer, &model),
        },
        printer_model: model,
        connection: way.connection.to_owned(),
        action: way.action,
        file_name: way.file.clone(),
        plate_number: plate.unwrap_or(1),
        plate_name: (file.plates.iter())
            .find(|own| Some(own.id) == plate)
            .map(|own| own.name.clone())
            .unwrap_or_default(),
        title: title.to_owned(),
        time_estimate_s: summary.map_or(0, |summary| summary.seconds.round() as u32),
        filament_g: summary.map_or(0.0, |summary| costs::grams(summary, settings)),
        input_hash: file.model.plate_fingerprint(bed, plate),
        ..PrintEntry::default()
    }
}

/// The reference's words for a way (`connection_label`); one not known
/// here by its own word, made to read.
pub(super) fn connection_said(key: &str) -> String {
    match key {
        "bambu_lan" => tr("Bambu LAN"),
        "bambu_cloud" => tr("Bambu cloud"),
        "snapmaker_lan" => tr("Snapmaker LAN"),
        "snapmaker_cloud" => tr("Snapmaker cloud"),
        "phone_hub" => tr("Phone hub"),
        "bambu_connect" => "Bambu Connect".into(),
        "bambu_connect_stub" => format!("Bambu Connect {}", tr("(test stub, nothing sent)")),
        "file" => tr("File"),
        "octoprint" => "OctoPrint".into(),
        "prusalink" => "PrusaLink".into(),
        "prusaconnect" => "Prusa Connect".into(),
        "elegoolink" => "Elegoo".into(),
        "flashforge" => "Flashforge".into(),
        "crealityprint" => "CrealityPrint".into(),
        "multiace" => "multiACE".into(),
        other => {
            let words = other.replace('_', " ");
            let mut letters = words.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        }
    }
}

/// What was done, by the word it is kept by.
pub(super) fn action_said(key: &str) -> String {
    tr(match key {
        "sent_started" => "Sent and started",
        "uploaded" => "Uploaded only",
        "exported" => "Exported to file",
        _ => "Sent to printer",
    })
}

/// "1 h 23 min", "45 min" or "30 s"; empty for none.
fn duration_said(seconds: u32) -> String {
    let (hours, minutes) = (seconds / 3600, seconds % 3600 / 60);
    match (hours, minutes) {
        (0, 0) if seconds == 0 => String::new(),
        (0, 0) => tr("%d s").replace("%d", &seconds.to_string()),
        (0, _) => tr("%d min").replace("%d", &minutes.to_string()),
        _ => tr("%d h %d min")
            .replacen("%d", &hours.to_string(), 1)
            .replacen("%d", &minutes.to_string(), 1),
    }
}

/// One entry as its window shows it.
fn shown(entry: &PrintEntry) -> Value {
    let time = entry.local_time();
    let printer = entry.action.is_send();
    let mut lines: Vec<(String, String)> = Vec::new();
    if printer {
        lines.push((tr("Printer"), entry.printer_name.clone()));
        lines.push((tr("Model"), entry.printer_model.clone()));
        lines.push((tr("Connection"), connection_said(&entry.connection)));
    }
    let plate = match (entry.plate_number, entry.plate_name.as_str()) {
        (0, _) => String::new(),
        (number, "") => number.to_string(),
        (number, name) => format!("{number} ({name})"),
    };
    lines.push((tr("Plate"), plate));
    lines.push((tr("Title"), entry.title.clone()));
    lines.push((tr("File"), entry.file_name.clone()));
    let mut estimate = duration_said(entry.time_estimate_s);
    if entry.filament_g > 0.0 {
        let grams = tr("%.1f g").replace("%.1f", &format!("{:.1}", entry.filament_g));
        estimate = match estimate.as_str() {
            "" => grams,
            _ => format!("{estimate}, {grams}"),
        };
    }
    lines.push((tr("Estimate"), estimate));
    lines.retain(|(_, value)| !value.is_empty());
    json!({
        "id": entry.uid,
        "time": if time.is_empty() { tr("Unknown time") } else { time },
        "action": entry.action.key(),
        "said": action_said(entry.action.key()),
        "printer": printer,
        "lines": lines,
    })
}

/// The reference's word for the way to a print host: a U1's own, else by
/// the host's name (PlatePrintHistoryRecorder.cpp `connection_key_for_host`).
pub(super) fn way_to(host_type: &str, printer_model: &str) -> &'static str {
    match host_type {
        "octoprint" if snapmaker::is_u1(printer_model) => "snapmaker_lan",
        "octoprint" => "octoprint",
        "elegoolink" => "elegoolink",
        "flashforge" => "flashforge",
        "crealityprint" => "crealityprint",
        _ => "print_host",
    }
}

#[cfg(test)]
mod tests;
