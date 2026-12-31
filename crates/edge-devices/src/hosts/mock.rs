//! Printers that are not there: an HTTP server and a websocket on
//! 127.0.0.1, each on a port the system picks, answering as a script
//! says and keeping what they were sent. For the tests only; nothing here
//! reaches the network.

use std::{
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use serde_json::Value;
use tungstenite::Message;

/// Whether an error says that nothing answered at a port nothing listens
/// on. Which words it has is the system's: the Mac refuses the connection
/// at once, Windows may still be trying when a short timeout is over.
pub fn nothing_answered(error: &str) -> bool {
    error.contains("Could not connect to the printer") || error.contains(super::TIMED_OUT)
}

/// One request as the mock received it.
#[derive(Clone, Debug)]
pub struct Got {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Got {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The parts of a multipart form: name, file name, bytes.
    pub fn form(&self) -> Vec<(String, Option<String>, Vec<u8>)> {
        let kind = self.header("Content-Type").unwrap_or_default();
        let boundary = kind.split("boundary=").nth(1).expect("a multipart form");
        let marker = format!("--{boundary}");
        let mut parts = Vec::new();
        let body = &self.body;
        let mut at = find(body, marker.as_bytes(), 0).expect("a first boundary");
        loop {
            at += marker.len();
            if body[at..].starts_with(b"--") {
                break;
            }
            at += 2; // \r\n
            let head_end = find(body, b"\r\n\r\n", at).expect("a part's head");
            let head = String::from_utf8_lossy(&body[at..head_end]).into_owned();
            let start = head_end + 4;
            let next = find(body, format!("\r\n{marker}").as_bytes(), start).expect("a part's end");
            let quoted = |key: &str| {
                head.split(&format!("{key}=\""))
                    .nth(1)
                    .and_then(|rest| rest.split('"').next())
                    .map(str::to_owned)
            };
            parts.push((
                quoted(" name")
                    .or_else(|| quoted("name"))
                    .unwrap_or_default(),
                quoted("filename"),
                body[start..next].to_vec(),
            ));
            at = next + 2;
        }
        parts
    }

    /// A form's field as text.
    pub fn field(&self, name: &str) -> Option<String> {
        self.form()
            .into_iter()
            .find(|(key, _, _)| key == name)
            .map(|(_, _, bytes)| String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

/// A body that starts with this is bytes, written as hex after it (a
/// picture).
pub const BYTES: &str = "\u{0}bytes:";

/// `bytes` as a body the mock writes as they are.
pub fn bytes_body(bytes: &[u8]) -> String {
    let mut text = BYTES.to_owned();
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// A small PNG's first bytes (the signature and an IHDR's start): enough
/// to be taken for a picture.
pub const PNG: [u8; 16] = [
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R',
];

/// What the mock answers: status and body.
pub type Script = dyn Fn(&Got, &[Got]) -> (u16, String) + Send + Sync;

/// An HTTP printer on 127.0.0.1.
pub struct Printer {
    pub port: u16,
    pub got: Arc<Mutex<Vec<Got>>>,
    stop: Arc<AtomicBool>,
}

impl Printer {
    /// `script` is given each request and those before it. `slow` waits
    /// that long before reading a request's body (to see a cancel).
    pub fn start(script: Box<Script>, slow: Option<Duration>) -> Self {
        Self::with_socket(script, slow, None)
    }

    /// With a websocket at the same port, as Moonraker has (`/websocket`):
    /// each message is answered as `says` says, on a thread of its own.
    pub fn with_socket(
        script: Box<Script>,
        slow: Option<Duration>,
        says: Option<Arc<Says>>,
    ) -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a port on 127.0.0.1");
        let port = server.server_addr().to_ip().expect("an IP address").port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (kept, stopped) = (got.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let Ok(Some(mut request)) = server.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                if let Some(wait) = slow {
                    std::thread::sleep(wait);
                }
                let mut body = Vec::new();
                // A websocket's request has no body: what follows is its own.
                if request.url() != "/websocket" {
                    let _ = request.as_reader().read_to_end(&mut body);
                }
                let one = Got {
                    method: request.method().to_string(),
                    url: request.url().to_owned(),
                    headers: request
                        .headers()
                        .iter()
                        .map(|header| (header.field.to_string(), header.value.to_string()))
                        .collect(),
                    body,
                };
                if one.url == "/websocket"
                    && let Some(says) = says.clone()
                {
                    let key = one
                        .header("Sec-WebSocket-Key")
                        .unwrap_or_default()
                        .to_owned();
                    let before = kept.lock().unwrap().clone();
                    // The key is wanted here as anywhere.
                    let (status, text) = script(&one, &before);
                    kept.lock().unwrap().push(one);
                    if status == 401 {
                        let _ = request
                            .respond(tiny_http::Response::from_string(text).with_status_code(401));
                    } else {
                        std::thread::spawn(move || upgraded(request, &key, &*says));
                    }
                    continue;
                }
                let before = kept.lock().unwrap().clone();
                let (status, text) = script(&one, &before);
                kept.lock().unwrap().push(one);
                let _ = match text.strip_prefix(BYTES) {
                    Some(hex) => {
                        let bytes: Vec<u8> = (0..hex.len() / 2)
                            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
                            .collect();
                        request
                            .respond(tiny_http::Response::from_data(bytes).with_status_code(status))
                    }
                    None => request
                        .respond(tiny_http::Response::from_string(text).with_status_code(status)),
                };
            }
        });
        Self { port, got, stop }
    }

    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    /// The paths asked for, in order, with their methods.
    pub fn asked(&self) -> Vec<String> {
        self.got()
            .iter()
            .map(|got| format!("{} {}", got.method, got.url))
            .collect()
    }
}

impl Drop for Printer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The websocket a request asked for, until its other end closes it.
fn upgraded(request: tiny_http::Request, key: &str, says: &Says) {
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let header = |name: &str, value: &str| {
        tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
    };
    let answer = tiny_http::Response::empty(101)
        .with_header(header("Upgrade", "websocket"))
        .with_header(header("Connection", "Upgrade"))
        .with_header(header("Sec-WebSocket-Accept", &accept));
    let stream = request.upgrade("websocket", answer);
    let role = tungstenite::protocol::Role::Server;
    let mut socket = tungstenite::WebSocket::from_raw_socket(stream, role, None);
    let mut count = 0;
    while let Ok(message) = socket.read() {
        let Message::Text(text) = message else {
            continue;
        };
        let message = serde_json::from_str(text.as_str()).unwrap_or_default();
        // Moonraker tells everyone its notifications in between.
        let told = serde_json::json!({ "jsonrpc": "2.0", "method": "notify_proc_stat_update", "params": [{}] });
        let _ = socket.send(Message::text(told.to_string()));
        if let Some(answer) = says(&message, count) {
            let _ = socket.send(Message::text(answer.to_string()));
        }
        count += 1;
    }
}

/// A port that takes a connection and never answers: a printer that
/// hangs.
pub struct Silent {
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Silent {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port on 127.0.0.1");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while !stopped.load(Ordering::Relaxed) {
                if let Ok((stream, _)) = listener.accept() {
                    held.push(stream);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Self { port, stop }
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the websocket answers each message with: none for silence.
pub type Says = dyn Fn(&Value, usize) -> Option<Value> + Send + Sync;

/// The Centauri Carbon's websocket on 127.0.0.1: one connection at a
/// time, each message read as JSON and answered as `says` says (given the
/// message and how many came before it, on every connection).
pub struct Socket {
    pub port: u16,
    pub got: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
}

impl Socket {
    pub fn start(says: Box<Says>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port on 127.0.0.1");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (kept, stopped) = (got.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let Ok(mut socket) = tungstenite::accept(stream) else {
                    continue;
                };
                socket
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_millis(100)))
                    .unwrap();
                while !stopped.load(Ordering::Relaxed) {
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            let message: Value =
                                serde_json::from_str(text.as_str()).unwrap_or_default();
                            let count = kept.lock().unwrap().len();
                            kept.lock().unwrap().push(message.clone());
                            if let Some(answer) = says(&message, count) {
                                let _ = socket.send(Message::text(answer.to_string()));
                            }
                        }
                        Ok(Message::Close(_)) => break,
                        Ok(_) => {}
                        Err(tungstenite::Error::Io(io))
                            if matches!(
                                io.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                    }
                }
            }
        });
        Self { port, got, stop }
    }

    pub fn got(&self) -> Vec<Value> {
        self.got.lock().unwrap().clone()
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A G-code file of `size` bytes, every byte telling where it is.
pub fn gcode(size: usize) -> Arc<Vec<u8>> {
    let mut text = Vec::with_capacity(size);
    let mut line = 0u64;
    while text.len() < size {
        text.extend_from_slice(format!("G1 X{} Y{} ; {line}\n", line % 200, line % 190).as_bytes());
        line += 1;
    }
    text.truncate(size);
    Arc::new(text)
}

/// How the mock U1 behaves.
#[derive(Clone, Debug)]
pub struct U1Setup {
    /// `print_stats.state` before anything is started.
    pub state: &'static str,
    /// What each toolhead holds: type, `RRGGBBAA`, loaded.
    pub toolheads: Vec<(&'static str, &'static str, bool)>,
    /// The nozzle of each toolhead: its diameter (0: not reported) and its
    /// flow (empty: not reported).
    pub nozzles: [(f64, &'static str); 4],
    /// The key it wants (`X-Api-Key`), if any.
    pub key: Option<&'static str>,
    pub login_required: bool,
    /// Refuse the toolhead map, or the start.
    pub refuse_script: bool,
    pub refuse_start: bool,
    /// Status queries a started print takes to finish.
    pub steps: u64,
    /// `printer/objects/list` (a U1's, unless a test gives another
    /// Klipper's) and its webcam: (service, stream URL).
    pub objects: Vec<&'static str>,
    pub webcam: Option<(&'static str, &'static str)>,
    /// How its own firmware's camera behaves.
    pub camera: Camera,
}

/// A U1's camera under its own firmware (`device::u1_camera`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Camera {
    /// A new picture each time one is fetched.
    Live,
    /// The same picture for ever.
    Still,
    /// It starts, and no picture is there.
    Missing,
    /// It starts, and what is there is no picture.
    NoPicture,
    /// It names an encrypted picture.
    Encrypted,
    /// It does not start, and says why.
    Refused,
    /// The firmware has no such call.
    Unknown,
    /// Nothing is answered.
    Silent,
}

/// A picture by its first bytes, and a number that makes it another.
pub fn jpeg(number: u64) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
    bytes.extend(number.to_be_bytes());
    bytes
}

/// A U1's objects, as the reference queries them (SnapmakerLan.cpp l.803).
pub const U1_OBJECTS: [&str; 15] = [
    "print_stats",
    "display_status",
    "virtual_sdcard",
    "heater_bed",
    "extruder",
    "extruder1",
    "extruder2",
    "extruder3",
    "print_task_config",
    "gcode_move",
    "toolhead",
    "fan",
    "led cavity_led",
    "fan_generic cavity_fan",
    "configfile",
];

impl Default for U1Setup {
    fn default() -> Self {
        Self {
            state: "standby",
            toolheads: vec![
                ("PLA", "FF0000FF", true),
                ("PETG", "00FF00FF", true),
                ("PLA", "0000FFFF", true),
                ("", "", false),
            ],
            nozzles: [(0.4, ""); 4],
            key: None,
            login_required: false,
            refuse_script: false,
            refuse_start: false,
            steps: 4,
            objects: U1_OBJECTS.to_vec(),
            webcam: Some(("webrtc-camerastreamer", "/webcam/webrtc")),
            camera: Camera::Live,
        }
    }
}

/// What the mock U1 has been through.
#[derive(Debug, Default)]
pub struct U1State {
    pub state: String,
    /// The toolhead on the carriage (`T<n> A0`, `PARK_EXTRUDER<n>`).
    pub held: Option<usize>,
    /// The file it holds and prints, with its size.
    pub files: Vec<(String, usize)>,
    pub printing: Option<String>,
    /// Status queries since the start.
    pub polls: u64,
    pub scripts: Vec<String>,
    /// What the Device page set: each heater's target, each fan (0..1),
    /// the speed factor, the LED, the homed axes; and the print commands.
    pub targets: std::collections::HashMap<String, f64>,
    pub fans: std::collections::HashMap<String, f64>,
    pub speed_factor: f64,
    pub led: bool,
    pub homed: String,
    pub commands: Vec<String>,
    /// Whether it keeps its camera's picture, the camera's calls it was
    /// sent with their parameters, and the pictures fetched.
    pub monitor: bool,
    pub camera_calls: Vec<(String, Value)>,
    pub pictures: u64,
    /// Its `exclude_object`, where it has one; how many seconds the print
    /// has run; and whether it takes the command and does nothing.
    pub parts: Option<Value>,
    pub ran: Option<f64>,
    pub is_deaf: bool,
    /// A script is kept for later, and answered with this instead.
    pub script_waits: Option<u16>,
}

/// What a U1 answers its camera's calls (`resources/web/flutter_web`: what
/// the page makes of them).
fn camera_answer(u1: &mut U1State, camera: Camera, message: &Value) -> Option<Value> {
    let method = message["method"].as_str().unwrap_or_default().to_owned();
    if camera == Camera::Silent {
        return None;
    }
    let answer = |key: &str, value: Value| {
        Some(serde_json::json!({ "jsonrpc": "2.0", key: value, "id": message["id"] }))
    };
    if camera == Camera::Unknown || !method.starts_with("camera.") {
        return answer(
            "error",
            serde_json::json!({ "code": -32601, "message": "Method not found" }),
        );
    }
    u1.camera_calls
        .push((method.clone(), message["params"].clone()));
    if method == "camera.get_timelapse_instance" {
        // Three films, two to an answer; the last names one elsewhere.
        let film = |n: u64, suffix: &str| {
            serde_json::json!({
                "date_index": n.to_string(), "gcode_name": format!("boat {n}.gcode"), "video_duration": "00:12",
                "video_file_size": 1000 * n, "unix_timestamp_s": 100 * n, "video_local_url_suffix": suffix,
                "thumbnail_base64": if n == 1 { super::base64(&PNG) } else { "<svg/>".into() },
            })
        };
        let films = match message["params"]["page_index"].as_u64() {
            Some(1) => vec![
                film(1, "/files/camera/b oat.mp4"),
                film(2, "/files/camera/two.mp4"),
            ],
            _ => vec![film(3, "http://elsewhere/three.mp4")],
        };
        return answer(
            "result",
            serde_json::json!({ "state": "success", "total_count": 21, "count": films.len(), "instances": films }),
        );
    }
    if method == "camera.stop_monitor" {
        u1.monitor = false;
        return answer("result", serde_json::json!({ "state": "success" }));
    }
    if camera == Camera::Refused {
        return answer(
            "result",
            serde_json::json!({ "state": "error", "message": "camera busy" }),
        );
    }
    u1.monitor = true;
    let name = if camera == Camera::Encrypted {
        "monitor.jpg.enc"
    } else {
        "monitor.jpg"
    };
    answer(
        "result",
        serde_json::json!({ "state": "success", "url": format!("/files/camera/{name}") }),
    )
}

/// What a script the Device page sends does to the mock's state.
fn run_script(u1: &mut U1State, script: &str) {
    let word = |line: &str, key: &str| {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(key))
            .map(str::to_owned)
    };
    for line in script.lines() {
        let number = |key: &str| {
            word(line, key)
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        if line.starts_with("SET_HEATER_TEMPERATURE") {
            let heater = word(line, "HEATER=").unwrap_or_default();
            let object = if heater == "heater_bed" || heater.starts_with("extruder") {
                heater
            } else {
                format!("heater_generic {heater}")
            };
            u1.targets.insert(object, number("TARGET="));
        } else if line.starts_with("M106") {
            u1.fans.insert("fan".into(), number("S") / 255.0);
        } else if line.starts_with("SET_FAN_SPEED") {
            let fan = word(line, "FAN=").unwrap_or_default();
            u1.fans
                .insert(format!("fan_generic {fan}"), number("SPEED="));
        } else if line.starts_with("M220") {
            u1.speed_factor = number("S") / 100.0;
        } else if let Some(name) = line.strip_prefix("EXCLUDE_OBJECT NAME=") {
            // As Klipper: any name is taken.
            if let Some(gone) = (u1.parts.as_mut())
                .filter(|_| !u1.is_deaf)
                .and_then(|parts| parts["excluded_objects"].as_array_mut())
            {
                gone.push(name.to_uppercase().into());
            }
        } else if line.starts_with("SET_LED") {
            u1.led = number("WHITE=") > 0.0;
        } else if line == "G28 X Y" {
            u1.homed = "xy".into();
        } else if line.starts_with("G28") {
            u1.homed = "xyz".into();
        } else if line.starts_with("PARK_EXTRUDER") {
            u1.held = None;
        } else if let Some(head) = line.strip_prefix('T') {
            u1.held = head.split(' ').next().and_then(|n| n.parse().ok());
        }
    }
}

/// A Snapmaker U1 as its Moonraker answers over HTTP, from the
/// reference's own requests (SnapmakerLan.cpp, PrinterStorage.cpp,
/// MoonrakerProgress.hpp): `/server/info`, `/access/info`, the object
/// queries (`print_stats`, `print_task_config`, `extruder*`, `heater_bed`,
/// `virtual_sdcard`, `display_status`), `/server/files/upload`,
/// `/server/files/metadata`, `/server/files/list`, a delete, the macros
/// through `/printer/gcode/script` and `/printer/print/start`. A print
/// started runs through `steps` status queries to "complete".
pub fn u1(setup: U1Setup) -> (Printer, Arc<Mutex<U1State>>) {
    let shared = Arc::new(Mutex::new(U1State {
        state: setup.state.to_owned(),
        speed_factor: 1.0,
        ..U1State::default()
    }));
    let kept = shared.clone();
    let (watched, camera) = (shared.clone(), setup.camera);
    let says = move |message: &Value, _: usize| {
        camera_answer(&mut watched.lock().unwrap(), camera, message)
    };
    let printer = Printer::with_socket(
        Box::new(move |got: &Got, _: &[Got]| {
            let unauthorised = || {
                (
                    401,
                    serde_json::json!({ "error": { "code": 401, "message": "Unauthorized" } })
                        .to_string(),
                )
            };
            if let Some(key) = setup.key
                && got.header("X-Api-Key") != Some(key)
            {
                return unauthorised();
            }
            let mut u1 = kept.lock().unwrap();
            let url = got.url.as_str();
            let (path, query) = url.split_once('?').unwrap_or((url, ""));
            let arg = |name: &str| {
                query.split('&').find_map(|pair| {
                    let (key, value) = pair.split_once('=')?;
                    (key == name).then(|| decode(value))
                })
            };
            let ok = |result: Value| (200, serde_json::json!({ "result": result }).to_string());
            match (got.method.as_str(), path) {
                ("GET", "/server/info") => ok(serde_json::json!({ "klippy_state": "ready" })),
                ("GET", "/machine/system_info") => ok(serde_json::json!({
                    "system_info": { "product_info": { "machine_type": "Snapmaker U1" } },
                })),
                ("GET", "/access/info") => {
                    ok(serde_json::json!({ "login_required": setup.login_required, "trusted": true }))
                }
                ("GET", "/printer/objects/query") => {
                    let mut status = serde_json::Map::new();
                    let total = u1
                        .printing
                        .as_ref()
                        .and_then(|name| u1.files.iter().find(|(n, _)| n == name))
                        .map_or(0, |(_, size)| *size as u64);
                    if query.contains("virtual_sdcard") && u1.printing.is_some() && u1.state == "printing" {
                        u1.polls += 1;
                        if u1.polls >= setup.steps {
                            u1.state = "complete".into();
                        }
                    }
                    let position = if u1.state == "complete" {
                        total + 1
                    } else {
                        total * u1.polls / setup.steps.max(1)
                    };
                    let printing = u1.printing.clone().unwrap_or_default();
                    for object in query.split('&') {
                        let object = decode(object.split('=').next().unwrap_or_default());
                        let object = object.as_str();
                        let value = match object {
                            "print_stats" => serde_json::json!({
                                "state": u1.state, "filename": printing, "total_duration": u1.ran, "print_duration": 60.0 * u1.polls as f64,
                                "message": "", "info": { "current_layer": u1.polls * 10, "total_layer": setup.steps * 10 },
                            }),
                            "exclude_object" if u1.parts.is_some() => u1.parts.clone().unwrap_or_default(),
                            "virtual_sdcard" => serde_json::json!({ "file_position": position, "file_path": format!("/home/lava/printer_data/gcodes/{printing}") }),
                            "display_status" => serde_json::json!({ "progress": 0.0 }),
                            "heater_bed" => {
                                let target = u1.targets.get("heater_bed").copied().unwrap_or(60.0);
                                serde_json::json!({ "temperature": target.max(22.0), "target": target })
                            }
                            "print_task_config" => serde_json::json!({
                                "filament_type": setup.toolheads.iter().map(|t| t.0).collect::<Vec<_>>(),
                                "filament_color_rgba": setup.toolheads.iter().map(|t| t.1).collect::<Vec<_>>(),
                                "filament_exist": setup.toolheads.iter().map(|t| t.2).collect::<Vec<_>>(),
                                // The second toolhead's spool was read by the printer.
                                "filament_edit": [true, false, true, false],
                            }),
                            extruder if extruder.starts_with("extruder") => {
                                let target = u1.targets.get(extruder).copied().unwrap_or(0.0);
                                let at = extruder["extruder".len()..].parse().unwrap_or(0);
                                let (size, flow) = setup.nozzles.get(at).copied().unwrap_or((0.0, ""));
                                let mut said = serde_json::json!({
                                    "temperature": if target > 0.0 { target } else { 25.0 }, "target": target,
                                    "state": if u1.held == Some(at) { "ACTIVATE" } else { "PARKED" },
                                });
                                if size > 0.0 {
                                    said["nozzle_diameter"] = size.into();
                                }
                                if !flow.is_empty() {
                                    said["nozzle_volume_type"] = flow.into();
                                }
                                said
                            }
                            generic if generic.starts_with("heater_generic ") => {
                                let target = u1.targets.get(generic).copied().unwrap_or(0.0);
                                serde_json::json!({ "temperature": if target > 0.0 { target } else { 24.0 }, "target": target })
                            }
                            "fan" => serde_json::json!({ "speed": u1.fans.get("fan").copied().unwrap_or(0.0) }),
                            generic if generic.starts_with("fan_generic ") => serde_json::json!({ "speed": u1.fans.get(generic).copied().unwrap_or(0.0) }),
                            led if led.starts_with("led ") => {
                                let v = if u1.led { 1.0 } else { 0.0 };
                                serde_json::json!({ "color_data": [[0.0, 0.0, 0.0, v]] })
                            }
                            "gcode_move" => serde_json::json!({ "speed_factor": u1.speed_factor }),
                            "toolhead" => serde_json::json!({ "homed_axes": u1.homed, "extruder": "extruder1" }),
                            "configfile" => serde_json::json!({ "settings": {
                                "extruder": { "max_temp": 285.0 }, "heater_bed": { "max_temp": 110.0 },
                                "heater_generic chamber": { "max_temp": 65.0 },
                            } }),
                            _ => continue,
                        };
                        status.insert(object.to_owned(), value);
                    }
                    ok(serde_json::json!({ "status": status }))
                }
                ("POST", "/server/files/upload") => {
                    let form = got.form();
                    let Some((_, Some(name), bytes)) =
                        form.into_iter().find(|(field, _, _)| field == "file")
                    else {
                        return (400, "{}".into());
                    };
                    u1.files.retain(|(n, _)| *n != name);
                    u1.files.push((name.clone(), bytes.len()));
                    (201, serde_json::json!({ "result": { "item": { "path": name } } }).to_string())
                }
                ("GET", "/server/files/metadata") => {
                    let name = arg("filename").unwrap_or_default();
                    match u1.files.iter().find(|(n, _)| *n == name) {
                        Some((_, size)) => {
                            // Two pictures beside the file, as Moonraker
                            // names them: relative to its own folder.
                            let stem = name.rsplit('/').next().unwrap_or_default().trim_end_matches(".gcode");
                            ok(serde_json::json!({
                                "size": size, "gcode_start_byte": 0, "gcode_end_byte": size, "estimated_time": 1200.0,
                                "filament_type": "PLA;PETG;PLA", "layer_height": 0.2, "object_height": 24.5,
                                "nozzle_diameter": 0.4, "layer_count": 122, "slicer": "EdgeSlicer", "slicer_version": "2.4.9",
                                "thumbnails": [
                                    { "width": 32, "height": 32, "size": 900, "relative_path": format!(".thumbs/{stem}-32x32.png") },
                                    { "width": 300, "height": 300, "size": 9000, "relative_path": format!(".thumbs/{stem}-300x300.png") },
                                    { "width": 600, "height": 600, "size": 30000, "relative_path": format!(".thumbs/{stem}-600x600.png") },
                                ],
                            }))
                        }
                        None => (404, serde_json::json!({ "error": { "code": 404, "message": "Metadata not available" } }).to_string()),
                    }
                }
                ("GET", "/server/files/list") => ok(Value::Array(
                    u1.files
                        .iter()
                        .enumerate()
                        .map(|(i, (name, size))| serde_json::json!({ "path": name, "size": size, "modified": 100.0 + i as f64 }))
                        .collect(),
                )),
                ("GET", _) if path.starts_with("/server/files/gcodes/") => {
                    let name = decode(&path["/server/files/gcodes/".len()..]);
                    if name.contains("/.thumbs/") || name.starts_with(".thumbs/") {
                        if name.ends_with("-300x300.png") {
                            (200, bytes_body(&PNG))
                        } else {
                            // Not a picture: never handed to the page.
                            (200, "<html>not a picture</html>".into())
                        }
                    } else {
                        (404, serde_json::json!({ "error": { "code": 404, "message": "File does not exist" } }).to_string())
                    }
                }
                ("DELETE", _) if path.starts_with("/server/files/gcodes/") => {
                    let name = decode(&path["/server/files/gcodes/".len()..]);
                    let before = u1.files.len();
                    u1.files.retain(|(n, _)| *n != name);
                    if u1.files.len() == before {
                        (404, serde_json::json!({ "error": { "code": 404, "message": "File does not exist" } }).to_string())
                    } else {
                        ok(serde_json::json!({ "item": { "path": name } }))
                    }
                }
                ("POST", "/printer/gcode/script") => {
                    if setup.refuse_script {
                        return (400, serde_json::json!({ "error": { "code": 400, "message": "Unknown command" } }).to_string());
                    }
                    let script = arg("script").unwrap_or_default();
                    if let Some(status) = u1.script_waits {
                        u1.scripts.push(script);
                        return (status, "Klippy Request Timed Out".into());
                    }
                    run_script(&mut u1, &script);
                    u1.scripts.push(script);
                    ok(Value::from("ok"))
                }
                ("GET", "/printer/objects/list") => ok(serde_json::json!({ "objects": setup.objects })),
                ("GET", "/server/webcams/list") => ok(serde_json::json!({ "webcams": setup.webcam.iter().map(|(service, url)| serde_json::json!({
                    "name": "cam", "enabled": true, "service": service, "stream_url": url, "snapshot_url": "/webcam/?action=snapshot",
                })).collect::<Vec<_>>() })),
                ("GET", "/webcam/") => (200, "mjpeg".into()),
                ("GET", "/websocket") => (400, "Can \"Upgrade\" only to \"WebSocket\".".into()),
                ("GET", "/server/files/camera/monitor.jpg") if u1.monitor && setup.camera != Camera::Missing => {
                    u1.pictures += 1;
                    match setup.camera {
                        Camera::NoPicture => (200, "<html>not a picture</html>".into()),
                        Camera::Still => (200, bytes_body(&jpeg(7))),
                        _ => (200, bytes_body(&jpeg(u1.pictures))),
                    }
                }
                ("POST", "/printer/print/pause" | "/printer/print/resume" | "/printer/print/cancel") => {
                    let action = path.rsplit('/').next().unwrap_or_default().to_owned();
                    let (from, to) = match action.as_str() {
                        "pause" => ("printing", "paused"),
                        "resume" => ("paused", "printing"),
                        _ => ("", "cancelled"),
                    };
                    if (!from.is_empty() && u1.state != from) || (from.is_empty() && !matches!(u1.state.as_str(), "printing" | "paused")) {
                        return (400, serde_json::json!({ "error": { "code": 400, "message": format!("Cannot {action}: not printing") } }).to_string());
                    }
                    u1.state = to.into();
                    u1.commands.push(action);
                    ok(Value::from("ok"))
                }
                ("POST", "/printer/print/start") => {
                    let name = arg("filename").unwrap_or_default();
                    if setup.refuse_start || !u1.files.iter().any(|(n, _)| *n == name) {
                        return (400, serde_json::json!({ "error": { "code": 400, "message": "Unable to start print" } }).to_string());
                    }
                    if u1.state == "printing" || u1.state == "paused" {
                        return (400, serde_json::json!({ "error": { "code": 400, "message": "Printer is busy" } }).to_string());
                    }
                    u1.state = "printing".into();
                    u1.printing = Some(name);
                    u1.polls = 0;
                    ok(Value::from("ok"))
                }
                _ => (404, serde_json::json!({ "error": { "code": 404, "message": "Not Found" } }).to_string()),
            }
        }),
        None,
        Some(Arc::new(says)),
    );
    (printer, shared)
}

/// Percent-decoding of a query or path part.
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What the mock OctoPrint has been through.
#[derive(Debug, Default)]
pub struct OctoState {
    /// No printer connected to OctoPrint: `api/printer` answers 409.
    pub disconnected: bool,
    pub printing: bool,
    pub paused: bool,
    pub file: String,
    pub files: Vec<(String, u64)>,
    /// tool0, bed targets.
    pub targets: std::collections::HashMap<String, f64>,
    /// Every command it was sent: (path, body).
    pub posts: Vec<(String, Value)>,
}

/// OctoPrint as its REST API answers (1.9): `api/version`, `api/printer`
/// (409 with no printer connected), `api/job`, the commands of
/// `api/job`, `api/printer/tool|bed|chamber|printhead|command`,
/// `api/settings` (a webcam on the same address), `api/files`. Not a
/// Moonraker: `server/info` is 404. 403 without the right key.
pub fn octoprint(key: &'static str) -> (Printer, Arc<Mutex<OctoState>>) {
    let shared = Arc::new(Mutex::new(OctoState {
        files: vec![
            ("cube.gcode".into(), 120_000),
            ("sub/vase.gcode".into(), 80_000),
        ],
        ..OctoState::default()
    }));
    let kept = shared.clone();
    let printer = Printer::start(
        Box::new(move |got: &Got, _: &[Got]| {
            if got.header("X-Api-Key") != Some(key) {
                return (403, "Invalid API key".into());
            }
            let mut octo = kept.lock().unwrap();
            let url = got.url.as_str();
            let path = url.split_once('?').map_or(url, |(p, _)| p);
            let body: Value = serde_json::from_slice(&got.body).unwrap_or_default();
            let json = |value: Value| (200, value.to_string());
            match (got.method.as_str(), path) {
                ("GET", "/api/version") => json(
                    serde_json::json!({ "api": "0.1", "server": "1.9.0", "text": "OctoPrint 1.9.0" }),
                ),
                ("GET", "/api/printer") => {
                    if octo.disconnected {
                        return (409, "Printer is not operational".into());
                    }
                    let temp = |name: &str, idle: f64| {
                        let target = octo.targets.get(name).copied().unwrap_or(0.0);
                        serde_json::json!({ "actual": if target > 0.0 { target } else { idle }, "target": target })
                    };
                    json(serde_json::json!({
                        "temperature": { "tool0": temp("tool0", 24.0), "bed": temp("bed", 23.0) },
                        "state": { "text": if octo.paused { "Paused" } else if octo.printing { "Printing" } else { "Operational" },
                                   "flags": { "operational": true, "printing": octo.printing && !octo.paused, "paused": octo.paused,
                                              "cancelling": false, "pausing": false, "error": false, "ready": !octo.printing } },
                    }))
                }
                ("GET", "/api/job") => json(serde_json::json!({
                    "job": { "file": { "name": octo.file } },
                    "progress": { "completion": if octo.printing { 42.5 } else { 0.0 }, "printTimeLeft": if octo.printing { 1800 } else { 0 } },
                    "state": "Operational",
                })),
                ("GET", "/api/settings") => json(
                    serde_json::json!({ "webcam": { "webcamEnabled": true, "streamUrl": "/webcam/?action=stream" } }),
                ),
                ("GET", "/api/files/local") => json(serde_json::json!({ "files": [
                    { "type": "machinecode", "name": "cube.gcode", "path": "cube.gcode", "size": octo.files.iter().find(|f| f.0 == "cube.gcode").map(|f| f.1), "date": 1_763_000_100,
                      "gcodeAnalysis": { "estimatedPrintTime": 1234.0, "filament": { "tool0": { "length": 2500.0 } } } },
                    { "type": "folder", "name": "sub", "path": "sub", "children": octo.files.iter().filter(|f| f.0.starts_with("sub/")).map(|f| serde_json::json!({
                        "type": "machinecode", "name": f.0.trim_start_matches("sub/"), "path": f.0, "size": f.1, "date": 1_763_000_000 })).collect::<Vec<_>>() },
                ] })),
                ("DELETE", _) if path.starts_with("/api/files/local/") => {
                    let name = decode(&path["/api/files/local/".len()..]);
                    let before = octo.files.len();
                    octo.files.retain(|f| f.0 != name);
                    if octo.files.len() == before {
                        (404, "File not found".into())
                    } else {
                        (204, String::new())
                    }
                }
                ("POST", _) if path.starts_with("/api/files/local/") => {
                    let name = decode(&path["/api/files/local/".len()..]);
                    if !octo.files.iter().any(|f| f.0 == name) {
                        return (404, "File not found".into());
                    }
                    if body["command"] == "select" && body["print"] == true {
                        if octo.printing {
                            return (409, "Printer is busy".into());
                        }
                        octo.printing = true;
                        octo.file = name.rsplit('/').next().unwrap_or_default().to_owned();
                    }
                    octo.posts.push((path.to_owned(), body));
                    (204, String::new())
                }
                ("POST", "/api/job") => {
                    let ok = match (body["command"].as_str(), body["action"].as_str()) {
                        (Some("pause"), Some("pause")) if octo.printing && !octo.paused => {
                            octo.paused = true;
                            true
                        }
                        (Some("pause"), Some("resume")) if octo.paused => {
                            octo.paused = false;
                            true
                        }
                        (Some("cancel"), _) if octo.printing => {
                            octo.printing = false;
                            octo.paused = false;
                            true
                        }
                        _ => false,
                    };
                    if !ok {
                        return (409, "Printer is not printing".into());
                    }
                    octo.posts.push((path.to_owned(), body));
                    (204, String::new())
                }
                (
                    "POST",
                    "/api/printer/tool"
                    | "/api/printer/bed"
                    | "/api/printer/chamber"
                    | "/api/printer/printhead"
                    | "/api/printer/command",
                ) => {
                    if octo.disconnected {
                        return (409, "Printer is not operational".into());
                    }
                    if body["command"] == "target" {
                        if let Some(targets) = body["targets"].as_object() {
                            for (tool, t) in targets {
                                octo.targets.insert(tool.clone(), t.as_f64().unwrap_or(0.0));
                            }
                        } else {
                            octo.targets.insert(
                                path.rsplit('/').next().unwrap_or_default().to_owned(),
                                body["target"].as_f64().unwrap_or(0.0),
                            );
                        }
                    }
                    octo.posts.push((path.to_owned(), body));
                    (204, String::new())
                }
                _ => (404, "Not Found".into()),
            }
        }),
        None,
    );
    (printer, shared)
}

/// How the Centauri Carbon's camera behaves (`device::elegoo_camera`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Video {
    /// It plays at `/video` at once.
    Plays,
    /// It plays only once command 386 was answered (`enabled`), and then
    /// at another path.
    Enabled,
    /// It breaks off after three pictures each time.
    Breaks,
    /// It takes no more viewers.
    Full,
}

/// The Centauri Carbon's camera on 127.0.0.1: pictures one after another
/// for as long as the other end listens.
pub struct Stream {
    pub port: u16,
    /// Set by a test once it answered command 386.
    pub enabled: Arc<AtomicBool>,
    /// The connections it took, and those open now.
    pub taken: Arc<AtomicU64>,
    pub open: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Stream {
    pub fn start(video: Video) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port on 127.0.0.1");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let new = Self {
            port,
            enabled: Arc::default(),
            taken: Arc::default(),
            open: Arc::default(),
            stop: Arc::default(),
        };
        let (enabled, taken, open, stop) = (
            new.enabled.clone(),
            new.taken.clone(),
            new.open.clone(),
            new.stop.clone(),
        );
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok((mut socket, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                taken.fetch_add(1, Ordering::SeqCst);
                open.fetch_add(1, Ordering::SeqCst);
                let (enabled, open, stop) = (enabled.clone(), open.clone(), stop.clone());
                std::thread::spawn(move || {
                    socket.set_nonblocking(false).unwrap();
                    let _ = play(&mut socket, video, &enabled, &stop);
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        new
    }
}

fn play(
    socket: &mut std::net::TcpStream,
    video: Video,
    enabled: &AtomicBool,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    use std::io::{Read, Write};
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut asked = Vec::new();
    let mut byte = [0];
    while !asked.ends_with(b"\r\n\r\n") {
        socket.read_exact(&mut byte)?;
        asked.push(byte[0]);
    }
    let wanted: &[u8] = match video {
        Video::Full => {
            return socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\n\r\n");
        }
        Video::Enabled if enabled.load(Ordering::SeqCst) => b"GET /live HTTP/1.0\r\n",
        Video::Enabled => b"GET /none ",
        _ => b"GET /video HTTP/1.0\r\n",
    };
    // A Centauri Carbon 2's.
    let second = !matches!(video, Video::Enabled) && asked.starts_with(b"GET /?action=stream ");
    if !asked.starts_with(wanted) && !second {
        return socket.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n");
    }
    socket.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\r\n",
    )?;
    let mut number = 0;
    while !stop.load(Ordering::Relaxed) && !(video == Video::Breaks && number == 3) {
        number += 1;
        let mut picture = jpeg(number);
        picture.extend([0xFF, 0xD9]);
        socket.write_all(b"--frame\r\nContent-Type: image/jpeg\r\n\r\n")?;
        // In two parts: a picture is put together from what comes.
        socket.write_all(&picture[..7])?;
        std::thread::sleep(Duration::from_millis(10));
        socket.write_all(&picture[7..])?;
        socket.write_all(b"\r\n")?;
    }
    Ok(())
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
