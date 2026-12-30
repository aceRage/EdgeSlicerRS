//! What is loaded on a Snapmaker U1 with multiACE, read over the add-on's own
//! web interface and laid out as the 20 tools of the "Snapmaker U1 multiACE"
//! preset (Utils/MultiAceLoadout.cpp). Three GETs and nothing else:
//!
//! - `GET /multiace/api/version`: answered by every version, so it tells an
//!   old multiACE from none.
//! - `GET /multiace/api/preflight/livedata`: `live_slots` (the slots whose
//!   spool is known: by its tag, or named by the person) and `head_ctx`
//!   (`mode`, the heads fed by hand or by their side feeder, ..).
//! - `GET /multiace/api/state`: the dashboard, `aces[].slots[]` with how each
//!   spool is known; "derived" is a label kept from an earlier print, a hint.
//!
//! T0 to T3 are the heads, T4 + 4 × unit + slot a changer's slot. Numbers in
//! the answers are from 0; `display_index_base` is added for the person.
//!
//! **Differs**: what an answer says that is not understood is told
//! ([`Loadout::odd`]), where the reference passes over it without a word.

use serde_json::Value;

use super::{Connection, Http, MultiAce, Timeouts, detail, origin_of};
use crate::api::i18n::tr;

pub const HEADS: usize = 4;
const UNITS: usize = 4;
const SLOTS: usize = 4;
/// T0 to T19.
pub const TOOLS: usize = HEADS + UNITS * SLOTS;

const VERSION: &str = "multiace/api/version";
const LIVEDATA: &str = "multiace/api/preflight/livedata";
const STATE: &str = "multiace/api/state";

/// How multiACE knows a spool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Read from its tag.
    Rfid,
    /// Set by the person on the printer.
    Override,
    /// Among the known slots, without a word on how.
    Known,
    /// In a head fed by hand or by its side feeder.
    HandFed,
    /// Kept from an earlier print: a hint, not the spool.
    Derived,
}

/// One tool, a head or a changer's slot, and its spool.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tool {
    /// None: no spool of its own is known.
    pub source: Option<Source>,
    /// The printer says there is no spool.
    pub empty: bool,
    /// A head fed by hand or by its side feeder, not by a changer.
    pub own: bool,
    /// Upper case; empty where it is not known, as the others.
    pub material: String,
    /// `#rrggbb`.
    pub colour: String,
    pub brand: String,
    pub subtype: String,
}

impl Tool {
    /// Of the spool itself or set by the person (`reliable`).
    pub fn reliable(&self) -> bool {
        self.source.is_some_and(|source| source != Source::Derived)
    }

    pub fn hint(&self) -> bool {
        self.source == Some(Source::Derived)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loadout {
    /// "multi", "head", "normal", or empty: not said.
    pub mode: String,
    pub version: String,
    /// What the person reads is the number in the answers and this: 0 or 1.
    pub base: usize,
    /// `/api/state` answered: hints and brands come from there.
    pub state_read: bool,
    /// [`TOOLS`] of them, T0 first.
    pub tools: Vec<Tool>,
    /// Where the answers say something that is not understood.
    pub odd: Vec<String>,
}

/// The tool of a changer's slot.
fn tool_of(unit: Option<i64>, slot: Option<i64>) -> Option<usize> {
    let within = |value: Option<i64>, most: usize| {
        usize::try_from(value?).ok().filter(|value| *value < most)
    };
    Some(HEADS + within(unit, UNITS)? * SLOTS + within(slot, SLOTS)?)
}

/// A changer's unit and slot of a tool, from 0; none for a head.
pub fn slot_of(tool: usize) -> Option<(usize, usize)> {
    let at = tool.checked_sub(HEADS)?;
    Some((at / SLOTS, at % SLOTS))
}

/// The first of `keys` with text in it, on one line, 80 characters at most
/// (whole ones: the reference cuts at 80 bytes, through a character too).
fn text(value: &Value, keys: &[&str]) -> String {
    (keys.iter())
        .filter_map(|key| value[*key].as_str())
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|text| !text.is_empty())
        .map(|text| text.chars().take(80).collect())
        .unwrap_or_default()
}

/// A whole number, or a string of one. (The reference cuts one too large for
/// its `int` down to another number, which may be that of a real slot.)
fn whole(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            let number = number.as_f64()?;
            (number.fract() == 0.0 && number.abs() < 1e9).then_some(number as i64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn number(value: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|key| whole(&value[*key]))
}

fn material(value: &Value) -> String {
    let said = text(value, &["material", "type"]).to_uppercase();
    if ["NONE", "?", "-"].contains(&said.as_str()) {
        return String::new();
    }
    said
}

/// `#rrggbb` of `#RRGGBB`, `RRGGBBAA`, `#RGB` or `[r, g, b]` (`colour_of`).
fn colour_of(value: &Value) -> Option<String> {
    if let Some(list) = value.as_array() {
        let mut parts = list.iter().take(3).map(|part| {
            let part = part.as_f64()?;
            (0.0..=255.0).contains(&part).then_some(part.round() as u8)
        });
        let [r, g, b] = [parts.next()??, parts.next()??, parts.next()??];
        return Some(format!("#{r:02x}{g:02x}{b:02x}"));
    }
    let said = value.as_str()?.trim();
    if said.starts_with('[') {
        let list: Value = serde_json::from_str(said).ok()?;
        return list.is_array().then(|| colour_of(&list)).flatten();
    }
    let hex = said.strip_prefix('#').unwrap_or(said).to_lowercase();
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => Some((hex.chars()).fold("#".to_owned(), |all, one| format!("{all}{one}{one}"))),
        6 | 8 => Some(format!("#{}", &hex[..6])),
        _ => None,
    }
}

/// What was said, cut to be shown.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(40).collect()
}

/// The entries of a list, or of an object by number (`{"0": ..}`), each with
/// its number and what to call it (`indexed_items`). Anything else, but for
/// nothing at all, is odd.
fn entries<'a>(
    value: &'a Value,
    name: &str,
    odd: &mut Vec<String>,
) -> Vec<(i64, String, &'a Value)> {
    match value {
        Value::Null => Vec::new(),
        Value::Array(list) => (0..)
            .zip(list)
            .map(|(at, one)| (at, format!("{name}[{at}]"), one))
            .collect(),
        Value::Object(map) => {
            let mut found = Vec::new();
            for (key, one) in map {
                match key.trim().parse() {
                    Ok(at) => found.push((at, format!("{name}[{at}]"), one)),
                    Err(_) => odd.push(format!("{name}.{}", short(key))),
                }
            }
            found
        }
        _ => {
            odd.push(name.to_owned());
            Vec::new()
        }
    }
}

/// The colour an entry names, by any of its keys; one that is no colour is odd.
fn colour(value: &Value, name: &str, odd: &mut Vec<String>) -> String {
    let said = ["color", "colour", "color_hex"].map(|key| &value[key]);
    if let Some(colour) = said.iter().find_map(|said| colour_of(said)) {
        return colour;
    }
    let blank = |said: &Value| said.is_null() || said.as_str().is_some_and(|s| s.trim().is_empty());
    if let Some(said) = said.into_iter().find(|said| !blank(said)) {
        odd.push(format!("{name}: color {}", short(&said.to_string())));
    }
    String::new()
}

/// Fills what is not known yet.
fn fill(into: &mut String, from: impl FnOnce() -> String) {
    if into.is_empty() {
        *into = from();
    }
}

/// A head with a spool of its own (`take_head`), from its number or
/// `{ head, material, color }`.
fn take_head(out: &mut Loadout, entry: &Value, at: Option<i64>, name: &str) {
    let head = whole(entry).or_else(|| number(entry, &["head", "idx", "index"]).or(at));
    let Some(head) = head
        .and_then(|head| usize::try_from(head).ok())
        .filter(|head| *head < HEADS)
    else {
        out.odd.push(name.to_owned());
        return;
    };
    let (material, colour) = (material(entry), colour(entry, name, &mut out.odd));
    let row = &mut out.tools[head];
    row.own = true;
    if material.is_empty() && colour.is_empty() {
        return;
    }
    row.source.get_or_insert(Source::HandFed);
    fill(&mut row.material, || material);
    fill(&mut row.colour, || colour);
    fill(&mut row.brand, || text(entry, &["brand"]));
}

/// One slot of `/api/state`: how a known spool is known, or a hint.
fn take_slot(out: &mut Loadout, tool: usize, slot: &Value, off: bool, name: &str) {
    let said = text(slot, &["source"]).to_lowercase();
    let source = match said.as_str() {
        "rfid" => Some(Source::Rfid),
        "override" | "manual" | "user" => Some(Source::Override),
        "derived" | "none" | "" => None,
        other => {
            out.odd.push(format!("{name}: source {}", short(other)));
            None
        }
    };
    let status = text(slot, &["state", "status"]).to_lowercase();
    let empty = ["empty", "no_spool", "none"].contains(&status.as_str());
    let row = &mut out.tools[tool];
    if row.source.is_some() {
        if empty {
            // `live_slots` names only what is there, so it stands.
            out.odd.push(format!("{name}: state {status}"));
        }
        if source.is_some() {
            row.source = source;
        }
        fill(&mut row.brand, || text(slot, &["brand"]));
        fill(&mut row.subtype, || text(slot, &["subtype"]));
        fill(&mut row.material, || material(slot));
        if row.colour.is_empty() {
            row.colour = colour(slot, name, &mut out.odd);
        }
        return;
    }
    if empty {
        row.empty = true;
        return;
    }
    let material = material(slot);
    // Nothing to show of a spool without a label, nor of a unit that is off.
    if off || material.is_empty() {
        return;
    }
    // Known by its tag or by the person, though `live_slots` left it out;
    // anything else is a hint.
    row.source = source.or(Some(Source::Derived));
    row.material = material;
    row.colour = colour(slot, name, &mut out.odd);
    row.brand = text(slot, &["brand"]);
    row.subtype = text(slot, &["subtype"]);
}

/// The loadout of the two answers (`parse_loadout`); without the second, or
/// where it cannot be read, there are no hints. None where the first is not a
/// JSON object.
pub fn parse(live: &str, state: Option<&str>) -> Option<Loadout> {
    let object = |text: &str| {
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
    };
    let live = object(live)?;
    let state = state.and_then(object);
    let mut out = Loadout {
        base: 1,
        state_read: state.is_some(),
        tools: vec![Tool::default(); TOOLS],
        ..Loadout::default()
    };
    let state = state.unwrap_or_default();
    let context = &live["head_ctx"];
    if !context.is_object() {
        out.odd.push("head_ctx".into());
    }
    out.mode = text(context, &["mode"]).to_lowercase();
    if out.mode.is_empty() {
        out.mode = text(&state, &["mode"]).to_lowercase();
    }
    // The older name of it, which the printer reads the same.
    if out.mode == "single" {
        out.mode = "multi".into();
    }
    if !["multi", "head", "normal", ""].contains(&out.mode.as_str()) {
        out.odd.push(format!("mode {}", short(&out.mode)));
    }
    let connected: Option<Vec<i64>> = match &context["connected_aces"] {
        Value::Array(list)
            if list
                .iter()
                .all(|unit| tool_of(whole(unit), Some(0)).is_some()) =>
        {
            Some(list.iter().filter_map(whole).collect())
        }
        Value::Null => None,
        _ => {
            out.odd.push("connected_aces".into());
            None
        }
    };

    if !live["live_slots"].is_array() {
        out.odd.push("live_slots".into());
    }
    let slots = live["live_slots"].as_array().into_iter().flatten();
    for (at, slot) in slots.enumerate() {
        let name = format!("live_slots[{at}]");
        let tool = tool_of(number(slot, &["ace"]), number(slot, &["slot"]));
        // The first of two for one slot stands.
        let Some(tool) = tool.filter(|tool| out.tools[*tool].source.is_none()) else {
            out.odd.push(name);
            continue;
        };
        out.tools[tool] = Tool {
            source: Some(Source::Known),
            material: material(slot),
            colour: colour(slot, &name, &mut out.odd),
            brand: text(slot, &["brand"]),
            ..Tool::default()
        };
    }
    for key in ["manual_heads", "feeders"] {
        let by_number = context[key].is_object();
        for (at, name, entry) in entries(&context[key], key, &mut out.odd) {
            take_head(&mut out, entry, by_number.then_some(at), &name);
        }
    }

    match &state["display_index_base"] {
        Value::Null => {}
        said => match whole(said) {
            Some(base @ (0 | 1)) => out.base = base as usize,
            _ => (out.odd).push(format!("display_index_base {}", short(&said.to_string()))),
        },
    }
    for (at, name, unit) in entries(&state["aces"], "aces", &mut out.odd) {
        let at = number(unit, &["idx", "index"]).unwrap_or(at);
        if tool_of(Some(at), Some(0)).is_none() {
            out.odd.push(name);
            continue;
        }
        let off = unit["connected"] == false
            || (connected.as_ref()).is_some_and(|connected| !connected.contains(&at));
        let slots = entries(&unit["slots"], &format!("{name}.slots"), &mut out.odd);
        for (slot_at, name, slot) in slots {
            let slot_at = number(slot, &["idx", "index", "slot"]).unwrap_or(slot_at);
            match tool_of(Some(at), Some(slot_at)) {
                Some(tool) => take_slot(&mut out, tool, slot, off, &name),
                None => out.odd.push(name),
            }
        }
    }
    for (at, name, head) in entries(&state["toolheads"], "toolheads", &mut out.odd) {
        if head["feeder"] == true || head["manual"] == true {
            take_head(&mut out, head, Some(at), &name);
        }
    }
    Some(out)
}

/// The version `/api/version` gives, as text, a string or an object of it
/// (`version_of`); empty where it cannot be read.
fn version_of(body: &str) -> String {
    let body = body.trim();
    let said = match serde_json::from_str::<Value>(body) {
        Ok(Value::String(said)) => said.trim().to_owned(),
        Ok(said @ Value::Object(_)) => text(&said, &["version", "multiace", "multiace_version"]),
        // "1.90" as written, not as the number it is read as.
        Ok(Value::Number(_)) | Err(_) => body.to_owned(),
        Ok(_) => String::new(),
    };
    if said.chars().count() > 40 || said.contains(['\r', '\n', '<']) {
        return String::new();
    }
    said
}

/// Whether an address is one of a vendor's cloud, which a printer bound to it
/// may be recorded under (SnapmakerLan.cpp `is_cloud_host`).
pub fn is_cloud(origin: &str) -> bool {
    let host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let host = host.split(['/', ':']).next().unwrap_or_default();
    let host = host.trim_end_matches('.').to_lowercase();
    [
        "amazonaws.com",
        "amazonaws.com.cn",
        "aliyuncs.com",
        "snapmaker.com",
        "snapmaker.cn",
        "snapmaker.net",
    ]
    .iter()
    .any(|cloud| host == *cloud || host.ends_with(&format!(".{cloud}")))
        || host.contains(".iot.")
}

/// Reads the loadout (`read_loadout`), or says why not in the words of the
/// reference's dialog (MultiAceSyncDialog.cpp `read`).
pub fn read(typed: &str, cafile: &str, timeouts: Timeouts) -> Result<Loadout, String> {
    if typed.trim().is_empty() {
        return Err(tr("Enter the printer's IP address or host name."));
    }
    let origin = origin_of(typed).ok_or_else(|| {
        tr(
            "This is not an address EdgeSlicer can read from. Enter the printer's IP address or host name, for example 192.168.1.50.",
        )
    })?;
    if is_cloud(&origin) {
        return Err(tr(
            "This is a cloud address, not the printer. multiACE is reached on the local network: enter the printer's own IP address.",
        ));
    }
    let connection = Connection {
        print_host: origin.clone(),
        printhost_cafile: cafile.to_owned(),
        ..Connection::default()
    };
    let http = Http::new(&connection, timeouts)?;
    let get = |path: &str| (http.get(path)).map_err(|why| MultiAce::unreachable_at(&origin, &why));

    // One that does not answer this at all is not there.
    let version = get(VERSION)?;
    let live = get(LIVEDATA)?;
    let says = |said: String| match detail(&live) {
        detail if detail.is_empty() => said,
        detail => format!("{said} {} {detail}", tr("multiACE says:")),
    };
    if live.status == 404 {
        let said = if version.ok() {
            tr("multiACE at %s is too old to report its spools. Update multiACE on the printer.")
        } else {
            tr("There is no multiACE at %s. Check the address, or install multiACE on the printer.")
        };
        return Err(says(said.replace("%s", &origin)));
    }
    if !live.ok() {
        let said = tr("multiACE did not report its spools (HTTP %u).")
            .replace("%u", &live.status.to_string());
        // What its preflight, which this is part of, refuses with then.
        return Err(says(match live.status {
            409 => format!(
                "{said} {}",
                tr("It answers so while a head is set to manual.")
            ),
            _ => said,
        }));
    }
    // Without the state there are the known spools, and no hints.
    let state = http.get(STATE).ok().filter(super::Answer::ok);
    let state = state.as_ref().map(|state| state.body.as_str());
    let mut loadout = parse(&live.body, state).ok_or_else(|| {
        tr("multiACE at %s sent an answer EdgeSlicer cannot read.").replace("%s", &origin)
    })?;
    if loadout.mode == "normal" {
        return Err(tr(
            "multiACE is in normal mode, so it feeds no head. Switch it to multi or head mode in its web page, then read again.",
        ));
    }
    if version.ok() {
        loadout.version = version_of(&version.body);
    }
    Ok(loadout)
}

#[cfg(test)]
pub mod tests;
