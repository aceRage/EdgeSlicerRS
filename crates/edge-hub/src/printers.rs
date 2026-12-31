//! The printers as the phones see them (RemoteHub.cpp `summary_json`,
//! RemoteAccess.cpp `api_printers`, `api_printer_control`): what each last
//! said, asked again as often as it is worth, and the few things a phone
//! may tell one.
//!
//! One thread keeps the times. Each question has a thread of its own while
//! it lasts, four at most, so a printer that does not answer holds up none
//! of the others. Nobody looking and nothing printing, a printer is asked
//! every half minute; that is for the events alone.

use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use edge_devices::{
    desk::{Desk, Found},
    device::{self, Caps, Command, Reading, SpeedCap},
    hosts::{kept, snapmaker},
};
use ring::hmac;
use serde_json::{Value, json};

use crate::{
    cameras::{self, Cameras, Pictures, VIDEO, Viewer, Way},
    events::{Seen, Watch, clip},
    http::{decoded, percent_encode},
    hub::now,
};

pub(crate) mod skip;

/// A printer that is set up here.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub model: String,
    /// "snapmaker", "bambu" or "printhost".
    pub kind: &'static str,
    /// Its address on the network, without a login; empty when not known.
    pub ip: String,
    /// The same with its port, to tell it from another one there; never
    /// told a phone.
    pub at: String,
    /// Its serial number, so that no text of it tells a phone; empty when
    /// not known.
    pub serial: String,
}

/// Texts of a printer are cut to this: its job's name, and what it says.
const JOB: usize = 200;
const SAID: usize = 500;
/// Stands where something was that is not told.
const HIDDEN: &str = "********";

/// `text` with the addresses in it hidden, with their port or without.
fn without_addresses(text: &str) -> String {
    let part = |c: char| c.is_ascii_hexdigit() || matches!(c, '.' | ':');
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(part) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let run = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        let word = run.trim_end_matches(['.', ':']);
        let address =
            word.parse::<IpAddr>().is_ok() || word.parse::<std::net::SocketAddr>().is_ok();
        out.push_str(if address { HIDDEN } else { word });
        out.push_str(&run[word.len()..]);
        rest = &rest[run.len()..];
    }
    out.push_str(rest);
    out
}

/// The name of a part of it, and how many heaters, fans or slots are told of.
const NAME: usize = 64;
const PARTS: usize = 32;

/// Makes ids that do not tell what they stand for, with the hub's own key:
/// a serial number is short enough to be found by trying them all.
#[derive(Clone)]
pub struct Hide(hmac::Key);

impl Hide {
    pub(crate) fn new(key: &str) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes()))
    }

    pub fn id(&self, kind: &str, serial: &str) -> String {
        let tag = hmac::sign(&self.0, serial.as_bytes());
        format!("{kind}-{}", crate::settings::hex(&tag.as_ref()[..8]))
    }
}

impl Listed {
    /// A printer of the list the app and `apps/hub` keep.
    pub fn of(device: &kept::Device) -> Self {
        let address = kept::split_login(&device.print_host).0;
        let after = address
            .split_once("://")
            .map_or(address.as_str(), |(_, rest)| rest);
        let host = after.split('/').next().unwrap_or_default();
        let ip = host.rsplit_once(':').map_or(host, |(name, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                name
            } else {
                host
            }
        });
        Self {
            id: device.id.clone(),
            name: device.shown().to_owned(),
            model: device.printer_model.clone(),
            kind: if snapmaker::is_u1(&device.printer_model) {
                "snapmaker"
            } else {
                "printhost"
            },
            ip: ip.to_owned(),
            at: host.to_owned(),
            serial: String::new(),
        }
    }

    /// The machine's name between the hubs of this computer
    /// (`crate::push`): a Bambu printer's is the C++ hub's too.
    pub(crate) fn claim(&self) -> String {
        match (self.kind, self.serial.as_str(), self.at.as_str()) {
            ("bambu", serial, _) if !serial.is_empty() => crate::push::shared(serial),
            (_, _, "") => String::new(),
            (_, _, at) => crate::push::by_address(at),
        }
    }

    /// As phones are told of it. A printer nobody named may go by its
    /// serial number: then its model stands for it.
    fn shown(mut self) -> Self {
        if !self.serial.is_empty() && self.name.trim().eq_ignore_ascii_case(&self.serial) {
            self.name.clone_from(&self.model);
        }
        self.name = self.told(&self.name, 128);
        self
    }

    /// A text of this printer, fit for a phone: without its serial number,
    /// and not longer than `most` bytes.
    fn told(&self, text: &str, most: usize) -> String {
        let (lower, serial) = (text.to_ascii_lowercase(), self.serial.to_ascii_lowercase());
        if serial.is_empty() || !lower.contains(&serial) {
            return clip(text, most).to_owned();
        }
        let mut out = String::new();
        let mut from = 0;
        for (at, found) in lower.match_indices(&serial) {
            out.push_str(&text[from..at]);
            out.push_str(HIDDEN);
            from = at + found.len();
        }
        out.push_str(&text[from..]);
        clip(&out, most).to_owned()
    }

    /// What this printer, or the library about it, says went wrong: without
    /// its address as well, which such a text may name. Its access code is
    /// taken out where the bridge's answers come in (`Client::scrub`).
    fn said(&self, text: &str) -> String {
        let text = match self.ip.is_empty() {
            true => text.to_owned(),
            false => text.replace(&self.ip, HIDDEN),
        };
        self.told(&without_addresses(&text), SAID)
    }

    /// Its parts by names of a sane length; one with an endless id could
    /// not be set from a phone either.
    fn told_caps(&self, mut caps: Caps) -> Caps {
        caps.heaters.retain(|heater| heater.id.len() <= NAME);
        caps.fans.retain(|fan| fan.id.len() <= NAME);
        caps.heaters.truncate(PARTS);
        caps.fans.truncate(PARTS);
        for heater in &mut caps.heaters {
            heater.label = self.told(&heater.label, NAME);
        }
        for fan in &mut caps.fans {
            fan.label = self.told(&fan.label, NAME);
        }
        caps
    }

    fn told_reading(&self, mut reading: Reading) -> Reading {
        reading.file = self.told(&reading.file, JOB);
        reading.message = self.said(&reading.message);
        reading.slots.truncate(PARTS);
        for (_, slots) in &mut reading.slots {
            slots.truncate(PARTS);
        }
        for slot in reading.slots.iter_mut().flat_map(|(_, slots)| slots) {
            for text in [&mut slot.kind, &mut slot.color, &mut slot.detail] {
                *text = self.told(text, NAME);
            }
        }
        reading
    }
}

/// Where the printers come from: the app's own list, or the program's.
pub trait Printers: Send + Sync + 'static {
    /// What makes the ids of printers whose own must not be told, given
    /// once, before anything is asked.
    fn hide(&self, _: Hide) {}
    fn list(&self) -> Vec<Listed>;
    /// The way to one, its secrets with it. `None` for a kind that cannot
    /// be asked anything.
    fn found(&self, desk: &Desk, id: &str) -> Result<Option<Found>, String>;
}

/// Questions under way at once.
const AT_ONCE: usize = 4;
/// Somebody looks while the last request for the printers is this new.
const LOOKED: Duration = Duration::from_secs(20);
/// RemoteHub.cpp `PRINTERS_STALE_MS`.
const STALE: Duration = Duration::from_secs(30);
/// Commands remembered, for the app that follows one.
const JOBS: usize = 50;
/// A question longer under way than any timeout is given up.
const LOST: Duration = Duration::from_secs(120);

struct Known {
    listed: Listed,
    caps: Option<Caps>,
    reading: Option<Reading>,
    /// Whether it answered when it was last asked.
    online: bool,
    error: String,
    /// When `reading` is from.
    seen: Option<(Instant, i64)>,
    asked: Option<Instant>,
    next: Instant,
    /// The question under way, and since when.
    question: Option<(u64, Instant)>,
}

impl Known {
    fn camera(&self) -> Option<&'static str> {
        let (caps, reading) = (self.caps.as_ref()?, self.reading.as_ref()?);
        cameras::kind(caps, reading, &self.listed.ip, &self.listed.model)
    }
}

struct Job {
    id: u64,
    printer: String,
    action: &'static str,
    state: &'static str,
    error: String,
}

#[derive(Default)]
struct State {
    /// The list of printers was read once.
    listed: bool,
    known: Vec<Known>,
    looked: Option<Instant>,
    jobs: VecDeque<Job>,
    next_job: u64,
    lists: skip::Lists,
    skips: skip::Told,
    /// Questions asked so far.
    questions: u64,
}

struct Inner {
    source: Arc<dyn Printers>,
    desk: Desk,
    state: Mutex<State>,
    /// Something is due sooner, or an answer has come.
    changed: Condvar,
    stop: AtomicBool,
    watch: Mutex<Watch>,
    told: Box<dyn Fn(News) + Send + Sync>,
    cameras: Cameras,
}

/// What the board tells while it watches.
pub enum News {
    /// Something happened (`crate::events`).
    Event(Value),
    /// A printer was asked: its row of `/summary`, and its name between the
    /// hubs of this computer.
    Row(Value, String),
    /// The printers there are, when they are others than before.
    List(Vec<String>),
}

/// The printers, watched while this is held.
pub struct Board(Arc<Inner>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_on_job(state: &str) -> bool {
    matches!(state, "printing" | "paused" | "preparing")
}

/// How long after an answer the printer is asked again.
fn rest(online: bool, on_job: bool, looked: bool) -> Duration {
    Duration::from_secs(match (looked, online, on_job) {
        (true, true, _) => 3,
        (true, false, _) => 10,
        (false, true, true) => 10,
        (false, true, false) => 30,
        (false, false, _) => 60,
    })
}

/// A refusal: the status and the words.
pub type Refused = (u16, String);

impl Board {
    /// `told` is given each thing as it happens.
    pub fn start(
        source: Arc<dyn Printers>,
        told: impl Fn(News) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let inner = Arc::new(Inner {
            source,
            desk: Desk::default(),
            state: Mutex::default(),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            watch: Mutex::default(),
            told: Box::new(told),
            cameras: Cameras::default(),
        });
        let held = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("hub printers".into())
            .stack_size(256 * 1024)
            .spawn(move || run(&held))
            .map_err(|error| error.to_string())?;
        Ok(Self(inner))
    }

    /// Somebody looks. What is old is asked for, and waited for a moment, so
    /// that a phone taken out of the pocket is not shown what was half a
    /// minute ago.
    pub fn look(&self, wait: Duration) {
        let inner = &self.0;
        let since = Instant::now();
        let mut state = lock(&inner.state);
        state.looked = Some(since);
        let looked_rest = rest(true, true, true);
        for known in &mut state.known {
            let old = known.seen.is_none_or(|(at, _)| since - at > looked_rest);
            if old && (known.online || known.seen.is_none()) {
                known.next = since;
            }
        }
        inner.changed.notify_all();
        let end = since + wait;
        loop {
            let waits = !state.listed
                || (state.known.iter()).any(|k| {
                    (k.online || k.seen.is_none()) && k.next <= since && k.error.is_empty()
                });
            let left = end.saturating_duration_since(Instant::now());
            if !waits || left.is_zero() || inner.stop.load(Ordering::SeqCst) {
                return;
            }
            state = (inner.changed.wait_timeout(state, left))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Each printer, as `/summary` and `/i/<pid>/api/printers` give it.
    /// `link` is what a picture's address starts with ("/r/<token>").
    pub fn rows(&self, link: &str) -> Vec<Value> {
        (lock(&self.0.state).known.iter())
            .map(|known| row(known, link))
            .collect()
    }

    /// The picture of a printer's job, and what it is.
    pub fn picture(&self, id: &str) -> Option<(Vec<u8>, &'static str)> {
        let number = {
            let state = lock(&self.0.state);
            state
                .known
                .iter()
                .find(|k| k.listed.id == id)?
                .reading
                .as_ref()?
                .picture?
        };
        let found = self.0.source.found(&self.0.desk, id).ok()??;
        decoded(&found.device.picture(number)?)
    }

    /// The cameras a phone can be shown: each printer's id, its name and
    /// what the apps call the way to it.
    pub fn cameras(&self) -> Vec<(String, String, &'static str)> {
        (lock(&self.0.state).known.iter())
            .filter_map(|known| {
                let kind = known.camera()?;
                Some((known.listed.id.clone(), known.listed.name.clone(), kind))
            })
            .collect()
    }

    /// One more phone looks at the camera of a printer: at its `video`, or
    /// at pictures one after another; `from` is where it is.
    pub fn watch(&self, id: &str, from: IpAddr, video: bool) -> Result<Viewer, String> {
        let inner = &self.0;
        let (listed, kind) = (lock(&inner.state).known.iter())
            .find(|known| known.listed.id == id)
            .map(|known| (known.listed.clone(), known.camera()))
            .ok_or("no such printer")?;
        if kind.is_some_and(|kind| (kind == VIDEO) != video) {
            return Err("this camera is not shown that way".into());
        }
        let way = Way {
            video,
            alone: listed.kind == "bambu",
        };
        // What it ends with later is told as well.
        let of = listed.clone();
        let told = move |why: &str| of.said(why);
        let watched = inner.cameras.watch(id, from, way, told, || {
            let (caps, reading) = {
                let state = lock(&inner.state);
                let known = state.known.iter().find(|k| k.listed.id == id);
                let known = known.ok_or("no such printer")?;
                match (&known.caps, &known.reading) {
                    (Some(caps), Some(reading)) => (caps.clone(), reading.clone()),
                    _ => return Err("the printer does not answer".into()),
                }
            };
            let found = (inner.source.found(&inner.desk, id)?).ok_or("no such printer")?;
            Pictures::of(found, &caps, &reading, &listed.ip)
                .ok_or_else(|| "it has no camera".into())
        });
        watched.map_err(|error| listed.said(&error))
    }

    pub fn camera_state(&self, id: &str) -> Value {
        self.0.cameras.state(id)
    }

    /// `POST …/control`: the command's number, once it is on its way.
    pub fn control(&self, id: &str, asked: &[(String, String)]) -> Result<Value, Refused> {
        let field = |key: &str| {
            (asked.iter().find(|(name, _)| name == key)).map_or("", |(_, value)| value.as_str())
        };
        let confirmed = field("confirm") == "1";
        let action = match field("action") {
            "pause" => "pause",
            "resume" => "resume",
            "stop" => "stop",
            "set_temp" => "set_temp",
            "set_speed" => "set_speed",
            "set_light" => "set_light",
            "set_fan" => "set_fan",
            _ => return Err((400, "action must be pause, resume or stop".into())),
        };
        if !lock(&self.0.state).known.iter().any(|k| k.listed.id == id) {
            return Err((404, "no such printer".into()));
        }
        if action == "stop" && !confirmed {
            return Err((400, "stop needs confirm=1".into()));
        }
        // What the printer does now, not what it did when the phone drew it.
        let asked_at = Instant::now();
        ask(&self.0, id);
        let mut state = lock(&self.0.state);
        let known = (state.known.iter().find(|k| k.listed.id == id))
            .ok_or((404, "no such printer".to_owned()))?;
        let (Some(caps), Some(reading), true) = (&known.caps, &known.reading, known.online) else {
            return Err((409, "the printer does not answer".into()));
        };
        if known.seen.is_none_or(|(at, _)| at < asked_at) {
            return Err((409, "the printer does not answer".into()));
        }
        let mut command = command_of(action, &field, confirmed, caps, reading)?;
        // The rules of the app's own Device page, last.
        device::gate(&mut command, caps, reading, &known.listed.name).map_err(|why| (409, why))?;
        if (state.jobs.iter()).any(|job| job.printer == id && job.state == "running") {
            return Err((
                409,
                "the printer is still busy with the last command".into(),
            ));
        }
        if field("dry_run") == "1" {
            return Ok(json!({ "printer": id, "action": action, "dry_run": true }));
        }
        let number = put(&mut state, id, action);
        let (inner, printer, caps) = (self.0.clone(), id.to_owned(), caps_of(&state, id));
        drop(state);
        let spawned = std::thread::Builder::new()
            .name("hub command".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let sent = match (inner.source.found(&inner.desk, &printer), &caps) {
                    (Ok(Some(found)), Some(caps)) => found.device.command(caps, &command),
                    (Err(error), _) => Err(error),
                    _ => Err("the printer does not answer".into()),
                };
                finish(&inner, number, sent);
                ask(&inner, &printer);
            });
        if let Err(error) = spawned {
            finish(&self.0, number, Err(error.to_string()));
        }
        Ok(json!({ "job": number, "printer": id, "action": action, "mode": action }))
    }

    /// `GET …/api/jobs/<n>`.
    pub fn job(&self, number: u64) -> Option<Value> {
        let state = lock(&self.0.state);
        let job = state.jobs.iter().find(|job| job.id == number)?;
        let (doing, done) = match job.action {
            "pause" => ("Pausing\u{2026}", "Paused."),
            "resume" => ("Resuming\u{2026}", "Resumed."),
            "stop" => ("Stopping\u{2026}", "Stopped."),
            skip::ACTION => ("Skipping\u{2026}", "Skipped."),
            _ => ("Setting\u{2026}", "Set."),
        };
        let text = match job.state {
            "running" => doing,
            "done" => done,
            _ => "",
        };
        Some(json!({
            "id": job.id, "kind": "control", "state": job.state, "percent": 100, "text": text,
            "error": job.error, "printer": job.printer, "mode": job.action, "action": job.action,
            "result": "", "plate": -1,
        }))
    }
}

/// A command that begins: its number.
fn put(state: &mut State, printer: &str, action: &'static str) -> u64 {
    state.next_job += 1;
    state.jobs.push_back(Job {
        id: state.next_job,
        printer: printer.to_owned(),
        action,
        state: "running",
        error: String::new(),
    });
    while state.jobs.len() > JOBS {
        state.jobs.pop_front();
    }
    state.next_job
}

fn caps_of(state: &State, id: &str) -> Option<Caps> {
    (state.known.iter().find(|k| k.listed.id == id))?
        .caps
        .clone()
}

fn finish(inner: &Inner, number: u64, sent: Result<(), String>) {
    let mut state = lock(&inner.state);
    let is_done = sent.is_ok();
    let error = sent.err().unwrap_or_default();
    let of = (state.jobs.iter().find(|job| job.id == number)).map(|job| job.printer.clone());
    let listed = (state.known.iter()).find(|known| Some(&known.listed.id) == of.as_ref());
    let error = listed.map_or_else(
        || without_addresses(clip(&error, SAID)),
        |known| known.listed.said(&error),
    );
    if let Some(job) = state.jobs.iter_mut().find(|job| job.id == number) {
        job.state = if is_done { "done" } else { "error" };
        job.error = error;
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // Under the lock, or the thread could miss it on its way to wait.
        let state = lock(&self.0.state);
        self.0.stop.store(true, Ordering::SeqCst);
        self.0.changed.notify_all();
        drop(state);
        self.0.desk.end();
    }
}

/// The thread that keeps the times. It holds the board only while it looks
/// through it.
fn run(held: &Weak<Inner>) {
    loop {
        let Some(inner) = held.upgrade() else { return };
        if inner.stop.load(Ordering::SeqCst) {
            return;
        }
        let list = inner.source.list();
        let mut state = lock(&inner.state);
        let now = Instant::now();
        let ids = |state: &State| -> Vec<String> {
            state.known.iter().map(|k| k.listed.id.clone()).collect()
        };
        let before = ids(&state);
        merge(&mut state, list, now);
        let after = ids(&state);
        let others = !state.listed || before != after;
        state.listed = true;
        lock(&inner.watch).keep(|id| state.known.iter().any(|k| k.listed.id == id));
        let State {
            known,
            lists,
            skips,
            ..
        } = &mut *state;
        lists.keep(|id| known.iter().any(|k| k.listed.id == id));
        skips.keep(|id| known.iter().any(|k| k.listed.id == id));
        let under_way = (state.known.iter())
            .filter(|k| k.asked.is_some_and(|at| now - at < LOST))
            .count();
        let mut due: Vec<(Instant, String)> = (state.known.iter())
            .filter(|k| k.next <= now && k.asked.is_none_or(|at| now - at >= LOST))
            .map(|k| (k.next, k.listed.id.clone()))
            .collect();
        due.sort();
        due.truncate(AT_ONCE.saturating_sub(under_way));
        for (_, id) in &due {
            if let Some(known) = state.known.iter_mut().find(|k| k.listed.id == *id) {
                known.asked = Some(now);
            }
        }
        drop(state);
        if others {
            (inner.told)(News::List(after));
        }
        for (_, id) in due {
            let asked = inner.clone();
            let name = id.clone();
            let spawned = std::thread::Builder::new()
                .name("hub question".into())
                .stack_size(512 * 1024)
                .spawn(move || ask(&asked, &name));
            if spawned.is_err() {
                let mut state = lock(&inner.state);
                if let Some(known) = state.known.iter_mut().find(|k| k.listed.id == id) {
                    known.asked = None;
                    known.next = now + Duration::from_secs(10);
                }
            }
        }
        let state = lock(&inner.state);
        let next = (state.known.iter().filter(|k| k.asked.is_none()))
            .map(|k| k.next)
            .min();
        // The list of printers is looked at again after half a minute.
        let wait = next.map_or(Duration::from_secs(30), |at| {
            (at.saturating_duration_since(Instant::now())).min(Duration::from_secs(30))
        });
        // With all four questions taken, an answer wakes this.
        let wait = wait.max(Duration::from_millis(50));
        if !inner.stop.load(Ordering::SeqCst) {
            drop(inner.changed.wait_timeout(state, wait));
        }
    }
}

/// The list as it is now: new printers are asked at once, those gone are
/// forgotten.
fn merge(state: &mut State, list: Vec<Listed>, now: Instant) {
    let mut before: HashMap<String, Known> =
        (state.known.drain(..).map(|k| (k.listed.id.clone(), k))).collect();
    state.known = (list.into_iter().map(Listed::shown))
        .map(|listed| match before.remove(&listed.id) {
            // Another address is another printer.
            Some(mut known) if known.listed.ip == listed.ip => {
                known.listed = listed;
                known
            }
            _ => Known {
                listed,
                caps: None,
                reading: None,
                online: false,
                error: String::new(),
                seen: None,
                asked: None,
                next: now,
                question: None,
            },
        })
        .collect();
}

/// One question to a printer, which no other overtakes: with two under way
/// the older answer could come last and be taken for news.
struct Question<'a> {
    inner: &'a Inner,
    number: u64,
}

impl<'a> Question<'a> {
    /// Waits for the one before. None when there is no such printer.
    fn of(inner: &'a Inner, id: &str) -> Option<Self> {
        let mut state = lock(&inner.state);
        loop {
            let known = state.known.iter().find(|k| k.listed.id == id)?;
            let since = known.question.map(|(_, since)| since.elapsed());
            match since.and_then(|since| LOST.checked_sub(since)) {
                Some(left) if !left.is_zero() => {
                    (state, _) = (inner.changed)
                        .wait_timeout(state, left)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                _ => break,
            }
        }
        state.questions += 1;
        let number = state.questions;
        let known = state.known.iter_mut().find(|k| k.listed.id == id)?;
        known.question = Some((number, Instant::now()));
        Some(Self { inner, number })
    }

    fn is_it(&self, known: &Known) -> bool {
        known
            .question
            .is_some_and(|(number, _)| number == self.number)
    }
}

impl Drop for Question<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        if let Some(known) = state.known.iter_mut().find(|k| self.is_it(k)) {
            known.question = None;
        }
        self.inner.changed.notify_all();
    }
}

/// Asks one printer, here and now, and keeps what it says.
fn ask(inner: &Inner, id: &str) {
    let Some(question) = Question::of(inner, id) else {
        return;
    };
    let refresh = !lock(&inner.state)
        .known
        .iter()
        .any(|k| k.listed.id == id && k.online);
    let said = match inner.source.found(&inner.desk, id) {
        Ok(Some(found)) => inner
            .desk
            .read(&found, refresh)
            .map_err(|silent| silent.error),
        Ok(None) => Err("this printer cannot be asked from here".into()),
        Err(error) => Err(error),
    };
    let mut state = lock(&inner.state);
    let at = Instant::now();
    let looked = state.looked.is_some_and(|since| at - since < LOOKED);
    // Given up meanwhile, or the printer is another by now: no news.
    let Some(known) = state.known.iter_mut().find(|k| question.is_it(k)) else {
        return;
    };
    known.asked = None;
    let (mut seen, mut has_ended) = (None, false);
    match said {
        Ok((caps, reading)) => {
            let caps = known.listed.told_caps(caps);
            let reading = known.listed.told_reading(reading);
            seen = Some(Seen {
                id: id.to_owned(),
                name: known.listed.name.clone(),
                kind: known.listed.kind,
                state: reading.state.clone(),
                job: reading.file.clone(),
                message: reading.message.clone(),
                ran_out: reading.ran_out(),
            });
            has_ended = matches!(
                reading.state.as_str(),
                "finished" | "cancelled" | "error" | "idle"
            );
            known.caps = Some(caps);
            known.reading = Some(reading);
            known.online = true;
            known.error.clear();
            known.seen = Some((at, now()));
        }
        Err(error) => {
            known.online = false;
            known.error = known.listed.said(&error);
        }
    }
    let on_job = (known.reading.as_ref()).is_some_and(|reading| is_on_job(&reading.state));
    known.next = at + rest(known.online, on_job, looked);
    let (row, claim) = (row(known, ""), known.listed.claim());
    if has_ended {
        state.skips.ended(id);
    }
    inner.changed.notify_all();
    drop(state);
    if let Some(event) = seen.and_then(|seen| lock(&inner.watch).look(seen)) {
        (inner.told)(News::Event(event));
    }
    (inner.told)(News::Row(row, claim));
}

/// The state in the words the apps know (Klipper's, as the C++ hub passes
/// them on). "busy", a macro running, would be read as printing.
fn word(state: &str) -> &'static str {
    match state {
        "printing" => "printing",
        "preparing" => "preparing",
        "paused" => "paused",
        "finished" => "complete",
        "cancelled" => "cancelled",
        "error" => "error",
        "idle" | "busy" => "standby",
        _ => "unknown",
    }
}

/// What the apps call a heater: "bed", "chamber", "nozzle<n>".
fn heater_ids(caps: &Caps) -> Vec<String> {
    let mut nozzles = 0..;
    (caps.heaters.iter())
        .map(|heater| {
            if heater.id.contains("bed") {
                "bed".to_owned()
            } else if heater.id.contains("chamber") {
                "chamber".to_owned()
            } else {
                format!("nozzle{}", nozzles.next().unwrap_or(0))
            }
        })
        .collect()
}

/// What can be set, as DeviceControls.hpp `to_json` has it.
fn controls(caps: &Caps, reading: &Reading) -> Value {
    let heaters: Vec<Value> = (caps.heaters.iter().zip(heater_ids(caps)))
        .map(|(cap, id)| {
            let now = reading.heater(&cap.id);
            json!({
                "id": id, "label": cap.label, "temp": now.map_or(0.0, |h| h.now),
                "target": now.map_or(0.0, |h| h.target), "min": 0, "max": cap.max,
                "settable": cap.settable,
                "active": reading.extruder.as_deref() == Some(cap.id.as_str()),
            })
        })
        .collect();
    let fans: Vec<Value> = (caps.fans.iter().filter(|fan| fan.settable))
        .map(|fan| {
            let percent = (reading.fans.iter())
                .find(|(id, _)| *id == fan.id)
                .map_or(0, |f| f.1);
            json!({ "id": fan.id, "label": fan.label, "percent": percent })
        })
        .collect();
    let mut out = json!({ "heaters": heaters, "fans": fans });
    let speed = reading.speed.unwrap_or(100);
    match &caps.speed {
        Some(SpeedCap::Percent { min, max }) => {
            out["speed"] = json!({ "kind": "factor", "value": speed, "min": min, "max": max, "settable": true });
        }
        Some(SpeedCap::Levels(levels)) => {
            let values = || levels.iter().map(|(value, _)| *value);
            out["speed"] = json!({
                "kind": "level", "value": reading.speed, "min": values().min(), "max": values().max(),
                "settable": reading.state == "printing",
                "levels": levels.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect::<Vec<_>>(),
            });
        }
        None => {}
    }
    if caps.light.is_some() {
        out["light"] = json!({ "on": reading.light.unwrap_or(false) });
    }
    out
}

fn row(known: &Known, link: &str) -> Value {
    let listed = &known.listed;
    let empty = Reading::default();
    let reading = known.reading.as_ref().unwrap_or(&empty);
    let state = word(&reading.state);
    let printing = known.online && reading.state == "printing";
    let age = known.seen.map(|(at, _)| at.elapsed());
    let can = |able: fn(&Caps) -> bool, when: bool| {
        known.online && when && known.caps.as_ref().is_some_and(able)
    };
    let mut out = json!({
        "id": listed.id,
        "name": listed.name,
        "model": listed.model,
        "vendor": listed.kind,
        "kind": listed.kind,
        "state": state,
        "status": state,
        "print_status": state,
        "online": known.online,
        "printing": printing,
        "watched": known.online,
        "percent": reading.percent.unwrap_or(0),
        "left_time_s": reading.left.unwrap_or(0),
        "job": reading.file,
        "task": reading.file,
        "layer": reading.layer.unwrap_or(0),
        "total_layers": reading.total_layers.unwrap_or(0),
        "can_pause": can(|caps| caps.pause, reading.state == "printing"),
        "can_resume": can(|caps| caps.resume, reading.state == "paused"),
        "can_stop": can(|caps| caps.stop, is_on_job(&reading.state)),
        // Sending a file from the phone is a later stage.
        "can_print": false,
        "can_upload": false,
        "stale": age.is_none_or(|age| age > STALE),
        "age_s": age.map_or(0, |age| age.as_secs()),
        "seen_at": known.seen.map_or(0, |(_, ms)| ms),
        "instance": std::process::id(),
        "configured": true,
        "print_error": null,
        "skip_objects": skip::row(known),
    });
    if !listed.ip.is_empty() {
        out["ip"] = json!(listed.ip);
    }
    if !reading.message.is_empty() {
        out["stage"] = json!(reading.message);
    }
    if known.reading.is_none() {
        return out;
    }
    if let Some(caps) = &known.caps {
        let ids = heater_ids(caps);
        let of = |wanted: &str| {
            let cap = (caps.heaters.iter().zip(&ids))
                .find(|(_, id)| *id == wanted)?
                .0;
            reading.heater(&cap.id)
        };
        for (name, keys) in [
            ("bed", ["bed_temp", "bed_target"]),
            ("chamber", ["chamber_temp", "chamber_target"]),
        ] {
            if let Some(heater) = of(name) {
                out[keys[0]] = json!(heater.now);
                out[keys[1]] = json!(heater.target);
            }
        }
        let nozzles: Vec<Value> = (ids.iter().filter(|id| id.starts_with("nozzle")))
            .filter_map(|id| of(id))
            .map(|heater| json!({ "temp": heater.now, "target": heater.target }))
            .collect();
        out["nozzles"] = json!(nozzles);
        if !caps.heaters.is_empty() {
            out["controls"] = controls(caps, reading);
        }
        if caps.slots == Some("toolheads") {
            let heads = reading
                .slots
                .iter()
                .flat_map(|(_, slots)| slots)
                .enumerate();
            out["toolheads"] = heads
                .map(|(index, slot)| {
                    json!({
                        "index": index, "loaded": slot.loaded, "type": slot.kind, "sub_type": "",
                        "color": slot.color, "vendor": slot.detail, "official": false,
                    })
                })
                .collect();
        }
    }
    if known.camera().is_some() {
        out["camera"] = json!(listed.id);
    }
    if let Some(number) = reading.picture {
        let id = percent_encode(&listed.id);
        out["thumbnail"] = json!(format!("{link}/printers/{id}/thumbnail.png?job={number}"));
    }
    out
}

/// A whole number and nothing else (DeviceControls.hpp `parse_int`).
fn whole(text: &str, lowest: i64, highest: i64) -> Option<i64> {
    let digits = !text.is_empty() && text.len() <= 4 && text.bytes().all(|b| b.is_ascii_digit());
    let number = digits.then(|| text.parse::<i64>().ok())??;
    (lowest..=highest).contains(&number).then_some(number)
}

/// The command a phone's form is, with the C++ hub's refusals
/// (DeviceControls.hpp `check_set_temp` and its neighbours).
fn command_of<'a>(
    action: &str,
    field: &dyn Fn(&str) -> &'a str,
    confirmed: bool,
    caps: &Caps,
    reading: &Reading,
) -> Result<Command, Refused> {
    let refuse = |status: u16, why: String| Err((status, why));
    let cannot = |action: &str| {
        let state = word(&reading.state);
        refuse(409, format!("the printer cannot {action} in state {state}"))
    };
    match action {
        "pause" if caps.pause && reading.state == "printing" => Ok(Command::Pause),
        "resume" if caps.resume && reading.state == "paused" => Ok(Command::Resume),
        "stop" if caps.stop && is_on_job(&reading.state) => Ok(Command::Stop),
        "pause" | "resume" | "stop" => cannot(action),
        "set_temp" => {
            let wanted = field("heater");
            let ids = heater_ids(caps);
            let Some((cap, _)) = (caps.heaters.iter().zip(&ids)).find(|(_, id)| *id == wanted)
            else {
                let status = if wanted.is_empty() { 400 } else { 404 };
                return refuse(
                    status,
                    format!("this printer has no heater called {wanted}"),
                );
            };
            let label = &cap.label;
            if !cap.settable {
                return refuse(
                    409,
                    format!("the {label} temperature can only be read on this printer"),
                );
            }
            let Some(target) = whole(field("target"), 0, 999) else {
                return refuse(400, "target must be a whole number of degrees".into());
            };
            let target = target as f64;
            if target > cap.max {
                return refuse(400, format!("the {label} limit is {} C", cap.max));
            }
            if target > 50.0 && !is_on_job(&reading.state) && !confirmed {
                return refuse(
                    400,
                    "heating above 50 C while the printer is idle needs confirm=1".into(),
                );
            }
            Ok(Command::Temperature {
                heater: cap.id.clone(),
                target,
            })
        }
        "set_speed" => {
            let (lowest, highest) = match &caps.speed {
                None => {
                    return refuse(
                        409,
                        "this printer's speed cannot be changed from here".into(),
                    );
                }
                Some(SpeedCap::Levels(_)) if reading.state != "printing" => {
                    return refuse(
                        409,
                        "the speed can only be changed while a print is running".into(),
                    );
                }
                Some(SpeedCap::Levels(levels)) => {
                    let values = || levels.iter().map(|(value, _)| *value);
                    (values().min().unwrap_or(1), values().max().unwrap_or(1))
                }
                Some(SpeedCap::Percent { min, max }) => (*min, *max),
            };
            match whole(field("value"), lowest, highest) {
                Some(value) => Ok(Command::Speed(value)),
                None => refuse(400, format!("value must be {lowest}..{highest}")),
            }
        }
        "set_light" => {
            if caps.light.is_none() {
                return refuse(409, "this printer has no light the phone can switch".into());
            }
            match field("on") {
                "0" => Ok(Command::Light(false)),
                "1" => Ok(Command::Light(true)),
                _ => refuse(400, "on must be 1 or 0".into()),
            }
        }
        _ => {
            let wanted = field("fan");
            let Some(fan) = (caps.fans.iter()).find(|fan| fan.id == wanted && fan.settable) else {
                let status = if wanted.is_empty() { 400 } else { 404 };
                return refuse(status, format!("this printer has no fan called {wanted}"));
            };
            match whole(field("percent"), 0, 100) {
                Some(percent) => Ok(Command::Fan {
                    fan: fan.id.clone(),
                    percent: percent as u32,
                }),
                None => refuse(400, "percent must be 0..100".into()),
            }
        }
    }
}

#[cfg(test)]
#[path = "printers_tests.rs"]
pub(crate) mod tests;
