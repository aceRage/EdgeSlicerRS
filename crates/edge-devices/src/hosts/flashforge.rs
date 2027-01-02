//! A Flashforge printer over its own HTTP interface on port 8898, which the
//! Creator 5 and 5 Pro have, and the Adventurer 5M, 5M Pro and AD5X
//! (`Utils/Flashforge.cpp`, `FlashforgeLocalApi`): "Test", the file with the
//! print's choices in the headers (`/uploadGcode`), what the slots of the
//! material station hold (`/detail`), and the search for printers on the
//! network, only when the person asks for it.
//!
//! What the printer answers beyond what the reference reads is from the
//! notes at <https://github.com/Parallel-7/flashforge-api-docs/wiki> (facts
//! alone): the codes of a refusal, the states, that mappings sent with a file
//! that is not started are kept for the next print, whichever that is.
//!
//! Where it differs from the reference, on purpose:
//!
//! - the mappings go only with a print that starts now, for that reason;
//! - each refusal says what to do at the printer;
//! - "Success" proves nothing at this printer, so after a start it is asked
//!   until it says that it is at work;
//! - two filaments are offered two slots where there are two that fit. The
//!   reference takes the nearest colour for each alone, which prints two reds
//!   from one slot;
//! - the printers without a serial number and a check code (TCP port 8899,
//!   M-codes) are not spoken to. That is said, not tried.
//!
//! The check code is a secret: it is in the body or the headers of a request
//! and nowhere else, and whatever the printer says back is shown without it.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Address, Connection, Failure, Form, Host, Http, Options, PICTURE_LIMIT, Progress, StartCheck,
    Status, Stored, Timeouts, Toolhead, Upload, base64, from_base64, snapmaker::FileFilament,
};
use crate::{
    ultranet::nearby::Place,
    words::{fill, tr},
};

/// The port of the printer's interface; one typed with the address is taken
/// instead.
pub const PORT: u16 = 8898;
/// Where a search asks, and where it listens (Flashforge.cpp).
const SEARCH_PORT: u16 = 48899;
const SEARCH_LISTEN: u16 = 18007;
/// The most slots a station has, and so the tools a mapping can name.
pub const SLOTS: usize = 4;
/// The most an answer may be: `/detail` is a few kilobytes.
const ANSWER_LIMIT: usize = 1 << 20;
/// The list of files, where it has each one's details.
const LIST_LIMIT: usize = 4 << 20;

/// Said where there is no serial number or no check code.
pub const NEEDS_BOTH: &str = "A Flashforge printer is reached with its serial number and its check code, which are on its screen. Older ones that have no check code (Adventurer 3 and 4, Guider) cannot be sent to from this app.";
const LAN_OFF: &str = "The printer does not take connections from the local network now. On its screen, open the network settings and turn on LAN-only mode, then try again. If it still does not answer, restart the printer.";
const WRONG_SERIAL: &str = "The printer has another serial number. Compare it with the one on the printer's screen, in its settings.";
const WRONG_CODE: &str = "The printer does not accept this check code. Read it again on the printer's screen, where LAN-only mode is turned on: a new code made there replaces the one before.";
const BUSY: &str = "The printer is busy. Wait until it is done, or finish what is open on its screen, then try again.";
const NO_FILE: &str = "The file is not on the printer any more.";
const INVALID: &str = "Flashforge returned an invalid JSON response.";
const NOT_STARTED: &str = "The file is on the printer, but the printer does not say that it started it. Look at its screen before you send it again.";

// ---- what an answer says ----

/// A number as the printer writes one: also as text, and a truth as 0 or 1
/// (`try_parse_json_int`).
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::Bool(truth) => Some(f64::from(u8::from(*truth))),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number: &f64| number.is_finite())
}

/// A field under its name, or with a capital first letter, as some
/// firmware writes them.
pub fn field<'a>(of: &'a Value, key: &str) -> Option<&'a Value> {
    of.get(key).or_else(|| {
        let mut letters = key.chars();
        let first = letters.next()?.to_ascii_uppercase();
        of.get(format!("{first}{}", letters.as_str()))
    })
}

/// A text of the printer's, short and without control characters.
pub fn text(of: &Value, key: &str) -> String {
    let text = field(of, key).and_then(Value::as_str).unwrap_or_default();
    plain(text, 200)
}

fn plain(text: &str, most: usize) -> String {
    let text: String = (text.chars().filter(|c| !c.is_control()))
        .take(most)
        .collect();
    text.trim().to_owned()
}

/// `#RRGGBB` in capitals, or empty.
pub fn colour(text: &str) -> String {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() >= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("#{}", hex[..6].to_ascii_uppercase())
    } else {
        String::new()
    }
}

/// Why the printer refused, in words that say what to do. `said` is its own
/// message, used for a code nobody knows.
fn refusal(code: i64, said: &str) -> String {
    let lower = said.to_ascii_lowercase();
    match code {
        -2 => tr(LAN_OFF),
        1 if lower.contains("sn ") => tr(WRONG_SERIAL),
        1 => tr(WRONG_CODE),
        2 => tr(BUSY),
        3 => tr(NO_FILE),
        _ => {
            let said = if said.is_empty() {
                "Request failed"
            } else {
                said
            };
            fill(&tr("Flashforge local API error %1%: %2%"), &[&code, &said])
        }
    }
}

/// What `/detail` says a printer is doing, as the notes list the states.
/// One nobody knows is at work.
pub fn state_of(status: &str) -> &'static str {
    match status {
        "ready" => "idle",
        "completed" => "finished",
        "cancel" => "cancelled",
        "printing" | "pausing" => "printing",
        "heating" | "calibrate_doing" | "downloading" | "cloud_slicing" | "sending"
        | "unzipping" => "preparing",
        "pause" => "paused",
        "error" => "error",
        _ => "busy",
    }
}

/// The printer's interface, and what opens it.
#[derive(Clone)]
pub struct Local {
    http: Http,
    serial: String,
    code: String,
}

/// A value that can go in a header as it is.
fn sayable(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && text.bytes().all(|b| b.is_ascii_graphic())
}

/// The address the interface is at: the host typed, on port 8898 unless
/// another is typed with it. Plain HTTP, as the printer has no other
/// (`url_for`).
pub fn address(typed: &str) -> Result<Address, String> {
    let typed = Address::parse(typed)?;
    let host = if typed.host.contains(':') {
        format!("[{}]", typed.host)
    } else {
        typed.host
    };
    Address::parse(&format!("http://{host}:{}/", typed.port.unwrap_or(PORT)))
}

impl Local {
    pub fn new(connection: &Connection, timeouts: Timeouts) -> Result<Self, String> {
        let serial = connection.serial.trim().to_owned();
        let code = (connection.apikey.as_deref().unwrap_or_default())
            .trim()
            .to_owned();
        if serial.is_empty() || code.is_empty() {
            return Err(tr(NEEDS_BOTH));
        }
        if !sayable(&serial) {
            return Err(tr(WRONG_SERIAL));
        }
        if !sayable(&code) {
            return Err(tr(WRONG_CODE));
        }
        let address = address(&connection.print_host)?;
        // Without the key: it goes to this interface in its own way alone.
        let http = Http::new(
            &Connection {
                print_host: address.base,
                ..Connection::default()
            },
            timeouts,
        )?;
        Ok(Self { http, serial, code })
    }

    pub fn address(&self) -> &Address {
        &self.http.address
    }

    pub fn timeouts(&self) -> Timeouts {
        self.http.timeouts
    }

    /// Text of the printer's without what opens it.
    fn without_secrets(&self, text: &str) -> String {
        plain(text, 200)
            .replace(&self.code, "…")
            .replace(&self.serial, "…")
    }

    /// An answer's body, or why it is a refusal (`validate_response`).
    fn accepted(&self, body: &[u8]) -> Result<Value, String> {
        let answer: Value = serde_json::from_slice(body)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| tr(INVALID))?;
        let code = (field(&answer, "code").and_then(number))
            .or_else(|| field(&answer, "err").and_then(number))
            .unwrap_or(0.0) as i64;
        if code == 0 {
            return Ok(answer);
        }
        let said = [text(&answer, "message"), text(&answer, "msg")];
        let said = said.iter().find(|said| !said.is_empty());
        Err(refusal(
            code,
            &self.without_secrets(said.map_or("", String::as_str)),
        ))
    }

    /// One question, answered with at most `limit` bytes.
    pub fn ask(&self, path: &str, more: &Value, limit: usize) -> Result<Value, String> {
        let mut body = json!({ "serialNumber": self.serial, "checkCode": self.code });
        for (key, value) in more.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
        let (status, answer) = self.http.post_limited(path, &body, limit)?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        self.accepted(&answer)
    }

    /// What the printer says of itself.
    pub fn detail(&self) -> Result<Value, String> {
        let answer = self.ask("detail", &Value::Null, ANSWER_LIMIT)?;
        let detail = field(&answer, "detail").cloned().unwrap_or(answer);
        if detail.is_object() {
            Ok(detail)
        } else {
            Err(tr(INVALID))
        }
    }

    /// One command. That it is answered "Success" says nothing of what the
    /// printer did.
    pub fn control(&self, cmd: &str, args: &Value) -> Result<(), String> {
        let told = json!({ "payload": { "cmd": cmd, "args": args } });
        self.ask("control", &told, ANSWER_LIMIT).map(|_| ())
    }

    /// The picture in a file on the printer.
    pub fn picture(&self, name: &str) -> Result<Vec<u8>, String> {
        // As base64, a third longer.
        let limit = PICTURE_LIMIT / 3 * 4 + ANSWER_LIMIT;
        let answer = self.ask("gcodeThumb", &json!({ "fileName": name }), limit)?;
        let picture = (field(&answer, "imageData").and_then(Value::as_str)).unwrap_or_default();
        let picture = from_base64(picture.trim())?;
        if picture.is_empty() || picture.len() > PICTURE_LIMIT {
            return Err("The printer's preview is not a picture.".into());
        }
        Ok(picture)
    }

    /// The files it lists (its latest ten; some models more, with what each
    /// prints with).
    fn files(&self) -> Result<Vec<(Stored, Vec<FileFilament>)>, String> {
        (self.ask("gcodeList", &Value::Null, LIST_LIMIT)).map(|answer| files_in(&answer))
    }

    /// Asks until the printer says it is at work on what it was just sent.
    fn started(&self, progress: &Progress) -> Result<(), Failure> {
        progress.set_stage(&tr("Starting the print"));
        let timeouts = self.timeouts();
        let until = Instant::now() + timeouts.start;
        let pause = (timeouts.start / 20).min(Duration::from_secs(2));
        loop {
            if let Ok(detail) = self.detail() {
                match state_of(&text(&detail, "status")) {
                    "idle" | "finished" | "cancelled" => {}
                    "error" => {
                        return Err(Failure::Error(fill(
                            &tr(
                                "The file is on the printer, but the printer stopped with an error (%s).",
                            ),
                            &[&self.without_secrets(&text(&detail, "errorCode"))],
                        )));
                    }
                    _ => return Ok(()),
                }
            }
            if Instant::now() >= until {
                return Err(Failure::Error(tr(NOT_STARTED)));
            }
            std::thread::sleep(pause);
        }
    }
}

/// The files of an answer to `/gcodeList`, and what each prints with.
pub fn files_in(answer: &Value) -> Vec<(Stored, Vec<FileFilament>)> {
    let list = |key: &str| {
        (field(answer, key).and_then(Value::as_array))
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let details = list("gcodeListDetail");
    let all = if details.is_empty() {
        list("gcodeList")
    } else {
        details
    };
    (all.iter().take(500)).filter_map(listed).collect()
}

/// One file of the list: its name alone, or with its details.
fn listed(one: &Value) -> Option<(Stored, Vec<FileFilament>)> {
    let name = (one.as_str()).or_else(|| field(one, "gcodeFileName")?.as_str())?;
    if name.is_empty() || name.len() > 400 || name.chars().any(char::is_control) {
        return None;
    }
    let at = |key: &str| (field(one, key).and_then(number)).filter(|n| *n > 0.0);
    let tools = (field(one, "gcodeToolDatas").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut file: Vec<FileFilament> = Vec::new();
    for tool in tools.iter().take(SLOTS) {
        let id = (field(tool, "toolId").and_then(number)).filter(|id| *id >= 0.0);
        let Some(index) = id.map(|id| id as usize).filter(|index| *index < SLOTS) else {
            continue;
        };
        if file.iter().all(|one| one.index != index) {
            file.push(FileFilament {
                index,
                number: index + 1,
                color: colour(&text(tool, "materialColor")),
                filament_type: text(tool, "materialName"),
                used: true,
                ..FileFilament::default()
            });
        }
    }
    let types: Vec<&str> = file.iter().map(|one| one.filament_type.as_str()).collect();
    let stored = Stored {
        name: name.to_owned(),
        printable: true,
        print_time: at("printingTime").map(|time| time as u32),
        filament_g: at("totalFilamentWeight"),
        filament_type: types.join(";"),
        thumbnail: Some(name.to_owned()),
        ..Stored::default()
    };
    Some((stored, file))
}

// ---- the slots ----

/// What the slots of the material station hold
/// (`parse_detail_material_slots`); none for a printer without a station.
/// `index` is the slot's number less one.
pub fn slots(detail: &Value) -> Option<Vec<Toolhead>> {
    let nothing = Value::Null;
    let station = field(detail, "matlStationInfo").unwrap_or(&nothing);
    let infos = (field(station, "slotInfos").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let says = |of: &Value, key: &str| field(of, key).and_then(number).unwrap_or(0.0) > 0.0;
    if !says(detail, "hasMatlStation") && !says(station, "slotCnt") && infos.is_empty() {
        return None;
    }
    let mut slots: Vec<Toolhead> = Vec::new();
    for info in infos.iter().filter(|info| info.is_object()).take(SLOTS) {
        let id =
            (field(info, "slotId").and_then(number)).map_or(slots.len() as i64 + 1, |id| id as i64);
        let Some(index) = usize::try_from(id - 1).ok().filter(|index| *index < SLOTS) else {
            continue;
        };
        if slots.iter().any(|slot| slot.index == index) {
            continue;
        }
        slots.push(Toolhead {
            index,
            filament_type: plain(&text(info, "materialName"), 40),
            color: colour(&text(info, "materialColor")),
            loaded: says(info, "hasFilament"),
            ..Toolhead::default()
        });
    }
    slots.sort_by_key(|slot| slot.index);
    Some(slots)
}

/// A material's name as two are compared (`normalize_material`).
pub fn material(name: &str) -> String {
    let name: String = (name.chars().filter(char::is_ascii_alphanumeric))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let has = |part: &str| name.contains(part);
    match () {
        () if has("SILK") => "SILK",
        () if has("PLA") && has("CF") => "PLACF",
        () if has("PETG") && has("CF") => "PETGCF",
        () if has("PLA") => "PLA",
        () if has("ABS") || has("ASA") => "ABS",
        () if has("PETG") => "PETG",
        () if has("TPU") || has("TPE") || has("FLEX") => "TPU",
        () => &name,
    }
    .to_owned()
}

fn fits(filament: &FileFilament, slot: &Toolhead) -> bool {
    let wanted = material(&filament.filament_type);
    slot.loaded && !wanted.is_empty() && wanted == material(&slot.filament_type)
}

/// How far two colours are apart (`color_distance_sq`); one that is not
/// given is white, as the reference takes it.
pub fn apart(one: &str, other: &str) -> i64 {
    let parts = |text: &str| -> [i64; 3] {
        let text = colour(text);
        let at = |i: usize| {
            text.get(i..i + 2)
                .and_then(|hex| i64::from_str_radix(hex, 16).ok())
                .unwrap_or(255)
        };
        [at(1), at(3), at(5)]
    };
    let (one, other) = (parts(one), parts(other));
    (0..3).map(|i| (one[i] - other[i]).pow(2)).sum()
}

/// The slots first offered, by the filament's index in the file, -1 where
/// none fits: of the same material and nearest in colour, each filament its
/// own slot where there are enough. With filaments put on tools by hand
/// (`own_tools`), each the slot of its tool where that fits.
pub fn first_offer(file: &[FileFilament], slots: &[Toolhead], own_tools: bool) -> Vec<i32> {
    let mut mapping = vec![-1; file.len()];
    let used: Vec<&FileFilament> = (file.iter())
        .filter(|filament| filament.used && filament.index < SLOTS)
        .collect();
    let mut wanted = Vec::new();
    for filament in used {
        let own = slots.iter().find(|slot| slot.index == filament.index);
        match own.filter(|slot| own_tools && fits(filament, slot)) {
            Some(slot) => mapping[filament.index] = slot.index as i32,
            None => wanted.push(filament),
        }
    }
    let taken: Vec<usize> = (mapping.iter())
        .filter_map(|slot| usize::try_from(*slot).ok())
        .collect();
    let (_, chosen) = best(&wanted, slots, &taken);
    for (filament, slot) in wanted.iter().zip(chosen) {
        let slot = slot.or_else(|| {
            (slots.iter().filter(|slot| fits(filament, slot)))
                .min_by_key(|slot| apart(&filament.color, &slot.color))
                .map(|slot| slot.index)
        });
        mapping[filament.index] = slot.map_or(-1, |slot| slot as i32);
    }
    mapping
}

/// Each filament a slot of its own: as many as can be, then the nearest
/// colours. At most four of each, so every way is tried.
fn best(
    filaments: &[&FileFilament],
    slots: &[Toolhead],
    taken: &[usize],
) -> ((usize, i64), Vec<Option<usize>>) {
    let Some((first, rest)) = filaments.split_first() else {
        return ((0, 0), Vec::new());
    };
    let ((none, far), mut without) = best(rest, slots, taken);
    without.insert(0, None);
    let mut found = ((none + 1, far), without);
    for slot in slots {
        if taken.contains(&slot.index) || !fits(first, slot) {
            continue;
        }
        let mut taken = taken.to_vec();
        taken.push(slot.index);
        let ((none, far), mut with) = best(rest, slots, &taken);
        let cost = (none, far + apart(&first.color, &slot.color));
        if cost < found.0 {
            with.insert(0, Some(slot.index));
            found = (cost, with);
        }
    }
    found
}

/// Why a print cannot start with these slots (`validate_before_close`), or
/// nothing. `slots` none: without the station.
pub fn mapping_problem(
    file: &[FileFilament],
    mapping: &[i32],
    slots: Option<&[Toolhead]>,
) -> Option<String> {
    let used: Vec<&FileFilament> = file.iter().filter(|filament| filament.used).collect();
    if let Some(past) = used.iter().find(|filament| filament.index >= SLOTS) {
        return Some(fill(
            &tr("Filament %s prints on tool %s, and the printer has four."),
            &[&past.number, &(past.index + 1)],
        ));
    }
    let Some(slots) = slots else {
        return (used.len() > 1).then(|| {
            tr("This plate uses multiple materials. Enable IFS and assign each tool to a printer slot.")
        });
    };
    for filament in used {
        let Some(chosen) = (mapping.get(filament.index)).filter(|slot| **slot >= 0) else {
            return Some(tr(
                "Each project material must be assigned to an IFS slot before printing.",
            ));
        };
        let slot = slots.iter().find(|slot| slot.index as i32 == *chosen);
        let Some(slot) = slot.filter(|slot| slot.loaded) else {
            return Some(tr(
                "Each project material must be assigned to a loaded IFS slot before printing.",
            ));
        };
        if !fits(filament, slot) {
            return Some(tr(
                "Each project material must match the material loaded in the selected IFS slot.",
            ));
        }
    }
    None
}

/// What the person should know of a mapping that can be sent.
pub fn mapping_warnings(file: &[FileFilament], mapping: &[i32]) -> Vec<String> {
    let mut by_slot: BTreeMap<i32, Vec<String>> = BTreeMap::new();
    for filament in file.iter().filter(|filament| filament.used) {
        if let Some(slot) = mapping.get(filament.index).filter(|slot| **slot >= 0) {
            by_slot
                .entry(*slot)
                .or_default()
                .push(filament.number.to_string());
        }
    }
    (by_slot.iter().filter(|(_, filaments)| filaments.len() > 1))
        .map(|(slot, filaments)| {
            fill(
                &tr("Filaments %s all print from slot %s."),
                &[&filaments.join(", "), &(slot + 1)],
            )
        })
        .collect()
}

/// One filament of a print and the slot it comes from, as the printer is
/// told (`extendedInfo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Matched {
    /// The tool in the G-code, from 0.
    pub tool: usize,
    /// From 0; the printer counts from 1.
    pub slot: usize,
    pub material: String,
    pub tool_color: String,
    pub slot_color: String,
}

/// The mapping as it is sent.
pub fn matched(file: &[FileFilament], mapping: &[i32], slots: &[Toolhead]) -> Vec<Matched> {
    (file.iter().filter(|filament| filament.used))
        .filter_map(|filament| {
            let chosen = mapping.get(filament.index)?;
            let slot = slots.iter().find(|slot| slot.index as i32 == *chosen)?;
            Some(Matched {
                tool: filament.index,
                slot: slot.index,
                material: slot.filament_type.clone(),
                tool_color: Some(colour(&filament.color))
                    .filter(|colour| !colour.is_empty())
                    .unwrap_or_else(|| "#FFFFFF".into()),
                slot_color: slot.color.clone(),
            })
        })
        .collect()
}

pub fn matched_json(slots: &[Matched]) -> Value {
    (slots.iter())
        .map(|one| {
            json!({
                "toolId": one.tool,
                "slotId": one.slot + 1,
                "materialName": one.material,
                "toolMaterialColor": one.tool_color,
                "slotMaterialColor": one.slot_color,
            })
        })
        .collect()
}

// ---- the file's name ----

/// `<name>.gcode.3mf` (`sliced_3mf_name`): a Creator 5 tells a sliced plate
/// by the double ending, and its screen hangs on one called `.3mf` alone.
pub fn sliced_name(name: &str) -> String {
    const ENDING: &str = ".gcode.3mf";
    let name = name.trim();
    if name.is_empty() {
        return format!("print{ENDING}");
    }
    let cut = name.len().saturating_sub(ENDING.len());
    if cut > 0
        && name
            .get(cut..)
            .is_some_and(|end| end.eq_ignore_ascii_case(ENDING))
    {
        return name.to_owned();
    }
    // One ending off, and only one that is one: "Gear v1.5" keeps its "5",
    // which the reference takes for an ending.
    let lower = name.to_ascii_lowercase();
    let stem = ([".3mf", ".gcode", ".gco", ".g"].iter())
        .find(|ending| lower.len() > ending.len() && lower.ends_with(*ending))
        .map_or(name, |ending| &name[..name.len() - ending.len()]);
    format!("{stem}{ENDING}")
}

/// What a name cannot carry made `_` (`sanitize_filename`); spaces,
/// brackets and letters of any language stay.
pub fn clean_name(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    let clean: String = (name.chars())
        .map(|c| match c {
            c if c.is_control() => '_',
            '#' | '*' | ';' | '\\' | '/' | ':' | '"' | '<' | '>' | '|' | '?' | '=' => '_',
            c => c,
        })
        .collect();
    let stem = clean.split('.').next().unwrap_or_default();
    if stem.chars().all(|c| c == '_' || c == ' ') {
        let ending = clean.find('.').map_or("", |at| &clean[at..]);
        return format!("print{ending}");
    }
    clean
}

// ---- the host ----

/// Sending to a Flashforge printer.
pub struct Flashforge {
    pub local: Local,
}

impl Flashforge {
    pub fn new(connection: &Connection, timeouts: Timeouts) -> Result<Self, String> {
        Ok(Self {
            local: Local::new(connection, timeouts)?,
        })
    }
}

impl Flashforge {
    /// How a file on the printer would be started: the slot of each tool,
    /// and the lines that say so. A printer that tells what the file prints
    /// with gets each filament's own slot; of any other file each tool
    /// prints from the slot of its number.
    fn plan(
        &self,
        name: &str,
        options: &Options,
        detail: &Value,
    ) -> Result<(Vec<Matched>, String), String> {
        let chosen = [
            (options.leveling, "Leveling before print"),
            (options.timelapse, "Time-lapse"),
            (options.flow_calibrate, "Flow dynamic control"),
            (options.first_layer_inspection, "First layer inspection"),
        ];
        let chosen = (chosen.iter().filter(|(on, _)| *on)).map(|(_, label)| tr(label));
        let mut lines: Vec<String> = chosen.collect();
        let slots = slots(detail).filter(|_| name.to_lowercase().ends_with(".3mf"));
        let Some(slots) = slots else {
            return Ok((Vec::new(), lines.join("\n")));
        };
        let listed = self.local.files()?;
        let listed = listed.into_iter().find(|(file, _)| file.name == name);
        let (_, file) = listed.ok_or_else(|| tr(NO_FILE))?;
        let told = if file.is_empty() {
            lines.push(tr(
                "The printer does not say which filaments this file prints with: each tool prints from the slot of its number.",
            ));
            (slots.iter().filter(|slot| slot.loaded))
                .map(|slot| Matched {
                    tool: slot.index,
                    slot: slot.index,
                    material: slot.filament_type.clone(),
                    tool_color: slot.color.clone(),
                    slot_color: slot.color.clone(),
                })
                .collect()
        } else {
            let most = file.iter().map(|one| one.index + 1).max().unwrap_or(0);
            let all: Vec<FileFilament> = (0..most)
                .map(|index| {
                    let used = file.iter().find(|one| one.index == index).cloned();
                    used.unwrap_or(FileFilament {
                        index,
                        number: index + 1,
                        ..FileFilament::default()
                    })
                })
                .collect();
            let mapping = first_offer(&all, &slots, false);
            if let Some(problem) = mapping_problem(&all, &mapping, Some(&slots)) {
                return Err(problem);
            }
            lines.extend(mapping_warnings(&all, &mapping));
            matched(&all, &mapping, &slots)
        };
        for one in &told {
            lines.push(format!(
                "T{} → {}: {}",
                one.tool + 1,
                one.slot + 1,
                one.material
            ));
        }
        Ok((told, lines.join("\n")))
    }
}

impl Host for Flashforge {
    fn test(&self) -> Result<(), String> {
        self.local.detail().map(|_| ())
    }

    fn test_ok(&self) -> String {
        tr("Connected to Flashforge local API successfully.")
    }

    fn test_failed(&self, reason: &str) -> String {
        format!(
            "{}: {reason}",
            tr("Could not connect to Flashforge local API")
        )
    }

    fn upload(&self, upload: &Upload, progress: &Progress) -> Result<(), Failure> {
        let local = &self.local;
        // Asked first: a printer that refuses in the middle of a file closes
        // the connection, and why is lost.
        let before = local.detail()?;
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        if matches!(
            state_of(&text(&before, "status")),
            "printing" | "preparing" | "paused"
        ) {
            return Err(Failure::Error(tr(BUSY)));
        }
        let sliced = upload.data.starts_with(b"PK");
        let name = if sliced {
            sliced_name(&upload.name)
        } else {
            upload.name.clone()
        };
        let options = &upload.options;
        let start = upload.start;
        let told: &[Matched] = if start && options.station {
            &options.slots
        } else {
            &[]
        };
        let flag = |on: bool| if on { "true" } else { "false" }.to_owned();
        let headers = [
            ("serialNumber", local.serial.clone()),
            ("checkCode", local.code.clone()),
            ("fileSize", upload.data.len().to_string()),
            ("printNow", flag(start)),
            ("levelingBeforePrint", flag(start && options.leveling)),
            ("flowCalibration", flag(start && options.flow_calibrate)),
            (
                "firstLayerInspection",
                flag(start && options.first_layer_inspection),
            ),
            ("timeLapseVideo", flag(start && options.timelapse)),
            ("useMatlStation", flag(start && options.station)),
            ("gcodeToolCnt", told.len().to_string()),
            (
                "materialMappings",
                base64(matched_json(told).to_string().as_bytes()),
            ),
        ];
        let size = upload.data.len();
        let form = Form::new().file(
            "gcodeFile",
            &clean_name(&name),
            upload.data.clone(),
            0..size,
        );
        let answer = local.http.post_form_with(
            "uploadGcode",
            &form,
            progress,
            (0, size as u64),
            &headers,
        )?;
        if !answer.ok() {
            return Err(Failure::Error(format!("HTTP {}", answer.status)));
        }
        local.accepted(answer.body.as_bytes())?;
        progress.arrived.store(true, Ordering::Relaxed);
        if start {
            local.started(progress)?;
        }
        Ok(())
    }

    fn files(&self) -> Option<Result<Vec<Stored>, String>> {
        let files = self.local.files();
        Some(files.map(|all| all.into_iter().map(|(file, _)| file).collect()))
    }

    fn thumbnail(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
        Some(self.local.picture(path))
    }

    fn start_check(&self, name: &str, options: &Options) -> Result<StartCheck, String> {
        let detail = self.local.detail()?;
        let state = state_of(&text(&detail, "status"));
        let busy = !matches!(state, "idle" | "finished" | "cancelled" | "error");
        Ok(StartCheck {
            busy,
            state: match state {
                "preparing" => "printing",
                other => other,
            }
            .into(),
            current: text(&detail, "printFileName"),
            // What it would do is said of a printer that is free.
            advice: if busy {
                String::new()
            } else {
                self.plan(name, options, &detail)?.1
            },
        })
    }

    fn print_confirmed(&self, name: &str, options: &Options, shown: &str) -> Result<(), String> {
        let check = self.start_check(name, options)?;
        if check.busy {
            return Err(tr(BUSY));
        }
        let (told, advice) = self.plan(name, options, &self.local.detail()?)?;
        if advice != shown {
            return Err(tr(
                "What the slots hold changed since it was shown. Look at it again.",
            ));
        }
        self.local.ask(
            "printGcode",
            &json!({
                "fileName": name,
                "levelingBeforePrint": options.leveling,
                "flowCalibration": options.flow_calibrate,
                "firstLayerInspection": options.first_layer_inspection,
                "timeLapseVideo": options.timelapse,
                "useMatlStation": !told.is_empty(),
                "gcodeToolCnt": told.len(),
                "materialMappings": matched_json(&told),
            }),
            ANSWER_LIMIT,
        )?;
        match self.local.started(&Progress::default()) {
            Ok(()) => Ok(()),
            Err(Failure::Error(why)) => Err(why),
            Err(Failure::Cancelled) => Err(tr(NOT_STARTED)),
        }
    }

    fn toolheads(&self) -> Option<Result<Vec<Toolhead>, String>> {
        match self.local.detail() {
            Ok(detail) => slots(&detail).map(Ok),
            Err(error) => Some(Err(error)),
        }
    }

    fn status(&self) -> Option<Result<Status, String>> {
        Some(self.local.detail().map(|detail| {
            let state = match state_of(&text(&detail, "status")) {
                "idle" => "standby",
                "finished" => "complete",
                // Busy with something: no print goes over it.
                "preparing" | "busy" => "printing",
                other => other,
            };
            Status {
                state: state.into(),
                filename: text(&detail, "printFileName"),
                ..Status::default()
            }
        }))
    }
}

// ---- the search ----

/// A printer that answered the search.
#[derive(Clone, Debug, PartialEq)]
pub struct Nearby {
    pub name: String,
    pub serial: String,
    pub address: String,
    /// What it is by its product number, or empty.
    pub model: &'static str,
}

/// The port on this computer a search asks instead of the network, for a
/// test copy of the app beside a pretend printer.
const SEARCH_OVERRIDE: &str = "EDGE_FLASHFORGE_SEARCH_PORT";

/// Where a search asks: the network, but never in a test build, and in an
/// agent's test copy only this computer.
pub fn place() -> Place {
    if crate::MOCKED {
        return Place::Nowhere;
    }
    match std::env::var(SEARCH_OVERRIDE) {
        Err(_) => Place::Network,
        Ok(port) => port.parse().map_or(Place::Nowhere, Place::Here),
    }
}

/// How often a search asks, three times at most.
pub const SEARCH_EVERY: Duration = Duration::from_secs(3);

/// The question as the reference sends it; the printer does not read it.
const QUESTION: [u8; 20] = [
    0x77, 0x77, 0x77, 0x2e, 0x75, 0x73, 0x72, 0x22, 0x65, 0x36, 0xc0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// The model of a product number.
pub fn model_of(pid: u16) -> &'static str {
    match pid {
        35 => "Flashforge Adventurer 5M",
        36 => "Flashforge Adventurer 5M Pro",
        38 => "Flashforge AD5X",
        40 => "Flashforge Creator 5",
        41 => "Flashforge Creator 5 Pro",
        _ => "",
    }
}

/// An answer to the search (`parse_discovery_response`).
fn read_nearby(answer: &[u8], from: IpAddr) -> Option<Nearby> {
    if answer.len() < 0xC4 {
        return None;
    }
    let near = match from {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(_) => false,
    };
    if !near {
        return None;
    }
    let word = |from: usize| {
        let bytes = &answer[from..answer.len().min(from + 128)];
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        plain(&String::from_utf8_lossy(&bytes[..end]), 64)
    };
    let found = Nearby {
        name: word(0),
        serial: word(0x92),
        address: from.to_string(),
        model: model_of(u16::from_be_bytes([answer[0x88], answer[0x89]])),
    };
    (!found.name.is_empty() || !found.serial.is_empty()).then_some(found)
}

/// Looks for Flashforge printers once, because the person asked
/// (`Flashforge::discover_printers`): the question goes out every `every`,
/// at most three times, and the search ends half that time after the last
/// printer answered.
pub fn search(place: Place, every: Duration) -> Result<Vec<Nearby>, String> {
    let failed = |error: std::io::Error| {
        fill(
            &tr("The network could not be searched (%s)."),
            &[&error.kind()],
        )
    };
    let (own, to): (SocketAddr, Vec<SocketAddr>) = match place {
        Place::Nowhere => return Err(crate::test_mode::refusal("LAN discovery (FlashForge)")),
        Place::Here(port) => (
            (Ipv4Addr::LOCALHOST, 0).into(),
            vec![(Ipv4Addr::LOCALHOST, port).into()],
        ),
        Place::Network => {
            if crate::test_mode::refuse("LAN discovery (FlashForge)") {
                return Err(crate::test_mode::refusal("LAN discovery (FlashForge)"));
            }
            let mut to = vec![Ipv4Addr::BROADCAST];
            to.extend(own_network());
            (
                (Ipv4Addr::UNSPECIFIED, SEARCH_LISTEN).into(),
                to.into_iter().map(|ip| (ip, SEARCH_PORT).into()).collect(),
            )
        }
    };
    // Another program may have the port: the printers answer to any.
    let socket = UdpSocket::bind(own)
        .or_else(|_| UdpSocket::bind((own.ip(), 0)))
        .map_err(failed)?;
    socket.set_broadcast(true).map_err(failed)?;
    socket
        .set_read_timeout(Some(Duration::from_millis(50).min(every)))
        .map_err(failed)?;
    let mut found: BTreeMap<String, Nearby> = BTreeMap::new();
    let mut heard = Instant::now();
    let mut buffer = [0u8; 1024];
    for _ in 0..3 {
        let asked = Instant::now();
        let sent = to.iter().map(|to| socket.send_to(&QUESTION, to));
        let sent: Vec<_> = sent.collect();
        if sent.iter().all(Result::is_err)
            && let Some(Err(error)) = sent.into_iter().next()
        {
            return Err(failed(error));
        }
        while asked.elapsed() < every && found.len() < 64 {
            if !found.is_empty() && heard.elapsed() >= every / 2 {
                break;
            }
            // A time-out, or a port that refused the question.
            let Ok((length, from)) = socket.recv_from(&mut buffer) else {
                continue;
            };
            if let Some(printer) = read_nearby(&buffer[..length], from.ip()) {
                found.insert(printer.address.clone(), printer);
                heard = Instant::now();
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    let mut found: Vec<Nearby> = found.into_values().collect();
    found.sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));
    Ok(found)
}

/// The broadcast address of the network this computer is on, taken for one
/// of 256 addresses as the reference takes it. Nothing is sent: a UDP socket
/// that is connected only learns which way it would go.
fn own_network() -> Option<Ipv4Addr> {
    if crate::test_mode::enabled() {
        return None;
    }
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => {
            let [a, b, c, _] = ip.octets();
            Some(Ipv4Addr::new(a, b, c, 255))
        }
        _ => None,
    }
}
