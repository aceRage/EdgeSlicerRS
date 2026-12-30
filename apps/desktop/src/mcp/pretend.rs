//! A pretend Bambu Lab printer for an agent's test copy (PretendPrinter.cpp):
//! what the app would ask of the UltraNet bridge ends here, in the app's own
//! process. It has no connection of any kind. What the app would send the
//! printer is refused and noted, never carried out, and the printer reports
//! only what a tool gives it to report.

use std::{
    io::{BufRead, BufReader, PipeReader, PipeWriter, Write},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use serde_json::{Map, Value, json};

use crate::ultranet::{client, link::Link};

/// A printer to pretend.
pub struct Sample {
    pub key: &'static str,
    /// Its model's id (`printer_type`).
    pub model: &'static str,
    pub dev_id: &'static str,
    pub name: &'static str,
    /// Of the addresses kept for documents (RFC 5737): nobody's.
    pub ip: &'static str,
    pub origin: &'static str,
}

pub const SAMPLES: [Sample; 4] = [
    Sample {
        key: "x1c",
        model: "BL-P001",
        dev_id: "PRETEND-X1C-0001",
        name: "Pretend X1 Carbon",
        ip: "192.0.2.11",
        origin: "made up: one AMS, an external spool",
    },
    Sample {
        key: "a1",
        model: "N2S",
        dev_id: "PRETEND-A1-0001",
        name: "Pretend A1",
        ip: "192.0.2.14",
        origin: "made up: an AMS lite, its bed moves front to back, no chamber and no auxiliary fan",
    },
    Sample {
        key: "h2d",
        model: "O1D",
        dev_id: "PRETEND-H2D-0001",
        name: "Pretend H2D",
        ip: "192.0.2.12",
        origin: "made up: an AMS 2 Pro and an AMS on the right extruder, an AMS HT on the left one, both external spools",
    },
    Sample {
        key: "h3c",
        model: "N10",
        dev_id: "PRETEND-H3C-0001",
        name: "Pretend H3C",
        ip: "192.0.2.13",
        origin: "a real report's AMS, spool holders and nozzle rack with every serial, tag and name replaced; the rest \
made up: an AMS 3H with nine slots, 1 to 4 loaded",
    },
];

/// The code it is reached by, of the kind an access code has.
pub const CODE: &str = "pretend0";

/// The largest report taken.
const MOST: usize = 256 * 1024;
const KINDS: usize = 64;
const RECENT: usize = 20;

pub fn sample(key: &str) -> Option<&'static Sample> {
    SAMPLES.iter().find(|sample| sample.key == key)
}

/// What a sample reports at first (`sample_report`).
fn first_report(sample: &Sample) -> Value {
    let of = |text: &str| -> Value { serde_json::from_str(text).unwrap_or_default() };
    let mut print = of(include_str!("samples/idle.json"));
    match sample.key {
        "h2d" => {
            merge(
                &mut print,
                of(include_str!(
                    "../../../../crates/edge-devices/src/ultranet/samples/h2d.json"
                )),
            );
            // Bits 12 and 13: an SD card, normal.
            print["aux"] = json!("1000");
        }
        "h3c" => {
            merge(
                &mut print,
                of(include_str!(
                    "../../../../crates/edge-devices/src/ultranet/samples/h3c.json"
                )),
            );
            // The flags are not in the recording: empty, but for the card.
            for flags in ["cfg", "fun", "stat"] {
                print[flags] = json!("");
            }
            print["aux"] = json!("1000");
        }
        "a1" => merge(&mut print, of(include_str!("samples/a1.json"))),
        _ => merge(&mut print, of(include_str!("samples/x1c.json"))),
    }
    print
}

/// Lays a report over the last (`merge_report`): lists whose entries have
/// an `id` entry by entry, any other whole.
fn merge(base: &mut Value, patch: Value) {
    let ids = |list: &Value| {
        (list.as_array())
            .is_some_and(|list| !list.is_empty() && list.iter().all(|one| !one["id"].is_null()))
    };
    let id = |one: &Value| match &one["id"] {
        Value::String(id) => id.clone(),
        other => other.to_string(),
    };
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                match base.get_mut(&key) {
                    Some(there) => merge(there, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, patch) if ids(base) && ids(&patch) => {
            let (Value::Array(base), Value::Array(patch)) = (base, patch) else {
                return;
            };
            for entry in patch {
                match base.iter_mut().find(|one| id(one) == id(&entry)) {
                    Some(there) => merge(there, entry),
                    None => base.push(entry),
                }
            }
        }
        (base, patch) => *base = patch,
    }
}

/// Takes the links out of a report, and says where they were.
fn drop_links(value: &mut Value, path: &str, dropped: &mut Vec<String>) {
    let link = |value: &Value| value.as_str().is_some_and(|text| text.contains("://"));
    match value {
        Value::Object(held) => held.retain(|key, one| {
            let here = format!("{path}.{key}");
            if link(one) {
                dropped.push(here);
                return false;
            }
            drop_links(one, &here, dropped);
            true
        }),
        Value::Array(list) => {
            let mut at = 0;
            list.retain_mut(|one| {
                let here = format!("{path}[{at}]");
                at += 1;
                if link(one) {
                    dropped.push(here);
                    return false;
                }
                drop_links(one, &here, dropped);
                true
            });
        }
        _ => {}
    }
}

/// `check_report`: a status report and nothing else; its fields without
/// addresses, and what was taken out.
fn check(report: &Value) -> Result<(Value, Vec<String>), String> {
    let print = (report.as_object())
        .filter(|report| report.len() == 1)
        .and_then(|report| report.get("print"))
        .filter(|print| print.is_object())
        .ok_or("A report is {\"print\": {...}} and nothing else, as a printer's push_status")?;
    if !print["command"].is_null() && print["command"] != "push_status" {
        let why = "print.command is push_status or left out: a pretend printer reports, it does not answer commands";
        return Err(why.into());
    }
    if report.to_string().len() > MOST {
        return Err(format!("The report is larger than {} KB", MOST / 1024));
    }
    let mut print = print.clone();
    let mut dropped = Vec::new();
    if let Some(print) = print.as_object_mut() {
        for key in ["command", "msg", "sequence_id"] {
            print.remove(key);
        }
        // The addresses the camera falls back to.
        if print.remove("net").is_some() {
            dropped.push("print.net".to_owned());
        }
        let camera = print.get_mut("ipcam").and_then(Value::as_object_mut);
        if camera.is_some_and(|camera| camera.remove("rtsp_url").is_some()) {
            dropped.push("print.ipcam.rtsp_url".to_owned());
        }
    }
    drop_links(&mut print, "print", &mut dropped);
    Ok((print, dropped))
}

/// What the app would have sent of one kind.
struct Command {
    kind: String,
    count: u64,
    last: u64,
    detail: Value,
    secured: bool,
}

type Out = Arc<Mutex<Option<PipeWriter>>>;

#[derive(Default)]
struct Held {
    loaded: Option<&'static Sample>,
    /// All it reported so far.
    report: Value,
    out: Option<Out>,
    commands: Vec<Command>,
    recent: Vec<(u64, String, Value)>,
    total: u64,
}

/// The pretend printer and the bridge it is reached by.
#[derive(Clone, Default)]
pub struct Pretend(Arc<Mutex<Held>>);

/// The one of this copy.
pub fn printer() -> Pretend {
    static PRINTER: LazyLock<Pretend> = LazyLock::new(Pretend::default);
    PRINTER.clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pretend {
    pub fn loaded(&self) -> Option<&'static Sample> {
        lock(&self.0).loaded
    }

    /// Puts a sample in the place of the last, with nothing noted.
    pub fn load(&self, sample: &'static Sample) {
        let mut held = lock(&self.0);
        held.loaded = Some(sample);
        held.report = first_report(sample);
        held.commands.clear();
        held.recent.clear();
        held.total = 0;
    }

    pub fn remove(&self) {
        let mut held = lock(&self.0);
        held.loaded = None;
        held.report = Value::Null;
    }

    /// Reports again, with `report` laid over what it said before; gives
    /// what was taken out of it.
    pub fn report(&self, report: &Value) -> Result<Vec<String>, String> {
        let (print, dropped) = check(report)?;
        merge(&mut lock(&self.0).report, print);
        self.push();
        Ok(dropped)
    }

    /// Sends the whole report, as after a `pushall`.
    fn push(&self) {
        let (message, out) = {
            let held = lock(&self.0);
            let (Some(sample), Some(out)) = (held.loaded, held.out.clone()) else {
                return;
            };
            let mut print = held.report.clone();
            print["command"] = json!("push_status");
            print["msg"] = json!(0);
            print["sequence_id"] = json!("1");
            (said(sample, &json!({ "print": print })), out)
        };
        send(&out, &message);
    }

    /// What it was told, the latest first: one entry for a kind.
    pub fn commands(&self) -> Value {
        let held = lock(&self.0);
        let mut commands: Vec<&Command> = held.commands.iter().collect();
        commands.sort_by_key(|command| std::cmp::Reverse(command.last));
        let commands: Vec<Value> = (commands.iter())
            .map(|one| {
                let mut told =
                    json!({ "would_have_sent": one.kind, "count": one.count, "last": one.last });
                if one
                    .detail
                    .as_object()
                    .is_some_and(|detail| !detail.is_empty())
                {
                    told["detail"] = one.detail.clone();
                }
                if one.secured {
                    told["secured"] = json!(true);
                }
                told
            })
            .collect();
        let recent: Vec<Value> = (held.recent.iter().rev())
            .map(|(number, kind, detail)| json!({ "n": number, "would_have_sent": kind, "detail": detail }))
            .collect();
        json!({ "commands": commands, "recent": recent, "commands_total": held.total })
    }

    /// Notes what the app would have sent (`CommandLog::note`): its kind and
    /// the harmless fields of it.
    fn note(&self, sent: &Value) {
        const DETAIL: [&str; 25] = [
            "ams_id",
            "slot_id",
            "tray_id",
            "tray_info_idx",
            "tray_color",
            "tray_type",
            "nozzle_temp_min",
            "nozzle_temp_max",
            "target",
            "curr_temp",
            "tar_temp",
            "extruder_id",
            "cali_idx",
            "k_value",
            "led_node",
            "led_mode",
            "control",
            "fan_index",
            "speed",
            "temp",
            "duration",
            "filament",
            "nozzle_diameter",
            "ctt_val",
            "option",
        ];
        let named = (sent.as_object().into_iter().flatten())
            .find_map(|(group, body)| Some((group, body, body["command"].as_str()?)));
        let mut detail = Map::new();
        let mut kind = "(unnamed command)".to_owned();
        if let Some((group, body, command)) = named {
            kind = format!("{group}/{command}");
            for key in DETAIL {
                let harmless = match &body[key] {
                    Value::String(text) => text.len() <= 40,
                    value => value.is_number() || value.is_boolean(),
                };
                if harmless {
                    detail.insert(key.to_owned(), body[key].clone());
                }
            }
            // Heating, fans and moves go out as G-code: the line says which.
            if let ("gcode_line" | "print_speed", Some(line)) = (command, body["param"].as_str()) {
                detail.insert(
                    "param".to_owned(),
                    json!(line.chars().take(80).collect::<String>()),
                );
            }
        }
        let detail = Value::Object(detail);
        let mut held = lock(&self.0);
        // `fun` bit 29: Developer Mode off, such a printer drops it.
        let secured = held.report["fun"]
            .as_str()
            .and_then(|fun| u64::from_str_radix(fun, 16).ok())
            .is_some_and(|fun| fun >> 29 & 1 == 1);
        held.total += 1;
        let number = held.total;
        match held.commands.iter_mut().find(|one| one.kind == kind) {
            Some(one) => {
                one.count += 1;
                (one.last, one.detail, one.secured) = (number, detail.clone(), secured);
            }
            None => {
                if held.commands.len() >= KINDS {
                    held.commands.sort_by_key(|one| one.last);
                    held.commands.remove(0);
                }
                held.commands.push(Command {
                    kind: kind.clone(),
                    count: 1,
                    last: number,
                    detail: detail.clone(),
                    secured,
                });
            }
        }
        if held.recent.len() >= RECENT {
            held.recent.remove(0);
        }
        held.recent.push((number, kind, detail));
    }

    /// The bridge, as the client starts one: a thread of this process.
    pub fn start(&self) -> Link {
        let pipes = || Ok::<_, std::io::Error>((std::io::pipe()?, std::io::pipe()?));
        let Ok(((from_app, to_bridge), (from_bridge, to_app))) = pipes() else {
            // One that ended at once.
            return Link {
                reader: Box::new(std::io::empty()),
                writer: Box::new(std::io::sink()),
                stop: Box::new(|| ()),
            };
        };
        let out: Out = Arc::new(Mutex::new(Some(to_app)));
        lock(&self.0).out = Some(out.clone());
        let stopped = Arc::new(AtomicBool::new(false));
        let (bridge, flag) = (self.clone(), stopped.clone());
        std::thread::spawn(move || bridge.serve(BufReader::new(from_app), &out, &flag));
        let input = Arc::new(Mutex::new(Some(to_bridge)));
        let closer = input.clone();
        Link {
            reader: Box::new(BufReader::new(from_bridge)),
            writer: Box::new(Shared(input)),
            stop: Box::new(move || {
                stopped.store(true, Ordering::SeqCst);
                lock(&closer).take();
            }),
        }
    }

    fn serve(&self, reader: BufReader<PipeReader>, out: &Out, stopped: &AtomicBool) {
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let answer = |result: Value| {
                let result = json!({ "type": "response", "id": message["id"], "result": result });
                send(out, &result);
            };
            let params = &message["params"];
            match message["method"].as_str().unwrap_or_default() {
                "hello" => answer(json!({
                    "protocol": 1, "minor": 0, "bridge": "pretend", "bridge_version": "pretend", "plugin_loaded": true,
                    "plugin_version": "", "plugin_expected": "", "plugin_compatible": true, "plugin_error": "",
                    // A print is offered, and refused as it is begun.
                    "methods": client::NEEDED,
                    "events": ["local_connect", "local_message"],
                })),
                "bye" => {
                    answer(json!({}));
                    break;
                }
                "connect_printer" => {
                    answer(json!({ "ret": 0 }));
                    let there = (self.loaded()).is_some_and(|one| params["dev_id"] == one.dev_id);
                    let (status, why) = if there {
                        (0, "")
                    } else {
                        (1, "only the pretend printer is reached in a test copy")
                    };
                    let connected =
                        json!({ "status": status, "dev_id": params["dev_id"], "msg": why });
                    send(out, &event("local_connect", connected));
                }
                "disconnect_printer" => answer(json!({ "ret": 0 })),
                "send_message_to_printer" => {
                    let sent: Value =
                        serde_json::from_str(params["json"].as_str().unwrap_or_default())
                            .unwrap_or_default();
                    self.note(&sent);
                    answer(json!({ "ret": 0 }));
                    // What the app asks to know is told; nothing else is done.
                    if sent["pushing"]["command"] == "pushall" {
                        self.push();
                    }
                    if let (true, Some(sample)) =
                        (sent["info"]["command"] == "get_version", self.loaded())
                    {
                        let version = json!({ "info": {
                            "command": "get_version", "sequence_id": "1", "result": "success",
                            "module": [{ "name": "ota", "hw_ver": "OTA", "sw_ver": "99.00.00.00", "sn": sample.dev_id }],
                        } });
                        send(out, &said(sample, &version));
                    }
                }
                method => {
                    crate::test_mode::refuse(&format!("the UltraNet bridge's {method}"));
                    self.note(&json!({ "bridge": { "command": method } }));
                    let error =
                        json!({ "code": -32601, "message": "not in a test copy's pretend bridge" });
                    send(
                        out,
                        &json!({ "type": "response", "id": message["id"], "error": error }),
                    );
                }
            }
        }
        lock(out).take();
    }
}

struct Shared(Out);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match lock(&self.0).as_mut() {
            Some(pipe) => pipe.write(bytes),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn event(name: &str, params: Value) -> Value {
    json!({ "type": "event", "event": name, "params": params })
}

fn said(sample: &Sample, message: &Value) -> Value {
    event(
        "local_message",
        json!({ "dev_id": sample.dev_id, "msg": message.to_string() }),
    )
}

fn send(out: &Out, message: &Value) {
    let mut line = message.to_string();
    line.push('\n');
    if let Some(pipe) = lock(out).as_mut() {
        let _ = pipe.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_laid_over_the_last() {
        let mut held = first_report(sample("x1c").unwrap());
        let more = json!({ "ams": { "ams": [{ "id": "0", "tray": [{ "id": "2", "tray_type": "ABS" }] }] }, "mc_percent": 5 });
        merge(&mut held, more);
        let trays = held["ams"]["ams"][0]["tray"].as_array().unwrap();
        assert_eq!(trays.len(), 4);
        assert_eq!(trays[2]["tray_type"], "ABS");
        assert_eq!(trays[2]["tray_info_idx"], "GFG99");
        assert_eq!(held["mc_percent"], 5);
    }

    #[test]
    fn a_report_brings_no_address() {
        let report = json!({ "print": {
            "msg": 1, "net": { "ip": 1 }, "ipcam": { "rtsp_url": "x", "mode": "a" }, "url": "https://example.com", "list": ["http://a", "b"],
        } });
        let (print, dropped) = check(&report).unwrap();
        assert_eq!(print, json!({ "ipcam": { "mode": "a" }, "list": ["b"] }));
        assert_eq!(
            dropped,
            [
                "print.net",
                "print.ipcam.rtsp_url",
                "print.list[0]",
                "print.url"
            ]
        );
        for wrong in [
            json!({}),
            json!({ "print": 1 }),
            json!({ "print": {}, "info": {} }),
            json!({ "print": { "command": "stop" } }),
        ] {
            assert!(check(&wrong).is_err(), "{wrong}");
        }
        assert!(check(&json!({ "print": { "a": "x".repeat(MOST) } })).is_err());
    }

    #[test]
    fn a_command_is_noted_by_its_harmless_fields() {
        let printer = Pretend::default();
        printer.load(sample("a1").unwrap());
        printer.note(
            &json!({ "print": { "command": "gcode_line", "param": "M140 S60\n", "user_id": "1" } }),
        );
        printer.note(&json!({ "print": { "command": "ams_filament_setting", "tray_type": "PLA", "secret": "x" } }));
        printer.note(&json!({ "print": { "command": "gcode_line", "param": "M140 S0\n" } }));
        printer.note(&json!({ "a": 1 }));
        let told = printer.commands();
        assert_eq!(told["commands_total"], 4);
        assert_eq!(
            told["commands"][1],
            json!({ "would_have_sent": "print/gcode_line", "count": 2, "last": 3, "detail": { "param": "M140 S0\n" } })
        );
        assert_eq!(told["commands"][2]["detail"], json!({ "tray_type": "PLA" }));
        assert_eq!(told["recent"][0]["would_have_sent"], "(unnamed command)");
        assert!(!told.to_string().contains("user_id"));
    }
}
