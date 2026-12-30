//! The connection to an Elegoo Centauri Carbon 2, as the fork keeps it
//! (Utils/ElegooCc2.cpp `Session`, ElegooCc2Net.cpp, ElegooCc2Monitor.cpp):
//! its serial from `GET /system/info`, then MQTT on port 1883 as "elegoo"
//! with the access code, a registration, the whole status (1002), and the
//! printer's own changes to it (6000) after that. No code of Elegoo's is
//! here.
//!
//! The printer takes few clients ("too many clients"), so there is one
//! connection a printer in this app, opened when its page asks and closed
//! [`Timing::keep`] after the page last did; the id it registers with is
//! the same for as long as the app runs, so coming back takes no second
//! place in the printer's list.
//!
//! **Differs**, on purpose:
//! - The reference keeps the connection for 60 s after the last question.
//!   Coming back costs the printer one request and one registration under
//!   an id it knows, so 20 s are enough here: eight of the page's
//!   questions, and longer than "Printers" waits between two of its own.
//! - It also looks in on a printer nobody looks at, every 5 minutes, for
//!   its phone hub and notifications. There are none here.
//! - Where the address has no serial to give (firmware 02.01.01.07 is said
//!   to answer 404), the printer is asked for it by the datagram that
//!   elegoo-link finds printers with. The reference gives up there.
//! - It does not ask the firmware's version (1001), which is not shown.

use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs, UdpSocket},
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    Slot,
    bambu_ams::Allowed,
    elegoo_canvas::{self, Units},
    elegoo_filament,
};
use crate::{
    hosts::{self, Http},
    snapmaker::mqtt::{self, Packet},
    words::{fill, tr},
};

const USER: &str = "elegoo";
const STATUS: i64 = 1002;
/// What the slots hold, and the one spool where there is no CANVAS
/// ("mono_filament_info"; TigerTag-Studio-Manager's PROTOCOL.md 8.2, not
/// asked by the reference).
pub const CANVAS: i64 = 2005;
pub const SPOOL: i64 = 1061;
const CHANGED: i64 = 6000;

/// Where printers answer elegoo-link's search, and its question
/// (elegoo_fdm_cc2_discovery_strategy.cpp).
pub const FIND_PORT: u16 = 52700;
const FIND: i64 = 7000;
const FOUND: Duration = Duration::from_secs(1);

const REACH: Duration = Duration::from_secs(4);
const REGISTER: Duration = Duration::from_secs(3);
/// `PROBE_MS`, `CHECKIN_WAIT_MS`: how long an answer is waited for.
const ANSWER: Duration = Duration::from_secs(15);
/// How long a command's own is, here.
const COMMAND: Duration = Duration::from_secs(10);
/// `BACKOFF_MS`, as far as `DEMANDED_BACKOFF`.
const BACK_OFF: [u64; 4] = [2, 4, 8, 15];
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// How many changes in a row may be missing before the whole is asked for.
const GAPS: u32 = 5;

const NO_ANSWER: &str = "The printer does not answer.";
const REFUSED: &str = "The printer refused the access code.";
const TOO_MANY: &str = "The printer has too many connections open. Close the other programs connected to it (the Elegoo app, ElegooSlicer, its web page) and try again.";
const LOST: &str = "The connection to the printer was lost.";
const NOT_SENT: &str = "The printer is not connected, so it was not told.";
const NOT_KNOWN: &str =
    "The printer did not answer, so whether it took the command is not known. Look at the printer.";

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// How long after the last question the connection is kept.
    pub keep: Duration,
    /// elegoo-link's heartbeat.
    pub beat: Duration,
    /// Nothing heard for so long: it is asked for its status.
    pub silence: Duration,
    /// Between two questions about the CANVAS, with one and without.
    pub canvas: Duration,
    pub no_canvas: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self {
            keep: s(20),
            beat: s(10),
            silence: s(45),
            canvas: s(15),
            no_canvas: s(60),
        }
    }
}

/// How a printer is reached. No `Debug`: the access code is in it.
#[derive(Clone)]
pub struct Reach {
    pub http: Http,
    pub port: u16,
    /// [`FIND_PORT`], but in the tests.
    pub find: u16,
    pub code: String,
}

/// The printer's status: the last whole one with every change since.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub whole: Option<Value>,
    last: Option<i64>,
    gaps: u32,
}

/// elegoo-link's `mergeJsonRecursive`: objects key by key, the rest (and
/// "exception_code") replaced.
fn merge(into: &mut Value, from: &Value) {
    let (Some(into), Some(from)) = (into.as_object_mut(), from.as_object()) else {
        return;
    };
    for (key, value) in from {
        match into.get_mut(key) {
            Some(old) if key != "exception_code" && old.is_object() && value.is_object() => {
                merge(old, value);
            }
            _ => {
                into.insert(key.clone(), value.clone());
            }
        }
    }
}

impl Status {
    /// `merge_full`.
    pub fn all(&mut self, result: &Value) {
        *self = Self {
            whole: Some(result.clone()),
            ..Self::default()
        };
    }

    /// `merge_push`: whether the whole status is to be asked for.
    pub fn change(&mut self, message: &Value) -> bool {
        if message["method"].as_i64() != Some(CHANGED) {
            return false;
        }
        let Some(whole) = &mut self.whole else {
            return true;
        };
        if let Some(id) = message["id"].as_i64() {
            if self.last.is_some_and(|last| id != last + 1) {
                self.gaps += 1;
            } else {
                self.gaps = 0;
            }
            self.last = Some(id);
        }
        merge(whole, &message["result"]);
        let lost = self.gaps >= GAPS;
        if lost {
            self.gaps = 0;
        }
        lost
    }
}

/// `error_text`.
fn error_text(code: Option<i64>) -> String {
    match code {
        Some(109) => tr("The printer reports a filament runout."),
        Some(1000) => tr(REFUSED),
        Some(1001 | 1003) => tr("The printer refused the request as invalid."),
        Some(1009) => tr("The printer is busy and did not take the command."),
        Some(code) => fill(&tr("The printer answered error %s."), &[&code]),
        None => tr("The printer did not say whether it worked."),
    }
}

/// `stable_client_id(1)`: picked once, then the same for every connection.
fn client_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| format!("1_PC_{}", 5000 + chance() % 5000))
}

fn chance() -> i64 {
    let uuid: String = hosts::uuid().chars().filter(|c| *c != '-').collect();
    i64::from_str_radix(uuid.get(..8).unwrap_or("0"), 16).unwrap_or(0)
}

/// `fetch_serial`. The code goes in the address as well as in a header in
/// the reference; the app's requests carry no header of their own, and
/// none of their errors has the address in it.
fn serial(reach: &Reach) -> Result<String, String> {
    let code = hosts::snapmaker::encode(&reach.code, false);
    let answer = reach.http.get(&format!("system/info?X-Token={code}"))?;
    if matches!(answer.status, 401 | 403) {
        return Err(tr(REFUSED));
    }
    let body = answer.json().unwrap_or_default();
    match body["error_code"].as_i64() {
        Some(0) | None => {}
        code => return Err(error_text(code)),
    }
    usable(&body["system_info"]["sn"])
        .or_else(|| found(reach))
        .ok_or_else(|| tr("The printer's answer could not be read."))
}

/// A serial that can stand in the topics: nothing that means something
/// there.
fn usable(sn: &Value) -> Option<String> {
    let sn = sn.as_str()?.trim();
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    (!sn.is_empty() && sn.chars().all(plain)).then(|| sn.to_owned())
}

/// The serial as this one printer says it to a search, asked twice since a
/// datagram may be lost. No other address is asked, or believed.
fn found(reach: &Reach) -> Option<String> {
    crate::test_mode::reach(&reach.http.address.host, "the search for a printer").ok()?;
    let printer = (reach.http.address.host.as_str(), reach.find)
        .to_socket_addrs()
        .ok()?
        .next()?;
    let own = if printer.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(own).ok()?;
    let question = json!({ "id": 0, "method": FIND }).to_string();
    let mut bytes = [0; 4096];
    for _ in 0..2 {
        socket.send_to(question.as_bytes(), printer).ok()?;
        let until = Instant::now() + FOUND;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            socket.set_read_timeout(Some(left)).ok()?;
            let Ok((length, from)) = socket.recv_from(&mut bytes) else {
                break;
            };
            if from.ip() != printer.ip() {
                continue;
            }
            let answer: Value = serde_json::from_slice(&bytes[..length]).unwrap_or_default();
            if let Some(sn) = usable(&answer["result"]["sn"]) {
                return Some(sn);
            }
        }
    }
    None
}

/// MQTT over a plain socket, on the local network; one thread's.
struct Wire {
    socket: TcpStream,
    bytes: Vec<u8>,
    got: VecDeque<(String, Vec<u8>)>,
    welcome: Option<u8>,
    subscribed: Option<bool>,
    packet: u16,
}

impl Wire {
    fn open(host: &str, port: u16, code: &str) -> Result<Self, String> {
        let gone = |_: io::Error| tr(NO_ANSWER);
        crate::test_mode::reach(host, "a printer's connection").map_err(gone)?;
        let at = (host, port)
            .to_socket_addrs()
            .map_err(gone)?
            .next()
            .ok_or_else(|| tr(NO_ANSWER))?;
        let socket = TcpStream::connect_timeout(&at, REACH).map_err(gone)?;
        socket.set_nodelay(true).map_err(gone)?;
        socket.set_write_timeout(Some(REACH)).map_err(gone)?;
        let mut wire = Self {
            socket,
            bytes: Vec::new(),
            got: VecDeque::new(),
            welcome: None,
            subscribed: None,
            packet: 0,
        };
        wire.send(&mqtt::connect_as(
            client_id(),
            KEEP_ALIVE,
            Some((USER, code)),
        ))
        .map_err(gone)?;
        let until = Instant::now() + REACH;
        while wire.welcome.is_none() && Instant::now() < until {
            wire.hear(Duration::from_millis(100)).map_err(gone)?;
        }
        match wire.welcome {
            Some(0) => Ok(wire),
            // MQTT's "bad user name or password" and "not authorised".
            Some(4 | 5) => Err(tr(REFUSED)),
            _ => Err(tr(NO_ANSWER)),
        }
    }

    fn send(&self, packet: &[u8]) -> io::Result<()> {
        (&self.socket).write_all(packet)
    }

    fn number(&mut self) -> u16 {
        self.packet = self.packet.checked_add(1).unwrap_or(1);
        self.packet
    }

    fn subscribe(&mut self, topic: &str) -> io::Result<()> {
        self.subscribed = None;
        let number = self.number();
        self.send(&mqtt::subscribe(number, topic))?;
        let until = Instant::now() + REACH;
        while self.subscribed.is_none() && Instant::now() < until {
            self.hear(Duration::from_millis(100))?;
        }
        if self.subscribed == Some(true) {
            Ok(())
        } else {
            Err(io::ErrorKind::TimedOut.into())
        }
    }

    fn publish(&mut self, topic: &str, body: &Value) -> io::Result<()> {
        let number = self.number();
        self.send(&mqtt::publish(number, topic, body.to_string().as_bytes()))
    }

    /// Takes in what came within `within`.
    fn hear(&mut self, within: Duration) -> io::Result<()> {
        self.socket.set_read_timeout(Some(within))?;
        let mut some = [0; 16 * 1024];
        match (&self.socket).read(&mut some) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => self.bytes.extend(&some[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
        while let Some((first, body)) = mqtt::whole(&mut self.bytes)? {
            match mqtt::read(first, &body)? {
                Packet::ConnAck(code) => self.welcome = Some(code),
                Packet::SubAck(_, taken) => self.subscribed = Some(taken),
                Packet::Publish { topic, payload, id } => {
                    if let Some(id) = id {
                        self.send(&mqtt::acknowledge(id))?;
                    }
                    self.got.push_back((topic, payload));
                }
                Packet::Other(_) => {}
            }
        }
        Ok(())
    }
}

impl Drop for Wire {
    /// The printer's place is given back at once.
    fn drop(&mut self) {
        let _ = self.send(&mqtt::DISCONNECT);
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

/// A command waiting to be sent, or for its answer.
struct Told {
    number: u64,
    method: i64,
    params: Value,
}

struct State {
    reach: Reach,
    /// When the page last asked.
    wanted: Instant,
    running: bool,
    /// The app ends.
    over: bool,
    /// Connected, registered, and its status read.
    live: bool,
    failures: usize,
    error: String,
    next: Instant,
    status: Status,
    /// "canvas_info" and "mono_filament_info" as last said.
    canvas: Value,
    spool: Value,
    units: Units,
    told: Vec<Told>,
    answers: HashMap<u64, Result<Value, String>>,
    count: u64,
}

/// One printer's connection.
pub struct Link {
    state: Mutex<State>,
    changed: Condvar,
    timing: Timing,
}

/// What it last said.
#[derive(Clone, Debug)]
pub struct Seen {
    pub status: Value,
    pub canvas: Value,
    pub spool: Value,
    pub units: Units,
}

impl Link {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, within: Duration) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(state, within)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    /// Somebody looks (`demand`): the connection is opened, or kept.
    fn demand(self: &Arc<Self>, reach: &Reach) {
        let mut state = self.lock();
        state.wanted = Instant::now();
        if state.reach.code != reach.code || state.reach.port != reach.port {
            // Corrected by the person: tried at once.
            state.failures = 0;
            state.next = Instant::now();
        }
        state.reach = reach.clone();
        if !state.running && !state.over {
            state.running = true;
            let link = self.clone();
            std::thread::spawn(move || link.run());
        }
    }

    /// For the tests: looked at, and nothing waited for.
    #[cfg(any(test, feature = "mock"))]
    pub fn look(self: &Arc<Self>, reach: &Reach) {
        self.demand(reach);
    }

    /// What the printer says, waited for while the connection is opened.
    pub fn see(self: &Arc<Self>, reach: &Reach) -> Result<Seen, String> {
        self.demand(reach);
        let until = Instant::now() + ANSWER;
        let mut state = self.lock();
        loop {
            if let (true, Some(status)) = (state.live, &state.status.whole) {
                return Ok(Seen {
                    status: status.clone(),
                    canvas: state.canvas.clone(),
                    spool: state.spool.clone(),
                    units: state.units.clone(),
                });
            }
            if state.failures > 0 {
                return Err(state.error.clone());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || state.over {
                return Err(tr(NO_ANSWER));
            }
            state = self.wait(state, left);
        }
    }

    /// A command, sent once and never again by itself, and its answer.
    pub fn tell(self: &Arc<Self>, reach: &Reach, method: i64, params: Value) -> Result<(), String> {
        self.ask(reach, method, params).map(drop)
    }

    /// The same, with what the answer says ("result").
    pub fn ask(
        self: &Arc<Self>,
        reach: &Reach,
        method: i64,
        params: Value,
    ) -> Result<Value, String> {
        self.demand(reach);
        let until = Instant::now() + COMMAND;
        let mut state = self.lock();
        if !state.live {
            return Err(tr(NOT_SENT));
        }
        state.count += 1;
        let number = state.count;
        state.told.push(Told {
            number,
            method,
            params,
        });
        loop {
            if let Some(answer) = state.answers.remove(&number) {
                return answer;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let before = state.told.len();
                state.told.retain(|told| told.number != number);
                return Err(tr(if state.told.len() < before {
                    NOT_SENT
                } else {
                    NOT_KNOWN
                }));
            }
            state = self.wait(state, left);
        }
    }

    fn unwanted(&self, state: &State) -> bool {
        state.over || state.wanted.elapsed() >= self.timing.keep
    }

    fn run(&self) {
        loop {
            let reach = {
                let mut state = self.lock();
                if self.unwanted(&state) {
                    state.running = false;
                    state.failures = 0;
                    state.next = Instant::now();
                    self.changed.notify_all();
                    return;
                }
                let left = state.next.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    drop(self.wait(state, left.min(Duration::from_millis(250))));
                    continue;
                }
                state.reach.clone()
            };
            let ended = self.session(&reach);
            let mut state = self.lock();
            let was = std::mem::take(&mut state.live);
            // What was not sent is not sent later.
            for told in std::mem::take(&mut state.told) {
                state.answers.insert(told.number, Err(tr(NOT_SENT)));
            }
            if let Err(why) = ended {
                let wait = BACK_OFF[state.failures.min(BACK_OFF.len() - 1)];
                state.failures += 1;
                state.error = why;
                state.next = Instant::now() + Duration::from_secs(if was { 2 } else { wait });
            }
            self.changed.notify_all();
        }
    }

    /// One connection, from the serial to its end: `Ok` when nobody looks
    /// any more.
    fn session(&self, reach: &Reach) -> Result<(), String> {
        let lost = |_: io::Error| tr(LOST);
        let sn = serial(reach)?;
        let id = client_id();
        let mut wire = Wire::open(&reach.http.address.host, reach.port, &reach.code)?;
        let asks = format!("elegoo/{sn}/{id}/api_request");
        let answers = format!("elegoo/{sn}/{id}/api_response");
        let changes = format!("elegoo/{sn}/api_status");
        let request = format!("{id}_req");
        let registered = format!("elegoo/{sn}/{request}/register_response");
        for topic in [&answers, &registered] {
            wire.subscribe(topic).map_err(lost)?;
        }
        let body = json!({ "client_id": id, "request_id": request });
        wire.publish(&format!("elegoo/{sn}/api_register"), &body)
            .map_err(lost)?;
        self.registered(&mut wire, &registered)?;
        wire.subscribe(&changes).map_err(lost)?;

        let opened = Instant::now();
        let mut number = 1000 + chance() % 899_000;
        // The questions of its own, and the commands, by their numbers.
        let mut asked: HashMap<i64, (i64, Instant)> = HashMap::new();
        let mut pending: HashMap<i64, u64> = HashMap::new();
        let mut heard = Instant::now();
        let mut beat = Instant::now();
        let mut probed: Option<Instant> = None;
        let mut canvas: Option<Instant> = None;
        let mut want_status = true;
        let mut want_spool = false;
        let ended = loop {
            let mut state = self.lock();
            if self.unwanted(&state) {
                break Ok(());
            }
            let live = state.live;
            let told = std::mem::take(&mut state.told);
            let every = if state.units.is_empty() {
                self.timing.no_canvas
            } else {
                self.timing.canvas
            };
            drop(state);

            let mut questions = Vec::new();
            for told in told {
                questions.push((told.method, told.params, Some(told.number)));
            }
            asked.retain(|_, (_, at)| at.elapsed() < ANSWER);
            if want_status && !asked.values().any(|(method, _)| *method == STATUS) {
                questions.push((STATUS, json!({}), None));
            }
            want_status = false;
            if live && canvas.is_none_or(|at| at.elapsed() >= every) {
                canvas = Some(Instant::now());
                questions.push((CANVAS, json!({}), None));
            }
            if std::mem::take(&mut want_spool) {
                questions.push((SPOOL, json!({}), None));
            }
            let mut broken = false;
            for (method, params, command) in questions {
                number += 1;
                let body = json!({ "id": number, "method": method, "params": params });
                match command {
                    Some(command) => drop(pending.insert(number, command)),
                    None => drop(asked.insert(number, (method, Instant::now()))),
                }
                broken |= wire.publish(&asks, &body).is_err();
            }
            if beat.elapsed() >= self.timing.beat {
                beat = Instant::now();
                broken |= wire.publish(&asks, &json!({ "type": "PING" })).is_err();
            }
            if broken || wire.hear(Duration::from_millis(100)).is_err() {
                break Err(tr(LOST));
            }
            while let Some((topic, payload)) = wire.got.pop_front() {
                heard = Instant::now();
                probed = None;
                let Ok(message) = serde_json::from_slice::<Value>(&payload) else {
                    continue;
                };
                if topic == changes {
                    let mut state = self.lock();
                    want_status |= state.status.change(&message);
                    // Only what this one says: the whole status keeps an
                    // older word of it than 2005's answer.
                    if !message["result"]["canvas_info"].is_null() {
                        take_canvas(&mut state);
                    }
                } else if topic == answers
                    && let Some(id) = message["id"].as_i64()
                {
                    let result = &message["result"];
                    let code = result["error_code"].as_i64();
                    if let Some(command) = pending.remove(&id) {
                        let answer = match code {
                            Some(0) => Ok(result.clone()),
                            code => Err(error_text(code)),
                        };
                        let mut state = self.lock();
                        if answer.is_ok() {
                            state.holds(result);
                        }
                        state.answers.insert(command, answer);
                        drop(state);
                        self.changed.notify_all();
                    } else if let Some((method, _)) = asked.remove(&id)
                        && code == Some(0)
                    {
                        let mut state = self.lock();
                        if method == STATUS {
                            state.status.all(result);
                            take_canvas(&mut state);
                            state.live = true;
                            state.failures = 0;
                            self.changed.notify_all();
                        } else {
                            if method == CANVAS {
                                // No word of one: none.
                                state.canvas = Value::Null;
                            }
                            state.holds(result);
                            want_spool |= method == CANVAS && state.no_canvas();
                        }
                    }
                }
            }
            if !live && opened.elapsed() >= ANSWER && !self.lock().live {
                break Err(tr("The printer did not report its status."));
            }
            match probed {
                Some(at) if at.elapsed() >= ANSWER => break Err(tr(NO_ANSWER)),
                None if heard.elapsed() >= self.timing.silence => {
                    probed = Some(Instant::now());
                    want_status = true;
                }
                _ => {}
            }
        };
        let mut state = self.lock();
        for command in pending.into_values() {
            state.answers.insert(command, Err(tr(NOT_KNOWN)));
        }
        ended
    }

    /// `Session::open`: the answer to the registration. "already
    /// registered" is a yes: the printer still knows this id.
    fn registered(&self, wire: &mut Wire, topic: &str) -> Result<(), String> {
        let until = Instant::now() + REGISTER;
        while Instant::now() < until {
            wire.hear(Duration::from_millis(100))
                .map_err(|_| tr(LOST))?;
            while let Some((at, payload)) = wire.got.pop_front() {
                let answer: Value = serde_json::from_slice(&payload).unwrap_or_default();
                if at != topic || answer["client_id"] != client_id() {
                    continue;
                }
                let said = answer["error"].as_str().unwrap_or("fail");
                return match said {
                    "ok" | "already registered" => Ok(()),
                    _ if said.to_lowercase().contains("too many clients") => Err(tr(TOO_MANY)),
                    _ => Err(tr("The printer refused the connection.")),
                };
            }
        }
        Err(tr(NO_ANSWER))
    }
}

impl State {
    fn no_canvas(&self) -> bool {
        elegoo_canvas::units_of(&self.canvas, true).is_none_or(|units| units.is_empty())
    }

    /// Takes in what an answer says of the slots or the spool.
    fn holds(&mut self, result: &Value) {
        for (key, kept) in [
            ("canvas_info", &mut self.canvas),
            ("mono_filament_info", &mut self.spool),
        ] {
            if let Some(said) = result.get(key) {
                *kept = said.clone();
            }
        }
        self.units = elegoo_canvas::units_of(&self.canvas, true)
            .filter(|units| !units.is_empty())
            .unwrap_or_else(|| spool_of(&self.spool));
    }
}

/// The one spool as a unit, where the printer says of it.
fn spool_of(said: &Value) -> Units {
    if !said.is_object() {
        return Units::default();
    }
    let slot = Slot {
        can: Some(Allowed {
            unit: elegoo_filament::SPOOL,
            ..Allowed::default()
        }),
        ..elegoo_canvas::slot_of(said, "Ext".into())
    };
    vec![(tr("Ext Spool"), vec![slot])]
}

/// `take_canvas_from_status`: a status may say what the CANVAS holds too.
fn take_canvas(state: &mut State) {
    let said = state
        .status
        .whole
        .as_ref()
        .map(|s| s["canvas_info"].clone());
    if let Some(info) = said.filter(|info| info["canvas_list"].is_array()) {
        state.holds(&json!({ "canvas_info": info }));
    }
}

/// Every Centauri Carbon 2's, by its host.
#[derive(Default)]
pub struct Links {
    links: Mutex<HashMap<String, Arc<Link>>>,
    pub timing: Timing,
}

impl Links {
    pub fn to(&self, reach: &Reach) -> Arc<Link> {
        let mut links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        links
            .entry(reach.http.address.host.clone())
            .or_insert_with(|| {
                Arc::new(Link {
                    state: Mutex::new(State {
                        reach: reach.clone(),
                        wanted: Instant::now(),
                        running: false,
                        over: false,
                        live: false,
                        failures: 0,
                        error: String::new(),
                        next: Instant::now(),
                        status: Status::default(),
                        canvas: Value::Null,
                        spool: Value::Null,
                        units: Units::default(),
                        told: Vec::new(),
                        answers: HashMap::new(),
                        count: 0,
                    }),
                    changed: Condvar::new(),
                    timing: self.timing,
                })
            })
            .clone()
    }

    /// The app ends: each is closed, waited for a moment.
    pub fn end(&self) {
        let links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        for link in links.values() {
            link.lock().over = true;
            link.changed.notify_all();
        }
        let until = Instant::now() + Duration::from_secs(1);
        for link in links.values() {
            let mut state = link.lock();
            while state.running && Instant::now() < until {
                state = link.wait(state, Duration::from_millis(50));
            }
        }
    }
}

impl Drop for Links {
    fn drop(&mut self) {
        let links = self.links.get_mut().unwrap_or_else(PoisonError::into_inner);
        for link in links.values() {
            link.lock().over = true;
            link.changed.notify_all();
        }
    }
}
