//! A Creality printer of the K series over its own interface
//! (`Utils/CrealityPrint.cpp`, `CrealityPrintModel.hpp`): HTTP for "Test"
//! (`/info`) and the file (`/upload/<name>`), a WebSocket on port 9999 for
//! the start, what the filament boxes (CFS) hold, a K3's four nozzles and
//! its list of files; and the search for printers on the network, only when
//! the person asks for it ([`search`]).
//!
//! What the printer says of its state (`state`, `printFileName`,
//! `withSelfTest`, `err`), and its heartbeat, is from the notes at
//! <https://github.com/DaviBe92/k2-websocket-re> and
//! <https://github.com/3dg1luk43/ha_creality_ws> (facts alone), which are of
//! the K1 and K2 families: nobody has shown them for a K3.
//!
//! Where it differs from the reference, on purpose:
//!
//! - a K3 starts only a file that its own list names, at the path it is
//!   listed with. The reference starts the folder of some other file with
//!   the name put after it when the time is up;
//! - a command that was sent proves nothing, so the printer is asked until
//!   it says that it is at work;
//! - a printer whose model nobody knows is uploaded to, not started: the
//!   reference takes the K2's folder for it;
//! - every filament has a slot or none has. The reference sends a list with
//!   holes, and starts the whole plate from the spool holder as soon as one
//!   filament is put on it;
//! - two filaments are offered two slots where there are two as good.

use std::{
    collections::BTreeMap,
    net::{TcpStream, ToSocketAddrs},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

use super::{
    Address, Connection, Failure, Form, Host, Http, Options, Progress, StartCheck, Status, Stored,
    TIMED_OUT, Timeouts, Toolhead, UNPARSABLE, Upload, flashforge, io_said,
    snapmaker::FileFilament,
};
use crate::words::{fill, tr};

pub const SOCKET_PORT: u16 = 9999;
/// The most a message may be, and the list of files, which names every one
/// on the printer.
const MESSAGE_LIMIT: usize = 1 << 20;
const LIST_LIMIT: usize = 16 << 20;
const INFO_LIMIT: usize = 512 << 10;

/// The tests' port for the WebSocket of every `Creality` made while it is
/// not 0; a test that sets it holds `TEST_LOCK`.
#[cfg(any(test, feature = "mock"))]
pub static TEST_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
#[cfg(any(test, feature = "mock"))]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const NOT_CREALITY: &str = "Something answers at this address, but not as a Creality printer does.";
const BUSY: &str = "The printer is busy. Wait until it is done, or finish what is open on its screen, then try again.";
const TOO_LONG: &str = "The printer's answer is longer than it can be.";
const NOT_LISTED: &str = "The file was uploaded, but the printer's list of files does not name it, so the print was not started. Start it from the printer's screen.";
const NO_FOLDER: &str = "The file was uploaded, but the printer did not say where it is stored, so the print was not started. Start it from the printer's screen.";
const NOT_SENT: &str = "The file was uploaded, but the print could not be started (%1%). Start it from the printer's screen.";
const NOT_STARTED: &str = "The file is on the printer, but the printer does not say that it started it. Look at its screen before you send it again.";
/// Before a file on the printer is started.
const SLOTLESS: &str = "The printer is not told which CFS slots to use. To choose them, send the plate again, or start the file on the printer's screen.";
const NO_PATH: &str = "The printer's list of files does not say where this file is. Start it from the printer's screen.";
const STOPPED: &str = "The file is on the printer, but the printer stopped with an error (%s).";

// ---- the models ----

/// What `/info` calls each model that can have a CFS, and its name
/// (`cfs_capable_models`).
const MODELS: [(&str, &str); 9] = [
    ("F008", "K2 Plus"),
    ("F012", "K2 Pro"),
    ("F021", "K2"),
    ("F022", "SPARKX i7"),
    ("F039", "K3"),
    ("K1", "K1"),
    ("K1 SE", "K1 SE"),
    ("K1C", "K1C"),
    ("K1_CFS-C", "K1_CFS-C"),
];

fn bare(model: &str) -> &str {
    let model = model.trim();
    model.strip_prefix("Creality ").unwrap_or(model).trim()
}

/// The name of a model, from what `/info` says or from a printer preset's
/// `printer_model`; empty for one nobody knows.
pub fn model_name(model: &str) -> &'static str {
    let model = bare(model);
    (MODELS.iter())
        .find(|(code, name)| *code == model || *name == model)
        .map_or("", |(_, name)| name)
}

/// The printer's own word where that is known, else the preset's
/// (`resolve_model`).
fn resolved(info: &str, preset: &str) -> String {
    [info, preset]
        .iter()
        .map(|model| model_name(model))
        .find(|name| !name.is_empty())
        .unwrap_or(bare(preset))
        .to_owned()
}

fn is_k3(model: &str) -> bool {
    model == "K3"
}

/// Whether the one command for a nozzle's heat can only mean its one nozzle:
/// a model that is known and is no K3.
pub fn one_nozzle(model: &str) -> bool {
    !is_k3(model) && (is_k1(model) || !model_name(model).is_empty())
}

/// K1, K1C, K1 SE, and K1 Max, which is not in the table
/// (`looks_like_k1_family`).
fn is_k1(model: &str) -> bool {
    model.starts_with("K1")
}

/// Where a model keeps its files (`gcode_root`): none for a K3, which says
/// so itself, and for a model nobody knows.
fn folder(model: &str) -> Option<&'static str> {
    match model {
        model if is_k3(model) => None,
        model if is_k1(model) => Some("/usr/data/printer_data/gcodes"),
        model if !model_name(model).is_empty() => Some("/mnt/UDISK/printer_data/gcodes"),
        _ => None,
    }
}

/// Whether the printer of a preset may have a CFS, so that the sidebar
/// offers to read it (`preset_model_may_have_cfs`).
pub fn may_have_cfs(printer_model: &str) -> bool {
    let model = bare(printer_model);
    let family = model.split([' ', '_']).next().unwrap_or_default();
    !model_name(model).is_empty()
        || (model != printer_model.trim()
            && ["K1", "K1C", "K1SE", "K2", "K3", "SPARKX"].contains(&family))
}

/// The name a file gets on the printer (`safe_filename`), without what its
/// list of files uses between two of them.
pub fn clean_name(name: &str) -> String {
    flashforge::clean_name(name).replace(' ', "_")
}

/// Every byte but letters, digits and `-._~` as `%XX`.
fn encoded(name: &str) -> String {
    (name.bytes())
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

// ---- reading what it says ----

/// A whole number, also as text, within `most`.
fn whole(of: &Value, key: &str, most: i64) -> Option<i64> {
    let number = flashforge::number(of.get(key)?)?.trunc();
    (number >= 0.0 && number <= most as f64).then_some(number as i64)
}

fn text(of: &Value, key: &str) -> String {
    let text = of.get(key).and_then(Value::as_str).unwrap_or_default();
    let text: String = (text.chars().filter(|c| !c.is_control()))
        .take(80)
        .collect();
    text.trim().to_owned()
}

/// The name of the file it is on or was on last, without its folder.
pub fn file_of(message: &Value) -> String {
    let path = message.get("printFileName").and_then(Value::as_str);
    let name = path.unwrap_or_default().rsplit('/').next();
    (name.unwrap_or_default().chars())
        .filter(|c| !c.is_control())
        .take(400)
        .collect()
}

/// A field of a message: in itself, its `result` or its `data`.
fn part<'a>(message: &'a Value, key: &str) -> Option<&'a Value> {
    (message.get(key))
        .or_else(|| message.get("result")?.get(key))
        .or_else(|| message.get("data")?.get(key))
}

/// `#RRGGBB` in capitals, or empty: some firmware writes `#0RRGGBB`, and
/// some `#RRGGBBAA` (`colour_hex`).
pub fn colour(text: &str) -> String {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    let hex = match hex.len() {
        7 => hex.strip_prefix('0').unwrap_or(hex),
        _ => hex,
    };
    flashforge::colour(hex)
}

/// What a CFS is called (`cfs_variant_name`).
fn variant_name(code: &str) -> String {
    match code {
        "" | "MF003" => "CFS",
        "MF050" => "CFS-C",
        "MF040" => "CFS Lite",
        "MF046" => "CFS Mini",
        "MF049" => "CFS Nano",
        "MF042" => "CFS Pro",
        "MF051" => "CFS Nano2",
        code => code,
    }
    .to_owned()
}

/// A place a filament is fed from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slot {
    /// What it holds; `index` is its place in [`Feed::slots`], `nozzle` the
    /// size of the one it feeds, 0 where that is not known.
    pub head: Toolhead,
    /// "CFS Nano 1A", "External", "Nozzle 1".
    pub name: String,
    pub box_id: i64,
    pub material: i64,
    /// The spool holder beside a CFS.
    pub external: bool,
}

/// One of a K3's nozzles, in the order of the tools.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nozzle {
    /// In mm; 0 for none fitted, none where the printer does not say.
    pub diameter: Option<f64>,
    /// What is in it, or empty.
    pub kind: String,
}

/// What feeds the printer (`status_from_cfs`, `status_from_k3`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    /// The printer's model, by its own word where it gives one.
    pub model: String,
    pub k3: bool,
    /// It has a CFS, whose slots these are.
    pub cfs: bool,
    /// A K3 without one: its four spool holders, each on its own nozzle.
    pub holders: bool,
    /// How many boxes it has, and what the first is called ("CFS Nano").
    pub boxes: usize,
    pub variant: String,
    pub slots: Vec<Slot>,
    pub nozzles: Vec<Nozzle>,
    /// "printing", "paused", ... or empty.
    pub state: &'static str,
}

impl Feed {
    /// A CFS with something in it.
    pub fn loaded(&self) -> bool {
        self.cfs && self.slots.iter().any(|slot| slot.head.loaded)
    }

    fn sizes_known(&self) -> bool {
        (self.nozzles.iter()).any(|nozzle| nozzle.diameter.is_some_and(|size| size > 0.0))
    }
}

fn holds(material: &Value) -> Toolhead {
    let (vendor, kind) = (text(material, "vendor"), text(material, "type"));
    Toolhead {
        loaded: whole(material, "state", 16).unwrap_or(0) != 0
            && !(vendor.is_empty() && kind.is_empty()),
        filament_type: kind,
        sub_type: text(material, "name"),
        vendor,
        color: colour(&text(material, "color")),
        ..Toolhead::default()
    }
}

fn boxes_in(message: &Value) -> Option<&Vec<Value>> {
    part(message, "boxsInfo")?.get("materialBoxs")?.as_array()
}

/// The slots of the CFS boxes, each of four, and for a printer that is no
/// K3 its spool holder (`parse_cfs_response`).
fn cfs_slots(message: &Value, k3: bool) -> (Vec<Slot>, String, usize) {
    let (mut slots, mut first, mut count) = (Vec::new(), String::new(), 0);
    let boxes = boxes_in(message).map(Vec::as_slice).unwrap_or_default();
    for one in boxes.iter().filter(|one| one.is_object()).take(8) {
        if whole(one, "state", 16) != Some(1) {
            continue;
        }
        let materials = (one["materials"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let box_id = whole(one, "id", 64).unwrap_or(0);
        match whole(one, "type", 16).unwrap_or(0) {
            1 if !k3 => slots.push(Slot {
                head: materials.first().map(holds).unwrap_or_default(),
                name: "External".into(),
                box_id,
                external: true,
                ..Slot::default()
            }),
            0 => {
                let named = ["model", "cfsType", "typeName", "materialBoxName"];
                let variant = (named.iter().take(if k3 { 4 } else { 3 }))
                    .map(|key| text(one, key))
                    .find(|name| !name.is_empty());
                let variant = variant_name(&variant.unwrap_or_default());
                count += 1;
                if first.is_empty() {
                    first.clone_from(&variant);
                }
                for (material, letter) in (0..4).zip('A'..) {
                    let own = |one: &&Value| whole(one, "id", 3) == Some(material);
                    slots.push(Slot {
                        head: materials.iter().find(own).map(holds).unwrap_or_default(),
                        name: format!("{variant} {box_id}{letter}"),
                        box_id,
                        material,
                        external: false,
                    });
                }
            }
            _ => {}
        }
    }
    (slots, first, count)
}

/// The four spool holders of a K3 without a CFS: only where every box it
/// lists is one and one of them is in use (`parse_k3_holder_response`).
fn holder_slots(message: &Value) -> Vec<Slot> {
    let boxes = boxes_in(message).map(Vec::as_slice).unwrap_or_default();
    let boxes: Vec<&Value> = (boxes.iter().filter(|one| one.is_object()))
        .take(8)
        .collect();
    let active = |one: &&&Value| whole(one, "state", 16) == Some(1);
    if (boxes.iter()).any(|one| whole(one, "type", 16) != Some(1))
        || !boxes.iter().any(|one| active(&one))
    {
        return Vec::new();
    }
    let mut heads = Vec::new();
    for one in &boxes {
        let materials = (one["materials"].as_array().filter(|_| active(&one)))
            .map(Vec::as_slice)
            .unwrap_or_default();
        // One that is not in use keeps its place, so that those after it
        // stay on their own nozzles.
        if materials.is_empty() {
            heads.push(Toolhead::default());
        }
        heads.extend(materials.iter().filter(|one| one.is_object()).map(holds));
    }
    heads.resize(4, Toolhead::default());
    (heads.into_iter().zip(1..))
        .map(|(head, number)| Slot {
            head,
            name: format!("Nozzle {number}"),
            ..Slot::default()
        })
        .collect()
}

/// A K3's nozzles by their ids, with their sizes (`parse_k3_nozzle_sizes`):
/// nothing where two have one id.
fn nozzle_sizes(message: &Value) -> Vec<(i64, Option<f64>)> {
    let list = part(message, "nozzleList").and_then(|list| list.get("nozzles")?.as_array());
    let mut out: Vec<(i64, Option<f64>)> = Vec::new();
    for one in list.into_iter().flatten().take(8) {
        let id = whole(one, "id", 64).unwrap_or(-1);
        if id >= 0 && out.iter().any(|(other, _)| *other == id) {
            return Vec::new();
        }
        let size = one.get("diameter").and_then(flashforge::number);
        // Anything else is a unit or a field nobody knows.
        out.push((
            id,
            size.filter(|size| *size == 0.0 || (0.05..=2.0).contains(size)),
        ));
    }
    out
}

/// The size of the nozzle each box slot feeds, where it is one alone
/// (`k3_slot_nozzle_sizes`).
fn fed_sizes(message: &Value, sizes: &[(i64, Option<f64>)]) -> BTreeMap<(i64, i64), f64> {
    let mut out: BTreeMap<(i64, i64), Option<f64>> = BTreeMap::new();
    let routes = part(message, "nozzleFilament").and_then(Value::as_array);
    for route in routes.into_iter().flatten().take(64) {
        let Some(id) = whole(route, "id", 64) else {
            continue;
        };
        let size = (sizes.iter().find(|(other, _)| *other == id)).and_then(|(_, size)| *size);
        for source in route["sources"].as_array().into_iter().flatten().take(64) {
            let at = (whole(source, "boxId", 64), whole(source, "slotId", 64));
            let (Some(one), Some(slot)) = at else {
                continue;
            };
            let found = out.entry((one, slot)).or_insert(size);
            if other_size(found.unwrap_or(0.0), size.unwrap_or(0.0)) || size.is_none() {
                *found = None;
            }
        }
    }
    (out.into_iter())
        .filter_map(|(at, size)| Some((at, size.filter(|size| *size > 0.0)?)))
        .collect()
}

/// What a message, or several put together, says of what feeds the printer.
pub fn feed_in(message: &Value, model: &str) -> Feed {
    let k3 = is_k3(model);
    let (slots, variant, count) = cfs_slots(message, k3);
    let cfs = count > 0;
    let mut feed = Feed {
        model: model.to_owned(),
        k3,
        cfs,
        boxes: count,
        variant,
        slots: if cfs { slots } else { Vec::new() },
        state: state_of(message),
        ..Feed::default()
    };
    if k3 && !cfs {
        feed.slots = holder_slots(message);
        feed.holders = !feed.slots.is_empty();
    }
    for (index, slot) in feed.slots.iter_mut().enumerate() {
        slot.head.index = index;
    }
    if !k3 {
        return feed;
    }
    let sizes = nozzle_sizes(message);
    for slot in feed.slots.iter_mut().filter(|_| cfs) {
        let fed = fed_sizes(message, &sizes);
        let size = fed.get(&(slot.box_id, slot.material));
        slot.head.nozzle = size.copied().unwrap_or(0.0);
    }
    let states = part(message, "nozzleState").and_then(|state| state.get("nozzles")?.as_array());
    let states: Vec<&Value> = (states.into_iter().flatten().take(8))
        .filter(|one| whole(one, "id", 16).is_some_and(|id| id > 0))
        .collect();
    for at in 0..sizes.len().max(states.len()) {
        // By their ids; the place in the list only where those do not say.
        let own = sizes
            .get(at)
            .and_then(|(id, _)| (states.iter()).find(|state| whole(state, "id", 16) == Some(*id)));
        let source = own.or(states.get(at)).map(|state| &state["filamentSource"]);
        let from = source.and_then(|source| {
            let (one, slot) = (whole(source, "boxId", 64)?, whole(source, "slotId", 16)?);
            (feed.slots.iter().filter(|_| cfs))
                .find(|own| (own.box_id, own.material) == (one, slot) && own.head.loaded)
        });
        feed.nozzles.push(Nozzle {
            diameter: sizes.get(at).and_then(|(_, size)| *size),
            kind: from.map_or(String::new(), |slot| slot.head.filament_type.clone()),
        });
    }
    feed
}

/// What the printer says it is doing, in `hosts::Status`' words; empty where
/// it does not say.
pub fn state_of(message: &Value) -> &'static str {
    let Some(state) = whole(message, "state", 1000) else {
        return "";
    };
    let file = !file_of(message).is_empty();
    let percent = ["printProgress", "dProgress"]
        .iter()
        .find_map(|key| flashforge::number(message.get(key)?));
    let left = message.get("printLeftTime").and_then(flashforge::number);
    let ends = matches!(state, 1 | 5) && left.is_some_and(|left| left > 0.0);
    match state {
        _ if whole(message, "withSelfTest", 99).is_some_and(|test| test > 0) => "preparing",
        _ if !file => "standby",
        _ if percent.is_some_and(|percent| percent >= 100.0) && !ends => "complete",
        1 => "printing",
        5 => "paused",
        4 => "cancelled",
        0 | 7 | 9 => "preparing",
        _ => "standby",
    }
}

/// Whether its axes are finding their ends (`deviceState` 7).
pub fn homing(message: &Value) -> bool {
    whole(message, "deviceState", 1000) == Some(7)
}

/// The number of the error it shows, or none.
pub fn error_of(message: &Value) -> Option<i64> {
    let error = message.get("err")?;
    let code = flashforge::number(error.get("errcode").unwrap_or(error))?;
    (code != 0.0).then_some(code as i64)
}

// ---- which slot feeds what ----

fn other_size(one: f64, other: f64) -> bool {
    one > 0.0 && other > 0.0 && (one - other).abs() > 0.01
}

/// How well a slot fits a filament, the less the better: the order of
/// `auto_match_index`, then how far the colours are apart.
fn rank(filament: &FileFilament, slot: &Slot) -> Option<(u32, i64)> {
    let head = &slot.head;
    if !head.loaded || other_size(head.nozzle, filament.nozzle) {
        return None;
    }
    let (wanted, has) = (&filament.filament_type, &head.filament_type);
    let same = !wanted.is_empty() && wanted.eq_ignore_ascii_case(has);
    let conflict = !wanted.is_empty() && !has.is_empty() && !same;
    let coloured = !colour(&filament.color).is_empty() && !head.color.is_empty();
    let rank = match (same, coloured, slot.external) {
        (true, true, false) => 0,
        (true, false, false) => 1,
        (true, true, true) => 2,
        (true, false, true) => 3,
        (false, true, _) if !conflict => 4,
        _ => return None,
    };
    let apart = match coloured {
        true => flashforge::apart(&colour(&filament.color), &head.color),
        false => i64::MAX,
    };
    Some((rank, apart))
}

/// The slots first offered, by the filament's index in the file, -1 where
/// none fits. Each filament has the best for it; where two have the same,
/// the one less near to it takes another as good in kind, if there is one.
pub fn first_offer(file: &[FileFilament], feed: &Feed) -> Vec<i32> {
    let mut mapping = vec![-1; file.len()];
    if feed.holders {
        // Nothing is told to the printer: tool and holder have one number.
        for (at, slot) in mapping.iter_mut().enumerate().take(feed.slots.len()) {
            *slot = at as i32;
        }
        return mapping;
    }
    let mut pairs = Vec::new();
    for (at, filament) in file.iter().enumerate().filter(|(_, one)| one.used) {
        let ranked: Vec<_> = (feed.slots.iter())
            .filter_map(|slot| Some((rank(filament, slot)?, slot.head.index)))
            .collect();
        let Some(((best, _), slot)) = ranked.iter().min().copied() else {
            continue;
        };
        mapping[at] = slot as i32;
        pairs.extend(
            (ranked.into_iter().filter(|((rank, _), _)| *rank == best))
                .map(|(rank, slot)| (rank, at, slot)),
        );
    }
    pairs.sort_unstable();
    let (mut given, mut taken) = (Vec::new(), Vec::new());
    for (_, at, slot) in pairs {
        if !given.contains(&at) && !taken.contains(&slot) {
            mapping[at] = slot as i32;
            given.push(at);
            taken.push(slot);
        }
    }
    mapping
}

/// What is said before a plate is started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Why it cannot be: the file can still be uploaded.
    pub problems: Vec<String>,
    /// What is asked first.
    pub questions: Vec<String>,
    pub warnings: Vec<String>,
}

/// What is wrong with starting `file` with these slots, going by what the
/// printer said for certain alone (`k3_send_problems`). `station`: whether
/// it prints from the CFS.
pub fn findings(file: &[FileFilament], mapping: &[i32], feed: &Feed, station: bool) -> Findings {
    let mut out = Findings::default();
    let used: Vec<&FileFilament> = file.iter().filter(|one| one.used).collect();
    let mapped = station && feed.cfs;
    if mapped && !feed.loaded() {
        (out.questions).push(tr("The printer reports no loaded CFS slot."));
    }
    let slot_of = |one: &FileFilament| {
        let slot = usize::try_from(*mapping.get(one.index)?).ok()?;
        feed.slots.get(slot).filter(|_| mapped)
    };
    let all_sizes = feed.nozzles.len() >= 4
        && (feed.nozzles.iter()).all(|one| one.diameter.is_some_and(|size| size > 0.0));
    let mut by_slot: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for one in &used {
        let (number, slot) = (one.number, slot_of(one));
        if let Some(slot) = slot {
            let same = by_slot.entry(slot.head.index).or_default();
            same.push(number.to_string());
            let (wanted, has) = (&one.filament_type, &slot.head.filament_type);
            if !slot.head.loaded {
                out.questions.push(fill(
                    &tr("The printer reports the CFS slot of filament %1% as empty."),
                    &[&number],
                ));
            } else if !wanted.is_empty() && !has.is_empty() && !wanted.eq_ignore_ascii_case(has) {
                out.warnings.push(fill(
                    &tr("Filament %1% is %2%, and its slot holds %3%."),
                    &[&number, wanted, has],
                ));
            }
        } else if mapped && feed.loaded() {
            (out.problems).push(fill(&tr("Filament %1% has no CFS slot."), &[&number]));
        }
        if one.nozzle <= 0.0 || !feed.sizes_known() {
            continue;
        }
        let fits = (feed.nozzles.iter().filter_map(|nozzle| nozzle.diameter))
            .any(|size| size > 0.0 && !other_size(size, one.nozzle));
        let own = (feed.nozzles.get(one.index)).and_then(|nozzle| nozzle.diameter);
        if !fits {
            let said = fill(
                &tr(
                    "Filament %1% was sliced for a %2% mm nozzle, and the printer reports no nozzle of that size.",
                ),
                &[&number, &one.nozzle],
            );
            match all_sizes {
                true => out.problems.push(said),
                false => out.questions.push(said),
            }
        } else if let Some(slot) = slot.filter(|slot| other_size(slot.head.nozzle, one.nozzle)) {
            out.problems.push(fill(
                &tr(
                    "Filament %1% was sliced for a %2% mm nozzle, but its CFS slot feeds a %3% mm nozzle.",
                ),
                &[&number, &one.nozzle, &slot.head.nozzle],
            ));
        } else if let Some(size) = own.filter(|size| feed.holders && other_size(*size, one.nozzle))
        {
            out.questions.push(fill(
                &tr(
                    "Filament %1% was sliced for a %2% mm nozzle, but the printer reports a %3% mm nozzle at position %4%.",
                ),
                &[&number, &one.nozzle, &size, &(one.index + 1)],
            ));
        }
    }
    if used.len() > 1 && (used.iter()).any(|one| slot_of(one).is_some_and(|slot| slot.external)) {
        out.problems.push(tr(
            "The external spool feeds the whole print or nothing of it: give each filament a slot of the CFS.",
        ));
    }
    for (slot, filaments) in by_slot.iter().filter(|(_, all)| all.len() > 1) {
        out.warnings.push(fill(
            &tr("Filaments %s all print from slot %s."),
            &[&filaments.join(", "), &feed.slots[*slot].name],
        ));
    }
    out
}

/// A K3's nozzles in words (`k3_nozzle_note`).
pub fn nozzle_note(feed: &Feed) -> String {
    if !feed.k3 {
        return String::new();
    }
    let mut lines = Vec::new();
    let said: Vec<String> = (feed.nozzles.iter().zip(1..))
        .filter_map(|(nozzle, number)| {
            let size = match nozzle.diameter {
                Some(0.0) => tr("none fitted"),
                Some(size) => fill(&tr("%1% mm"), &[&size]),
                None => String::new(),
            };
            let what = [size, nozzle.kind.clone()];
            let what: Vec<&str> = (what.iter().map(String::as_str))
                .filter(|part| !part.is_empty())
                .collect();
            (!what.is_empty()).then(|| fill(&tr("Nozzle %1%: %2%"), &[&number, &what.join(", ")]))
        })
        .collect();
    if !said.is_empty() {
        lines.push(said.join("; "));
    }
    if !feed.sizes_known() {
        lines.push(tr("The printer did not report its nozzle sizes, so they are not checked against the sliced ones."));
    }
    lines.join("\n")
}

/// A filament and the slot it prints from, as the printer is told
/// (`color_match_item_from_value`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Matched {
    /// The tool in the G-code, from 0.
    pub tool: usize,
    pub kind: String,
    pub color: String,
    pub box_id: i64,
    pub material: i64,
}

/// What a Creality printer is told with a start: none of `slots` for a start
/// as sliced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    /// "Calibrate before printing".
    pub self_test: bool,
    pub slots: Vec<Matched>,
}

/// The mapping as it is sent: nothing of one onto the spool holder, which a
/// plain start prints from.
pub fn matched(file: &[FileFilament], mapping: &[i32], feed: &Feed) -> Vec<Matched> {
    let mut out = Vec::new();
    for one in file.iter().filter(|one| one.used && one.index < 64) {
        let slot = (mapping.get(one.index)).and_then(|slot| usize::try_from(*slot).ok());
        let Some(slot) = slot.and_then(|slot| feed.slots.get(slot)) else {
            continue;
        };
        if slot.external || !feed.cfs {
            return Vec::new();
        }
        out.push(Matched {
            tool: one.index,
            kind: one.filament_type.clone(),
            color: match one.color.is_empty() {
                true => slot.head.color.clone(),
                false => one.color.clone(),
            },
            box_id: slot.box_id,
            material: slot.material,
        });
    }
    out
}

/// The messages that start the file at `path` (`start_print_commands`).
pub fn start_commands(path: &str, start: &Start) -> Vec<Value> {
    let set = |params: Value| json!({ "method": "set", "params": params });
    let test = i32::from(start.self_test);
    if start.slots.is_empty() {
        return vec![set(json!({
            "opGcodeFile": format!("printprt:{path}"), "enableSelfTest": test,
        }))];
    }
    let list: Vec<Value> = (start.slots.iter())
        .map(|one| {
            // "T1A" to "T16D" (`color_match_id`).
            let letter = char::from(b'A' + (one.tool % 4) as u8);
            json!({
                "id": format!("T{}{letter}", one.tool / 4 + 1),
                "type": one.kind, "color": one.color,
                "boxId": one.box_id, "materialId": one.material,
            })
        })
        .collect();
    vec![
        set(json!({ "colorMatch": { "path": path, "list": list } })),
        set(json!({ "multiColorPrint": { "gcode": path, "enableSelfTest": test } })),
    ]
}

// ---- the list of files ----

/// A path the printer named that can be given back to it.
fn usable(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let odd = |part: &str| part == ".." || part == ".";
    (path.starts_with('/')
        && path.len() <= 1024
        && !path.chars().any(char::is_control)
        && !path.split('/').any(odd))
    .then_some(path)
}

fn is_newer(message: &Value) -> bool {
    part(message, "retGcodeFileInfo2").is_some_and(Value::is_array)
}

/// The files a list names, each name once, in either form; without a path
/// that can be used one is shown and not started.
pub fn files_in(message: &Value) -> Vec<Stored> {
    let mut all: Vec<Stored> = Vec::new();
    let mut add = |name: &str, folder: Option<&str>, size: Option<f64>| {
        let odd = name.is_empty() || name.len() > 400 || name.chars().any(char::is_control);
        if odd || all.len() >= 2000 {
            return;
        }
        let gcode = (name.to_ascii_lowercase().rsplit_once('.'))
            .is_some_and(|(_, ending)| matches!(ending, "gcode" | "g" | "gco"));
        all.push(Stored {
            name: name.to_owned(),
            size: size.filter(|size| *size > 0.0).map(|size| size as u64),
            printable: gcode && folder.and_then(usable).is_some(),
            ..Stored::default()
        });
    };
    if let Some(newer) = part(message, "retGcodeFileInfo2").and_then(Value::as_array) {
        for one in newer {
            let size = one.get("file_size").and_then(flashforge::number);
            add(
                one["name"].as_str().unwrap_or_default(),
                one["path"].as_str(),
                size,
            );
        }
    } else if let Some(older) =
        part(message, "retGcodeFileInfo").and_then(|older| older.get("fileInfo")?.as_str())
    {
        for one in older.split(';') {
            let mut parts = one.split(':');
            if let (Some(folder), Some(name)) = (parts.next(), parts.next()) {
                let size = parts.next().and_then(|size| size.trim().parse().ok());
                add(name, Some(folder), size);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    all.retain(|one| seen.insert(one.name.clone()));
    all
}

/// Where the list names `name`: `Some(None)` where it does without a path
/// that can be used. Both forms of the list, of any message.
pub fn listed(message: &Value, name: &str) -> Option<Option<String>> {
    let newer = part(message, "retGcodeFileInfo2").and_then(Value::as_array);
    let newer = (newer.into_iter().flatten()).find(|one| one["name"] == name);
    if let Some(one) = newer {
        let path = one["path"].as_str().and_then(usable);
        return Some(path.map(|path| match path.rsplit_once('/') {
            Some((_, last)) if last == name => path,
            _ => format!("{}/{name}", path.trim_end_matches('/')),
        }));
    }
    // "<folder>:<name>:<size>:...;" of each file.
    let older = part(message, "retGcodeFileInfo")?
        .get("fileInfo")?
        .as_str()?;
    (older.split(';')).find_map(|one| {
        let mut parts = one.split(':');
        let folder = parts.next()?;
        (parts.next()? == name).then(|| {
            usable(folder).map(|folder| format!("{}/{name}", folder.trim_end_matches('/')))
        })
    })
}

// ---- the WebSocket ----

/// One connection to port 9999.
struct Line(WebSocket<TcpStream>);

fn ws_said(error: &tungstenite::Error) -> String {
    use tungstenite::Error as E;
    match error {
        E::Io(io) => io_said(io),
        E::Capacity(_) => tr(TOO_LONG),
        E::Http(_) => "The printer declined the connection to its websocket.".into(),
        E::ConnectionClosed | E::AlreadyClosed => {
            io_said(&std::io::ErrorKind::ConnectionReset.into())
        }
        _ => "The printer's websocket could not be read.".into(),
    }
}

impl Line {
    fn open(host: &str, port: u16, connect: Duration, limit: usize) -> Result<Self, String> {
        crate::test_mode::reach(host, "a printer's websocket")
            .map_err(|error| error.to_string())?;
        let address = (host, port)
            .to_socket_addrs()
            .map_err(|_| tr(UNPARSABLE))?
            .next()
            .ok_or_else(|| tr(UNPARSABLE))?;
        let stream =
            TcpStream::connect_timeout(&address, connect).map_err(|error| io_said(&error))?;
        stream
            .set_read_timeout(Some(connect))
            .and_then(|_| stream.set_write_timeout(Some(connect)))
            .map_err(|error| io_said(&error))?;
        let host = match host.contains(':') {
            true => format!("[{host}]"),
            false => host.to_owned(),
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(limit))
            .max_frame_size(Some(limit));
        let (socket, _) = tungstenite::client::client_with_config(
            format!("ws://{host}:{port}/"),
            stream,
            Some(config),
        )
        .map_err(|error| match error {
            tungstenite::HandshakeError::Failure(error) => ws_said(&error),
            tungstenite::HandshakeError::Interrupted(_) => tr(TIMED_OUT),
        })?;
        // Short reads from now on, so a cancel and the limits are seen.
        (socket.get_ref())
            .set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|error| io_said(&error))?;
        Ok(Self(socket))
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        (self.0.send(Message::text(message.to_string()))).map_err(|error| ws_said(&error))
    }

    fn get(&mut self, params: Value) -> Result<(), String> {
        self.send(&json!({ "method": "get", "params": params }))
    }

    /// The next message that is an object, or none by `until`. A heartbeat
    /// is answered; what is no JSON is passed over.
    fn next(&mut self, until: Instant, progress: &Progress) -> Result<Option<Value>, Failure> {
        while Instant::now() < until {
            if progress.cancelled() {
                return Err(Failure::Cancelled);
            }
            let text = match self.0.read() {
                Ok(Message::Text(text)) => text,
                Ok(_) => continue,
                Err(tungstenite::Error::Io(io))
                    if matches!(
                        io.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(error) => return Err(Failure::Error(ws_said(&error))),
            };
            let message: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
            if message["ModeCode"] == "heart_beat" {
                let _ = self.0.send(Message::text("ok"));
            } else if message.is_object() {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    fn close(mut self) {
        let _ = self.0.close(None);
        let _ = self.0.flush();
    }
}

// ---- the host ----

/// Sending to a Creality printer.
pub struct Creality {
    http: Http,
    /// The preset's `printer_model`.
    preset: String,
    pub socket_port: u16,
}

impl Creality {
    pub fn new(connection: &Connection, timeouts: Timeouts) -> Result<Self, String> {
        Ok(Self {
            // Without a key: the printer has none.
            http: Http::new(
                &Connection {
                    apikey: None,
                    ..connection.clone()
                },
                timeouts,
            )?,
            preset: connection.printer_model.clone(),
            #[cfg(not(any(test, feature = "mock")))]
            socket_port: SOCKET_PORT,
            #[cfg(any(test, feature = "mock"))]
            socket_port: match TEST_PORT.load(Ordering::SeqCst) {
                0 => SOCKET_PORT,
                port => port,
            },
        })
    }

    fn line(&self, limit: usize) -> Result<Line, String> {
        let connect = self.http.timeouts.connect;
        Line::open(&self.http.address.host, self.socket_port, connect, limit)
    }

    /// What `/info` says: its own model, which may be one nobody knows.
    pub fn info(&self) -> Result<Value, String> {
        let (status, body) = self.http.get_bytes("info", INFO_LIMIT)?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        (serde_json::from_slice(&body).ok())
            .filter(Value::is_object)
            .ok_or_else(|| tr(NOT_CREALITY))
    }

    fn model(&self) -> Result<String, String> {
        Ok(resolved(&text(&self.info()?, "model"), &self.preset))
    }

    /// Asks for each of `keys` on one connection and puts the answers, and
    /// what else the printer says meanwhile, together. Done once `wanted`
    /// are there and a moment passed for the rest (`query_ws_gets`).
    fn gathered(&self, keys: &[&str], wanted: &[&str]) -> Result<Value, String> {
        let moment = (self.http.timeouts.ask / 20).min(Duration::from_millis(500));
        self.gathered_for(keys, wanted, keys, moment)
    }

    /// The same, at once done when `all_of` are there too, else `moment`
    /// after `wanted` were.
    fn gathered_for(
        &self,
        keys: &[&str],
        wanted: &[&str],
        all_of: &[&str],
        moment: Duration,
    ) -> Result<Value, String> {
        let mut line = self.line(MESSAGE_LIMIT)?;
        for key in keys {
            line.get(json!({ *key: 1 }))?;
        }
        let quiet = Progress::default();
        let ask = self.http.timeouts.ask;
        let mut until = Instant::now() + ask.min(Duration::from_secs(6));
        let mut settling = false;
        let mut all = json!({});
        loop {
            match line.next(until, &quiet) {
                Ok(Some(message)) => {
                    for from in [Some(&message), message.get("result"), message.get("data")] {
                        for (key, value) in from.and_then(Value::as_object).into_iter().flatten() {
                            all[key] = value.clone();
                        }
                    }
                }
                Ok(None) => break,
                // What it said before it hung up is still so.
                Err(Failure::Error(error)) if all.as_object().is_none_or(|all| all.is_empty()) => {
                    return Err(error);
                }
                Err(_) => break,
            }
            let has = |keys: &[&str]| keys.iter().all(|key| all.get(key).is_some());
            if has(all_of) && has(wanted) {
                break;
            }
            if !settling && has(wanted) {
                settling = true;
                until = until.min(Instant::now() + moment);
            }
        }
        line.close();
        Ok(all)
    }

    /// What it says of itself and its print.
    pub fn reading(&self) -> Result<Value, String> {
        let said = self.gathered(&["ReqPrinterPara"], &["state", "printFileName"])?;
        match said.get("state") {
            Some(_) => Ok(said),
            None => Err(tr(TIMED_OUT)),
        }
    }

    pub fn address(&self) -> &Address {
        &self.http.address
    }

    pub fn timeouts(&self) -> Timeouts {
        self.http.timeouts
    }

    /// Its model, and everything it says of itself, its print and what
    /// feeds it, from one connection. `cfs`: whether what its boxes hold is
    /// waited for; none: whatever it says within a longer moment, to find
    /// out what it has.
    pub fn everything(&self, cfs: Option<bool>) -> Result<(String, Value), String> {
        let model = self.model()?;
        let mut keys = vec!["ReqPrinterPara", "boxsInfo"];
        if is_k3(&model) {
            keys.extend(["nozzleState", "nozzleList", "nozzleFilament"]);
        }
        let wanted = ["state", "printFileName", "boxsInfo"];
        let ask = self.http.timeouts.ask;
        let said = match cfs {
            Some(cfs) => {
                let moment = (ask / 20).min(Duration::from_millis(500));
                let wanted = if cfs { &wanted[..] } else { &wanted[..2] };
                self.gathered_for(&keys, wanted, &keys[1..], moment)?
            }
            None => {
                let moment = (ask / 10).min(Duration::from_millis(1500));
                self.gathered_for(&keys, &wanted[..2], &keys, moment)?
            }
        };
        match said.get("state") {
            Some(_) => Ok((model, said)),
            None => Err(tr(TIMED_OUT)),
        }
    }

    /// Tells it something, on a connection that stays until it has said
    /// something back (OrcaSlicer #16794). It answers no command: whether it
    /// did it is seen by looking (`device::creality`).
    pub fn set(&self, params: Value) -> Result<(), String> {
        let mut line = self.line(MESSAGE_LIMIT)?;
        line.send(&json!({ "method": "set", "params": params }))?;
        let moment = (self.http.timeouts.ask / 20).min(Duration::from_millis(500));
        let _ = line.next(Instant::now() + moment, &Progress::default());
        line.close();
        Ok(())
    }

    /// Asks for the list of files until it names `name`
    /// (`k3_wait_for_upload`, with its times where `start` is a minute).
    fn path_of(&self, name: &str, progress: &Progress) -> Result<String, Failure> {
        let start = self.http.timeouts.start;
        let begun = Instant::now();
        let (mut answered, mut listed_without) = (false, false);
        while begun.elapsed() < start {
            let asked = Instant::now();
            match self.files_once(name, (start / 7).min(start), progress) {
                Ok((some, found)) => {
                    answered |= some;
                    match found {
                        Some(Some(path)) => return Ok(path),
                        Some(None) => listed_without = true,
                        None => {}
                    }
                }
                Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                Err(Failure::Error(_)) => {}
            }
            // One that never sends a list is given up on sooner.
            if !answered && begun.elapsed() >= start / 5 {
                break;
            }
            wait((start / 30).saturating_sub(asked.elapsed()), progress)?;
        }
        Err(Failure::Error(tr(if answered && !listed_without {
            NOT_LISTED
        } else {
            NO_FOLDER
        })))
    }

    /// One question for the list: whether there was one, and where it names
    /// `name`. Both its forms are asked for; the newer one wins.
    #[allow(clippy::type_complexity)]
    fn files_once(
        &self,
        name: &str,
        within: Duration,
        progress: &Progress,
    ) -> Result<(bool, Option<Option<String>>), Failure> {
        let sure = |list: &Value| is_newer(list) && matches!(listed(list, name), Some(Some(_)));
        let lists = self.lists(within, progress, &sure)?;
        let best = lists.iter().find(|list| sure(list));
        let found = match best {
            Some(list) => listed(list, name),
            None => lists.iter().find_map(|list| listed(list, name)),
        };
        Ok((!lists.is_empty(), found))
    }

    /// The lists of files it answers one question with, until one is
    /// `enough` or a moment after the first.
    fn lists(
        &self,
        within: Duration,
        progress: &Progress,
        enough: &dyn Fn(&Value) -> bool,
    ) -> Result<Vec<Value>, Failure> {
        let mut line = self.line(LIST_LIMIT)?;
        line.get(json!({ "reqGcodeFile": 1, "reqGcodeList": 1 }))?;
        let mut until = Instant::now() + within;
        let mut lists = Vec::new();
        while let Some(message) = line.next(until, progress)? {
            if !is_newer(&message)
                && !part(&message, "retGcodeFileInfo").is_some_and(Value::is_object)
            {
                continue;
            }
            if lists.is_empty() {
                until = until.min(Instant::now() + self.http.timeouts.start / 60);
            }
            let done = enough(&message);
            lists.push(message);
            if done || lists.len() >= 4 {
                break;
            }
        }
        line.close();
        Ok(lists)
    }

    /// Starts `name`, which was just sent, and asks until the printer says
    /// that it is at work. `error` is the one it showed before.
    fn start(
        &self,
        model: &str,
        name: &str,
        start: &Start,
        error: Option<i64>,
        progress: &Progress,
    ) -> Result<(), Failure> {
        progress.set_stage(&tr("Starting the print"));
        let time = self.http.timeouts.start;
        let path = match folder(model) {
            Some(folder) => format!("{folder}/{name}"),
            None => {
                let path = self.path_of(name, progress)?;
                wait(time / 40, progress)?;
                path
            }
        };
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        let not_sent = |error: String| Failure::Error(fill(&tr(NOT_SENT), &[&error]));
        let line = self.told_to_start(&path, start).map_err(not_sent)?;
        self.at_work(line, name, error)
    }

    fn told_to_start(&self, path: &str, start: &Start) -> Result<Line, String> {
        let mut line = self.line(MESSAGE_LIMIT)?;
        for command in start_commands(path, start) {
            line.send(&command)?;
        }
        Ok(line)
    }

    /// Asks until the printer says that it is at work on `name`, which it
    /// was told to start on `line`.
    fn at_work(&self, mut line: Line, name: &str, error: Option<i64>) -> Result<(), Failure> {
        let time = self.http.timeouts.start;
        // From here on it may print: a cancel would say what is not so. The
        // connection stays until it has said something (OrcaSlicer #16794).
        let quiet = Progress::default();
        let _ = line.next(Instant::now() + time / 30, &quiet);
        line.close();
        let until = Instant::now() + time;
        loop {
            if let Ok(now) = self.reading() {
                let (state, own) = (state_of(&now), file_of(&now) == name);
                if let Some(code) = error_of(&now).filter(|code| Some(*code) != error) {
                    return Err(Failure::Error(fill(&tr(STOPPED), &[&code])));
                }
                if matches!(state, "printing" | "paused") || (state == "preparing" && own) {
                    return Ok(());
                }
            }
            if Instant::now() >= until {
                return Err(Failure::Error(tr(NOT_STARTED)));
            }
            std::thread::sleep((time / 30).min(Duration::from_secs(2)));
        }
    }
}

/// Waits `time`, unless called off.
fn wait(time: Duration, progress: &Progress) -> Result<(), Failure> {
    let until = Instant::now() + time;
    loop {
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

impl Host for Creality {
    fn test(&self) -> Result<(), String> {
        self.info().map(|_| ())
    }

    fn test_ok(&self) -> String {
        tr("Connected to CrealityPrint successfully!")
    }

    fn test_failed(&self, reason: &str) -> String {
        format!("{}: {reason}", tr("Could not connect to CrealityPrint"))
    }

    /// Not a model whose folder nobody knows and that is not asked for it.
    fn can_start(&self) -> bool {
        let model = resolved("", &self.preset);
        is_k3(&model) || folder(&model).is_some()
    }

    fn upload(&self, upload: &Upload, progress: &Progress) -> Result<(), Failure> {
        // Asked first, as the reference does: it says the model too.
        let info = text(&self.info()?, "model");
        let model = resolved(&info, &self.preset);
        if progress.cancelled() {
            return Err(Failure::Cancelled);
        }
        let mut error = None;
        if upload.start {
            // One that does not say what it does is not kept from starting.
            if let Ok(now) = self.reading() {
                // "preparing" is not sure enough to refuse for.
                if matches!(state_of(&now), "printing" | "paused") {
                    return Err(Failure::Error(tr(BUSY)));
                }
                error = error_of(&now);
            }
        }
        let name = clean_name(&upload.name);
        let size = upload.data.len();
        let mut form = Form::new();
        // One that can have a CFS does not take it (`omit_upload_path`).
        if model_name(&model).is_empty() {
            form = form.field("path", "");
        }
        let form = form.file("file", &name, upload.data.clone(), 0..size);
        let path = format!("upload/{}", encoded(&name));
        let answer = (self.http).post_form(&path, &form, progress, (0, size as u64))?;
        if !answer.ok() {
            return Err(Failure::Error(format!("HTTP {}", answer.status)));
        }
        progress.arrived.store(true, Ordering::Relaxed);
        if upload.start {
            self.start(&model, &name, &upload.options.creality, error, progress)?;
        }
        Ok(())
    }

    fn files(&self) -> Option<Result<Vec<Stored>, String>> {
        let within = self.http.timeouts.start / 7;
        let lists = match self.lists(within, &Progress::default(), &is_newer) {
            Ok(lists) => lists,
            Err(Failure::Error(error)) => return Some(Err(error)),
            Err(Failure::Cancelled) => return Some(Err(tr(TIMED_OUT))),
        };
        let best = (lists.iter().find(|list| is_newer(list))).or(lists.first());
        Some(best.map(files_in).ok_or_else(|| tr(TIMED_OUT)))
    }

    fn start_check(&self, _name: &str, _options: &Options) -> Result<StartCheck, String> {
        let (model, now) = self.everything(Some(false))?;
        let state = state_of(&now);
        // "preparing" is not sure enough to refuse for, as in `upload`.
        let busy = matches!(state, "printing" | "paused") || homing(&now);
        Ok(StartCheck {
            busy,
            state: if busy && state != "paused" && state != "printing" {
                "busy".into()
            } else {
                state.into()
            },
            current: if busy { file_of(&now) } else { String::new() },
            advice: match feed_in(&now, &model).loaded() {
                true => tr(SLOTLESS),
                false => String::new(),
            },
        })
    }

    /// As it was sliced: a start from the list names no slots.
    fn print_confirmed(&self, name: &str, options: &Options, _shown: &str) -> Result<(), String> {
        if self.start_check(name, options)?.busy {
            return Err(tr(BUSY));
        }
        let quiet = Progress::default();
        let started = || {
            let error = self.reading().ok().and_then(|now| error_of(&now));
            let found = self.files_once(name, self.http.timeouts.start / 7, &quiet)?;
            let path = (found.1.flatten()).ok_or_else(|| tr(NO_PATH))?;
            let line = self.told_to_start(&path, &Start::default())?;
            self.at_work(line, name, error)
        };
        started().map_err(|failure| match failure {
            Failure::Error(why) => why,
            Failure::Cancelled => tr(NOT_STARTED),
        })
    }

    /// What the CFS holds, without the spool holder.
    fn toolheads(&self) -> Option<Result<Vec<Toolhead>, String>> {
        Some(self.read_feed().map(|feed| {
            let slots = feed.slots.into_iter().filter(|slot| !slot.external);
            (slots.zip(0..))
                .map(|(slot, index)| Toolhead { index, ..slot.head })
                .collect()
        }))
    }

    fn feed(&self) -> Option<Result<Feed, String>> {
        Some(self.read_feed())
    }

    fn status(&self) -> Option<Result<Status, String>> {
        Some(self.reading().map(|now| {
            Status {
                state: match state_of(&now) {
                    "preparing" => "printing",
                    other => other,
                }
                .into(),
                filename: file_of(&now),
                ..Status::default()
            }
        }))
    }
}

impl Creality {
    #[cfg(test)]
    pub fn start_for_test(&self, name: &str) -> Result<(), Failure> {
        self.start("K3", name, &Start::default(), None, &Progress::default())
    }

    /// What feeds the printer now.
    pub fn read_feed(&self) -> Result<Feed, String> {
        let model = self.model()?;
        let said = if is_k3(&model) {
            let keys = ["boxsInfo", "nozzleState", "nozzleList", "nozzleFilament"];
            self.gathered(&keys, &keys[..3])?
        } else {
            self.gathered(&["boxsInfo"], &["boxsInfo"])?
        };
        Ok(feed_in(&said, &model))
    }
}
