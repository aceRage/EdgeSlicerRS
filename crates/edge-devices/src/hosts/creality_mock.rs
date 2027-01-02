//! A Creality printer on 127.0.0.1, HTTP on one port and the WebSocket on
//! another: a K3 with a CFS Nano as the reference's tests have one
//! (`printhost_devices_tests.cpp`), its state as the notes that
//! `super::creality` names describe a K2's.

use std::{
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};
use tungstenite::Message;

use super::mock::Printer;

/// Where the mock K3 says it keeps its files.
pub const FOLDER: &str = "/mnt/SDCARD/cxsw/printer_data/gcodes";

/// What the mock is and does; a test changes it as it goes.
#[derive(Clone, Debug)]
pub struct State {
    pub info: Value,
    /// What it says to everyone, and to `ReqPrinterPara`.
    pub para: Value,
    /// `boxsInfo`, `nozzleState`, ... by the name they are asked for.
    pub parts: Value,
    pub files: Vec<String>,
    /// How many questions for the list go by before a new file is in it;
    /// none: it never is.
    pub lists_after: Option<u32>,
    /// The list in its older form.
    pub older: bool,
    /// Whether a start makes it print.
    pub starts: bool,
    /// The number of an error it shows once it is told to start.
    pub fails: i64,
    /// Says this instead of JSON to everything.
    pub garbage: Option<String>,
    /// The commands it takes and does nothing of ("pause", "lightSw", ...).
    pub ignores: Vec<&'static str>,
    /// How many more questions it says it homes for.
    pub homes: u32,
    /// Hangs up on whoever asks.
    pub hangs_up: bool,
    /// The messages it was sent, "ok" to a heartbeat too.
    pub told: Vec<Value>,
    pub asked: u32,
    pub new: Option<String>,
}

fn holds(id: u32, vendor: &str, kind: &str, name: &str, color: &str) -> Value {
    json!({ "id": id, "state": 1, "vendor": vendor, "type": kind, "name": name, "color": color })
}

/// A K3 that stands by, its CFS Nano with three of four slots filled, two
/// nozzles of 0.4 mm and two of 0.6.
pub fn k3() -> State {
    let nozzle = |id: u32, size: Value| json!({ "id": id, "diameter": size, "flow": 0 });
    let from = |id: u32, slot: u32| json!({ "id": id, "state": 1, "temperature": 28, "targetTemp": 0, "filamentSource": { "boxId": 1, "slotId": slot } });
    State {
        info: json!({ "model": "F039", "mac": "020000000001" }),
        para: json!({
            "state": 0, "printFileName": "", "printProgress": 0, "printLeftTime": 0,
            "withSelfTest": 0, "err": { "errcode": 0, "key": 0, "value": "" },
            "deviceState": 0, "bedTemp0": "27.5", "targetBedTemp0": 0, "maxBedTemp": 120, "boxTemp": 26,
            "modelFanPct": 0, "caseFanPct": 0, "auxiliaryFanPct": 0, "curFeedratePct": 100, "lightSw": 1,
            "layer": 0, "TotalLayer": 0,
        }),
        parts: json!({
            "boxsInfo": { "materialBoxs": [
                { "id": 0, "state": 1, "type": 1, "materials": [holds(0, "Creality", "PLA", "PLA", "#0FF0000")] },
                { "id": 1, "materialBoxName": "MF049", "state": 1, "type": 0, "materials": [
                    holds(0, "Creality", "PLA", "Hyper PLA", "#0ff1e1e"),
                    holds(1, "Generic", "PLA", "Generic PLA", "#02e54dd"),
                    holds(2, "Generic", "PETG", "Generic PETG", "#0ffffff"),
                ] },
            ] },
            "nozzleState": { "selected": 0, "nozzles": [from(1, 0), from(2, 1), from(3, 2), from(4, 3)] },
            "nozzleList": { "nozzles": [nozzle(1, json!(0.4)), nozzle(2, json!(0.4)), nozzle(3, json!("0.4")), nozzle(4, json!(0.4))] },
            "nozzleFilament": [
                { "id": 1, "sources": [{ "boxId": 1, "slotId": 0 }] },
                { "id": 2, "sources": [{ "boxId": 1, "slotId": 1 }] },
                { "id": 3, "sources": [{ "boxId": 1, "slotId": 2 }] },
                { "id": 4, "sources": [{ "boxId": 1, "slotId": 3 }] },
            ],
        }),
        files: vec!["Old bracket.gcode".into()],
        lists_after: Some(1),
        older: false,
        starts: true,
        fails: 0,
        garbage: None,
        ignores: Vec::new(),
        homes: 0,
        hangs_up: false,
        told: Vec::new(),
        asked: 0,
        new: None,
    }
}

/// A K2 Plus with the same CFS and its spool holder; one nozzle, and a
/// chamber that is heated.
pub fn k2_plus() -> State {
    let mut state = k3();
    for (key, value) in [
        ("nozzleTemp", 29),
        ("targetNozzleTemp", 0),
        ("maxNozzleTemp", 350),
        ("targetBoxTemp", 0),
        ("maxBoxTemp", 60),
    ] {
        state.para[key] = json!(value);
    }
    for key in ["nozzleState", "nozzleList", "nozzleFilament"] {
        state.parts.as_object_mut().unwrap().remove(key);
    }
    state.info["model"] = json!("F008");
    state.parts["boxsInfo"]["materialBoxs"][1]["model"] = json!("MF003");
    state
}

/// The same at a print of 120 layers.
pub fn printing(mut state: State) -> State {
    for (key, value) in [
        ("state", json!(1)),
        ("printFileName", json!(format!("{FOLDER}/Gear.gcode"))),
        ("printProgress", json!(42)),
        ("printLeftTime", json!(4210)),
        ("layer", json!(41)),
        ("TotalLayer", json!(120)),
        ("bedTemp0", json!("60.2")),
        ("targetBedTemp0", json!(60)),
        ("modelFanPct", json!(70)),
    ] {
        state.para[key] = value;
    }
    if let Some(first) = state.parts.pointer_mut("/nozzleState/nozzles/0") {
        first["temperature"] = json!(219);
        first["targetTemp"] = json!(220);
    }
    if let Some(box_one) = state.parts.pointer_mut("/boxsInfo/materialBoxs/1") {
        box_one["humidity"] = json!(35);
        box_one["temp"] = json!(28);
        box_one["materials"][0]["selected"] = json!(1);
        box_one["materials"][0]["percent"] = json!(64);
    }
    state
}

/// A K3 without a CFS: four spool holders, two of them filled.
pub fn k3_holders() -> State {
    let mut state = k3();
    let holder = |id: u32, color: &str| json!({ "id": id, "state": 1, "type": 1, "materials": [holds(0, "Creality", "PLA", "PLA", color)] });
    state.parts["boxsInfo"]["materialBoxs"] =
        json!([holder(1, "#F82D29"), holder(2, "#2E54DD"), { "id": 3, "state": 0, "type": 1 }]);
    state
}

fn list(state: &State) -> Value {
    if state.older {
        let all: Vec<String> = (state.files.iter())
            .map(|name| format!("{FOLDER}:{name}:123:0:1700000000;"))
            .collect();
        return json!({ "retGcodeFileInfo": { "fileInfo": all.concat() } });
    }
    let all: Vec<Value> = (state.files.iter())
        .map(|name| json!({ "name": name, "path": format!("{FOLDER}/{name}"), "file_size": 123 }))
        .collect();
    json!({ "retGcodeFileInfo2": all })
}

/// What it says to one message.
fn answers(state: &mut State, message: &Value) -> Vec<Value> {
    let params = &message["params"];
    let mut out = Vec::new();
    if message["method"] == "get" {
        for key in params.as_object().into_iter().flat_map(|all| all.keys()) {
            match key.as_str() {
                "ReqPrinterPara" => {
                    let homes = json!(if state.homes > 0 { 7 } else { 0 });
                    if let Some(now) = state.para.get_mut("deviceState") {
                        *now = homes;
                    }
                    state.homes = state.homes.saturating_sub(1);
                    out.push(state.para.clone());
                }
                "reqGcodeFile" => {
                    state.asked += 1;
                    if state.lists_after.is_some_and(|after| state.asked > after)
                        && let Some(new) = state.new.take()
                    {
                        state.files.insert(0, new);
                    }
                    out.push(list(state));
                }
                key => {
                    if let Some(part) = state.parts.get(key) {
                        out.push(json!({ key: part }));
                    }
                }
            }
        }
        return out;
    }
    for (key, value) in params.as_object().into_iter().flatten() {
        if state.ignores.contains(&key.as_str()) {
            continue;
        }
        let is = |one: i64| *value == json!(one);
        let now = match key.as_str() {
            "pause" => ("state", json!(if is(1) { 5 } else { 1 })),
            "stop" => ("state", json!(4)),
            "lightSw" => ("lightSw", value.clone()),
            "setFeedratePct" => ("curFeedratePct", value.clone()),
            "nozzleTempControl" => ("targetNozzleTemp", value.clone()),
            "boxTempControl" => ("targetBoxTemp", value.clone()),
            "bedTempControl" => ("targetBedTemp0", value["val"].clone()),
            "autohome" => {
                state.homes = 3;
                continue;
            }
            _ => continue,
        };
        state.para[now.0] = now.1;
    }
    let path = (params["opGcodeFile"].as_str())
        .and_then(|told| told.strip_prefix("printprt:"))
        .or(params["multiColorPrint"]["gcode"].as_str());
    if let Some(path) = path {
        if state.fails != 0 {
            state.para["err"]["errcode"] = json!(state.fails);
        } else if state.starts {
            state.para["state"] = json!(1);
            state.para["printFileName"] = json!(path);
            state.para["printLeftTime"] = json!(3600);
        }
    }
    out
}

/// The two halves of a pretend printer.
pub struct Mock {
    pub http: Printer,
    pub socket_port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn speak(stream: std::net::TcpStream, state: &Mutex<State>, stop: &AtomicBool) {
    let _ = stream.set_nonblocking(false);
    let Ok(mut socket) = tungstenite::accept(stream) else {
        return;
    };
    let _ = (socket.get_ref()).set_read_timeout(Some(Duration::from_millis(50)));
    let first = {
        let state = state.lock().unwrap();
        vec![
            r#"{"ModeCode":"heart_beat"}"#.to_owned(),
            state.para.to_string(),
        ]
    };
    for text in first {
        let _ = socket.send(Message::text(text));
    }
    while !stop.load(Ordering::Relaxed) {
        let text = match socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => return,
            Ok(_) => continue,
            Err(tungstenite::Error::Io(io))
                if matches!(
                    io.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return,
        };
        let message = serde_json::from_str(text.as_str()).unwrap_or_else(|_| json!(text.as_str()));
        let said = {
            let mut state = state.lock().unwrap();
            state.told.push(message.clone());
            if state.hangs_up {
                return;
            }
            match &state.garbage {
                Some(garbage) => vec![garbage.clone()],
                None => (answers(&mut state, &message).iter())
                    .map(Value::to_string)
                    .collect(),
            }
        };
        for text in said {
            let _ = socket.send(Message::text(text));
        }
    }
}

/// The printer, and what it is now; its WebSocket on `port`, 0 for any.
pub fn creality_on(state: State, port: u16) -> (Mock, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(state));
    let now = state.clone();
    let http = Printer::start(
        Box::new(move |got, _| {
            let mut state = now.lock().unwrap();
            if got.url == "/info" {
                return match &state.garbage {
                    Some(garbage) => (200, garbage.clone()),
                    None => (200, state.info.to_string()),
                };
            }
            if got.method == "POST" && got.url.starts_with("/upload/") {
                let name = (got.form().into_iter())
                    .find_map(|(field, name, _)| name.filter(|_| field == "file"));
                state.new = name;
                state.asked = 0;
                return (200, json!({ "code": 200, "message": "OK" }).to_string());
            }
            (404, "404 Not Found".into())
        }),
        None,
    );
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("a port on 127.0.0.1");
    let socket_port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (now, stopped) = (state.clone(), stop.clone());
    std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            let Ok((stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let (now, stopped) = (now.clone(), stopped.clone());
            std::thread::spawn(move || speak(stream, &now, &stopped));
        }
    });
    let mock = Mock {
        http,
        socket_port,
        stop,
    };
    (mock, state)
}

pub fn creality(state: State) -> (Mock, Arc<Mutex<State>>) {
    creality_on(state, 0)
}

/// The bytes a printer answers the search with: its services, one of them
/// `service` ("_Creality-0000001A2B._udp.local").
pub fn nearby(service: &str) -> Vec<u8> {
    let named = |name: &str| {
        let mut out = Vec::new();
        for label in name.split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    };
    let mut packet = vec![0, 0, 0x84, 0, 0, 0, 0, 2, 0, 0, 0, 0];
    for (at, one) in ["_http._tcp.local", service].iter().enumerate() {
        // The second time the name is where it was first.
        match at {
            0 => packet.extend(named("_services._dns-sd._udp.local")),
            _ => packet.extend([0xC0, 12]),
        }
        packet.extend([0, 12, 0, 1, 0, 0, 0, 10]);
        let data = named(one);
        packet.extend((data.len() as u16).to_be_bytes());
        packet.extend(data);
    }
    packet
}
