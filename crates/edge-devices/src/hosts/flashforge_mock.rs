//! A Flashforge printer on 127.0.0.1, as the notes `super::flashforge` names
//! describe one: serial number and check code with every question, LAN-only
//! mode, a busy printer, "Success" for a command it does not know.

use std::{
    net::UdpSocket,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};

use super::mock::{Got, Printer};

/// What opens the mock.
pub const SERIAL: &str = "SNMOCK0000001";
pub const CODE: &str = "0f1e2d3c";

/// What the mock is and does; a test changes it as it goes.
#[derive(Clone, Debug)]
pub struct State {
    /// The `detail` it answers.
    pub detail: Value,
    pub lan: bool,
    /// Commands by their `cmd` that are answered "Success" and not done.
    pub ignored: Vec<String>,
    /// Answers this instead of JSON to everything.
    pub garbage: Option<String>,
    /// Whether a start makes it heat.
    pub starts: bool,
    pub files: Vec<String>,
    /// The commands it was told: `cmd` and `args`.
    pub told: Vec<(String, Value)>,
}

/// A Creator 5 Pro that stands by, with three slots filled.
pub fn creator_5_pro() -> State {
    let slot = |id: u32, name: &str, color: &str| json!({ "slotId": id, "hasFilament": !name.is_empty(), "materialName": name, "materialColor": color });
    State {
        detail: json!({
            "name": "Mock Creator", "model": "Creator 5 Pro", "pid": "0x29",
            "firmwareVersion": "1.9.8", "status": "ready", "errorCode": "",
            "nozzleCnt": 4, "nozzleModel": "0.4mm",
            "nozzleTemps": [27.0, 26.5, 26.0, 26.2], "nozzleTargetTemps": [0, 0, 0, 0],
            "leftTemp": 0, "rightTemp": 0,
            "platTemp": 25.4, "platTargetTemp": 0.0,
            "chamberTemp": 24, "chamberTargetTemp": 0,
            "chamberFanSpeed": 0, "coolingFanSpeed": 0,
            "printSpeedAdjust": 100, "currentPrintSpeed": 0,
            "lightStatus": "open", "doorStatus": "close",
            "printFileName": "", "printFileThumbUrl": "",
            "printLayer": 0, "targetPrintLayer": 0,
            "printProgress": 0.0, "estimatedTime": 0.0, "printDuration": 0,
            "cameraStreamUrl": "",
            "matlStationInfo": {
                "currentSlot": 0, "currentLoadSlot": 0, "slotCnt": 4,
                "slotInfos": [
                    slot(1, "PLA", "#F82D29"),
                    slot(2, "PLA", "#2E54DD"),
                    slot(3, "PETG", "#1B1B1B"),
                    slot(4, "", ""),
                ],
            },
        }),
        lan: true,
        ignored: Vec::new(),
        garbage: None,
        starts: true,
        files: vec!["Gear.gcode.3mf".into(), "Old bracket.gcode".into()],
        told: Vec::new(),
    }
}

fn said(code: i64, message: &str) -> String {
    json!({ "code": code, "message": message }).to_string()
}

fn refused(state: &State, serial: &str, code: &str) -> Option<String> {
    if serial != SERIAL {
        return Some(said(1, "SN is different"));
    }
    if code != CODE {
        return Some(said(1, "Access code is different"));
    }
    state.garbage.clone()
}

fn busy(state: &State) -> bool {
    !matches!(
        state.detail["status"].as_str(),
        Some("ready" | "completed" | "cancel")
    )
}

fn start(state: &mut State, name: &str) {
    if state.starts {
        state.detail["status"] = json!("heating");
        state.detail["printFileName"] = json!(name);
    }
}

fn answer(state: &mut State, got: &Got) -> String {
    if !state.lan {
        return said(-2, "Lan mode error");
    }
    if got.url == "/uploadGcode" {
        if busy(state) {
            return said(2, "Printer is busy");
        }
        let header = |name: &str| got.header(name).unwrap_or_default().to_owned();
        if let Some(refused) = refused(state, &header("serialNumber"), &header("checkCode")) {
            return refused;
        }
        let Some((_, Some(name), _)) = got
            .form()
            .into_iter()
            .find(|(field, _, _)| field == "gcodeFile")
        else {
            return said(-1, "Send file error");
        };
        state.files.insert(0, name.clone());
        if header("printNow") == "true" {
            start(state, &name);
        }
        return said(0, "Success");
    }
    let Ok(body) = serde_json::from_slice::<Value>(&got.body) else {
        return said(-1, "Parameters is error");
    };
    let word = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    if let Some(refused) = refused(state, &word("serialNumber"), &word("checkCode")) {
        return refused;
    }
    match got.url.as_str() {
        "/detail" => json!({ "code": 0, "message": "Success", "detail": state.detail }).to_string(),
        "/control" => {
            let (cmd, args) = (
                body["payload"]["cmd"].as_str().unwrap_or_default(),
                body["payload"]["args"].clone(),
            );
            state.told.push((cmd.to_owned(), args.clone()));
            if !state.ignored.iter().any(|ignored| ignored == cmd) {
                control(&mut state.detail, cmd, &args);
            }
            said(0, "Success")
        }
        "/gcodeList" => {
            json!({ "code": 0, "message": "Success", "gcodeList": state.files }).to_string()
        }
        "/gcodeThumb" => {
            if state.files.contains(&word("fileName")) {
                json!({ "code": 0, "message": "Success", "imageData": super::base64(&super::mock::PNG) })
                    .to_string()
            } else {
                said(3, "File does not exist.")
            }
        }
        "/printGcode" => {
            if busy(state) {
                return said(2, "Printer is Busy.");
            }
            let name = word("fileName");
            if !state.files.contains(&name) {
                return said(3, "File does not exist.");
            }
            if !body["levelingBeforePrint"].is_boolean() {
                return said(-1, "Parameter is error.");
            }
            start(state, &name);
            said(0, "Success")
        }
        _ => "page not found".into(),
    }
}

/// What a command does, as the notes have it.
fn control(detail: &mut Value, cmd: &str, args: &Value) {
    let set = |detail: &mut Value, from: &str, to: &str| match args[from].as_f64() {
        Some(-100.0) => detail[to] = json!(0),
        Some(value) if value >= 0.0 => detail[to] = json!(value),
        _ => {}
    };
    match cmd {
        "temperatureCtl_cmd" => {
            set(detail, "platform", "platTargetTemp");
            set(detail, "chamber", "chamberTargetTemp");
            let four = args["nozzles"].as_array().filter(|all| all.len() == 4);
            for (at, value) in four.into_iter().flatten().enumerate() {
                if value.as_f64().is_some_and(|value| value >= 0.0) {
                    detail["nozzleTargetTemps"][at] = value.clone();
                }
            }
        }
        "printerCtl_cmd" => {
            set(detail, "speed", "printSpeedAdjust");
            set(detail, "chamberFan", "chamberFanSpeed");
            set(detail, "coolingFan", "coolingFanSpeed");
        }
        "lightControl_cmd" => detail["lightStatus"] = args["status"].clone(),
        "jobCtl_cmd" => {
            detail["status"] = json!(match args["action"].as_str() {
                Some("pause") => "pause",
                Some("continue") => "printing",
                Some("cancel") => "cancel",
                _ => return,
            });
        }
        "msConfig_cmd" => {
            let Some(at) = args["slot"].as_u64().filter(|slot| (1..=4).contains(slot)) else {
                return;
            };
            let slot = &mut detail["matlStationInfo"]["slotInfos"][at as usize - 1];
            slot["materialName"] = args["mt"].clone();
            slot["materialColor"] = args["rgb"].clone();
        }
        "stateCtrl_cmd" if args["action"] == "setClearPlatform" => {
            detail["status"] = json!("ready");
        }
        _ => {}
    }
}

/// The printer, and what it is now.
pub fn flashforge(state: State) -> (Printer, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(state));
    let now = state.clone();
    let printer = Printer::start(
        Box::new(move |got, _| (200, answer(&mut now.lock().unwrap(), got))),
        None,
    );
    (printer, state)
}

/// The bytes a printer answers the search with.
pub fn nearby(name: &str, serial: &str, pid: u16) -> Vec<u8> {
    let mut answer = vec![0; 276];
    answer[..name.len()].copy_from_slice(name.as_bytes());
    answer[0x84..0x86].copy_from_slice(&8899u16.to_be_bytes());
    answer[0x88..0x8A].copy_from_slice(&pid.to_be_bytes());
    answer[0x8E..0x90].copy_from_slice(&8898u16.to_be_bytes());
    answer[0x92..0x92 + serial.len()].copy_from_slice(serial.as_bytes());
    answer
}

/// Answers a search on 127.0.0.1, each question with every one of
/// `answers`.
pub struct Searched {
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Searched {
    pub fn start(answers: Vec<Vec<u8>>) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("a port on 127.0.0.1");
        let port = socket.local_addr().expect("its address").port();
        let _ = socket.set_read_timeout(Some(Duration::from_millis(50)));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let mut question = [0; 64];
            while !stopped.load(Ordering::Relaxed) {
                if let Ok((_, from)) = socket.recv_from(&mut question) {
                    for answer in &answers {
                        let _ = socket.send_to(answer, from);
                    }
                }
            }
        });
        Self { port, stop }
    }
}

impl Drop for Searched {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
