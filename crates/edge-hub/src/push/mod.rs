//! Notifications on the phones (the C++ application's AppPush.cpp, as a hub
//! without keys of its own has them): a phone registers its push token and
//! the public half of a key pair it made; what happens on a printer is
//! sealed with that key and handed to EdgeSlicer's push service.
//!
//! Nobody is asked anything until a phone has registered, and nothing runs
//! while there is nothing to send: a thread is started for what happened and
//! ends when it is told. What is kept is written when a phone registers or
//! goes, not when something is sent.

mod live;
mod owner;
mod seal;
mod service;

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use edge_devices::hosts::kept::write_whole;
use serde_json::{Value, json};

use live::{Do, Phase, Step, Track};
use owner::Owner;
pub use owner::{by_address, shared};
use seal::Ids;
pub use service::{ADDRESS, Identity};
use service::{Answer, Live, Message, Next, Queue, Service, Waiting};

use crate::{
    events::clip,
    hub::now,
    settings::{hex, random, unhex},
};

/// The phones of a few people, not every start of one.
const MOST: usize = 16;
/// Events not looked at yet; a printer makes a handful a day.
const NEWS: usize = 64;
/// What `/push/device` may send.
pub const BODY: usize = 16 * 1024;
/// Between two tests, and how long a phone may ask one to wait.
const TEST_GAP_MS: i64 = 3000;
const TEST_WAIT: u64 = 30;
/// Prints one phone follows.
const FOLLOWED: usize = 32;
/// After progress that did not get through, or never will like this.
const HELD_MS: i64 = 30_000;
const REFUSED_MS: i64 = 5 * 60 * 1000;
/// Seconds progress is worth telling: an urgent one is still news later.
const LIVE_TTL: [i64; 2] = [60, 600];
/// A clock that is set must be noticed.
const NAP: Duration = Duration::from_secs(30);

/// RemoteEvents.cpp `all_kinds`.
const KINDS: [&str; 8] = [
    "started",
    "paused",
    "resumed",
    "finished",
    "failed",
    "cancelled",
    "runout",
    "error",
];
/// What this hub does of what a registration may ask (`features`).
const FEATURES: [&str; 6] = [
    "priority_kinds",
    "all_events",
    "level_hint",
    "push_test",
    "wake",
    "live_activity",
];

/// A phone that wants to be told.
#[derive(Clone, Default, PartialEq)]
struct Device {
    id: String,
    platform: String,
    env: String,
    token: String,
    bundle: String,
    p256dh: String,
    auth: String,
    label: String,
    app: String,
    os: String,
    added: i64,
    /// The kinds that are urgent to its person, whatever the hub thinks.
    urgent: Vec<String>,
    /// It decides itself how each is shown. This hub has no filter of its
    /// own, so it is sent everything either way.
    all_events: bool,
    level_hint: bool,
    /// It wants the progress of prints while its app is closed.
    live: bool,
    /// What an iPhone lets a Live Activity be started with, if it does.
    start: String,
}

/// The progress of one print on one phone.
struct Tracked {
    device: String,
    printer: String,
    track: Track,
}

/// Progress to tell.
struct Telling {
    device: Device,
    printer: String,
    /// The activity it is for, on an iPhone.
    token: String,
    step: Step,
    row: Option<Value>,
    at: i64,
}

/// How the last one went, for the person at this computer.
#[derive(Clone, Default)]
struct Last {
    at: i64,
    error: String,
}

/// `text` as a name is kept: on one line, not longer than `most` bytes.
fn plain(value: &Value, most: usize) -> String {
    let text = value.as_str().unwrap_or_default();
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    clip(text.trim(), most).to_owned()
}

impl Device {
    /// What a phone sends, or what is wrong with it.
    fn asked(said: &Value) -> Result<Self, &'static str> {
        let text = |key: &str| said[key].as_str().unwrap_or_default().trim().to_owned();
        let device = Self {
            platform: text("platform"),
            token: text("token"),
            p256dh: text("p256dh").trim_end_matches('=').to_owned(),
            auth: text("auth").trim_end_matches('=').to_owned(),
            env: match said["env"].as_str() {
                Some("sandbox") => "sandbox".into(),
                _ => "production".into(),
            },
            bundle: plain(&said["bundle"], 200),
            label: plain(&said["label"], 60),
            app: plain(&said["app"], 32),
            os: plain(&said["os"], 32),
            // In the hub's order; a kind only a newer app knows is left out.
            urgent: (KINDS.iter())
                .filter(|kind| {
                    let listed = said["priority_kinds"].as_array();
                    listed.is_some_and(|all| all.iter().any(|k| k == *kind))
                })
                .map(ToString::to_string)
                .collect(),
            all_events: said["all_events"] == true,
            level_hint: said["level_hint"] == true,
            live: said["live_activity"]["enabled"] == true,
            ..Self::default()
        };
        let start = said["live_activity"]["start_token"].as_str().map(str::trim);
        let device = Self {
            start: start
                .filter(|token| device.is_apple() && device.live && live::is_token(token))
                .unwrap_or_default()
                .to_owned(),
            ..device
        };
        if !matches!(device.platform.as_str(), "apns" | "fcm") {
            return Err("platform must be apns or fcm");
        }
        if device.token.is_empty() || device.token.len() > 1024 {
            return Err("the device token is missing or implausible");
        }
        // It goes into an address at Apple's.
        let bad = |b: u8| !b.is_ascii_graphic() || matches!(b, b'/' | b'?' | b'#');
        if device.token.bytes().any(bad) {
            return Err("the device token has characters that cannot be in one");
        }
        if !crate::known::is_key(&device.p256dh) || !seal::is_auth(&device.auth) {
            return Err("p256dh must be a 65-byte uncompressed P-256 point and auth 16 bytes");
        }
        Ok(device)
    }

    fn kept(&self) -> Value {
        json!({
            "id": self.id, "platform": self.platform, "env": self.env, "token": self.token,
            "bundle": self.bundle, "p256dh": self.p256dh, "auth": self.auth, "label": self.label,
            "app": self.app, "os": self.os, "added": self.added, "priority_kinds": self.urgent,
            "all_events": self.all_events, "level_hint": self.level_hint,
            "live_activity": { "enabled": self.live, "start_token": self.start },
        })
    }

    fn is_apple(&self) -> bool {
        self.platform == "apns"
    }

    fn read(kept: &Value) -> Option<Self> {
        let mut device = Self::asked(kept).ok()?;
        device.id = kept["id"].as_str().filter(|id| !id.is_empty())?.to_owned();
        device.added = kept["added"].as_i64().unwrap_or(0);
        Some(device)
    }

    /// The same phone: by its token, or by its key when the platform gave
    /// it another token.
    fn is_same(&self, other: &Self) -> bool {
        self.platform == other.platform
            && (self.token == other.token || self.p256dh == other.p256dh)
    }

    fn listed(&self, kind: &str) -> bool {
        self.urgent.iter().any(|k| k == kind)
    }

    /// The notification of `event`, sealed for this phone.
    fn message(&self, event: &Value, text: &str, ids: &Ids) -> Result<Message, String> {
        let kind = event["kind"].as_str().unwrap_or_default();
        let printer = event["printer"]["id"].as_str().unwrap_or_default();
        let apple = self.is_apple();
        let grave = matches!(event["severity"].as_str(), Some("warning" | "error"));
        Ok(Message {
            platform: self.platform.clone(),
            token: self.token.clone(),
            env: self.env.clone(),
            bundle: self.bundle.clone(),
            sealed: seal::seal(&self.p256dh, &self.auth, text)?,
            collapse: ids.collapse(printer, kind),
            thread: ids.thread(printer),
            urgent: grave || self.listed(kind),
            ttl: lasts(kind),
            level: match apple && self.level_hint && self.listed(kind) {
                true => "time-sensitive",
                false => "",
            },
            // Each of them changes what the app shows of the print.
            wake: apple && KINDS.contains(&kind),
            live: Live::No,
        })
    }

    /// Progress, for the activity or the start `token` stands for.
    fn activity(&self, token: &str, aps: Value, urgent: bool) -> Message {
        Message {
            platform: self.platform.clone(),
            token: token.to_owned(),
            env: self.env.clone(),
            bundle: self.bundle.clone(),
            urgent,
            ttl: LIVE_TTL[usize::from(urgent)],
            live: Live::Activity(aps),
            ..Message::default()
        }
    }

    /// The same for Android, sealed.
    fn progress(&self, of: &Telling, ids: &Ids) -> Result<Message, String> {
        // Of a printer that is gone, or was out of reach for long, nobody
        // knows how it ended.
        let on = |row: &Value| Phase::of(row["state"].as_str().unwrap_or_default()).is_on();
        let known = (of.row.clone()).filter(|row| of.step.what != Do::End || !on(row));
        let row = known.unwrap_or_else(|| {
            json!({ "id": of.printer, "state": "standby", "status": "standby",
                "print_status": "standby", "online": false, "printing": false })
        });
        Ok(Message {
            platform: self.platform.clone(),
            token: self.token.clone(),
            bundle: self.bundle.clone(),
            sealed: seal::seal(&self.p256dh, &self.auth, &live::sealed_text(&row, of.at))?,
            collapse: ids.collapse(&of.printer, "progress"),
            urgent: of.step.urgent,
            ttl: LIVE_TTL[usize::from(of.step.urgent)],
            live: Live::Progress,
            ..Message::default()
        })
    }
}

/// Seconds a notification is worth telling: one that a print failed also to
/// a phone that was off for the night.
fn lasts(kind: &str) -> i64 {
    match kind {
        "started" | "resumed" => 300,
        "failed" | "error" | "runout" => 4 * 60 * 60,
        _ => 30 * 60,
    }
}

/// What the phone reads once it has opened it (`plaintext_for`).
fn text_of(event: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let (title, printer) = (text(&event["title"]), text(&event["printer"]["name"]));
    let (id, kind, code) = (
        text(&event["printer"]["id"]),
        text(&event["kind"]),
        text(&event["code"]),
    );
    let mut body = Some(text(&event["text"]))
        .filter(|body| !body.is_empty())
        .unwrap_or_else(|| title.clone());
    if !body.contains(&printer) {
        body = format!("{printer}: {body}");
    }
    if !code.is_empty() && !body.contains(&code) {
        body = format!("{body} ({code})");
    }
    let mut out = json!({
        "title": title,
        "body": body,
        "kind": kind,
        "severity": event["severity"],
        "tag": format!("{id}:{kind}"),
    });
    for (key, value) in [("printer", printer), ("printer_id", id), ("code", code)] {
        if !value.is_empty() {
            out[key] = json!(value);
        }
    }
    for key in ["id", "time", "uid"] {
        if !event[key].is_null() {
            out[key] = event[key].clone();
        }
    }
    let mut whole = out.to_string();
    if whole.len() > seal::MOST {
        out["body"] = json!(clip(&body, 400));
        whole = out.to_string();
    }
    if whole.len() > seal::MOST {
        whole = json!({ "title": clip(&title, 400), "body": "" }).to_string();
    }
    whole
}

struct State {
    on: bool,
    key: [u8; 32],
    devices: Vec<Device>,
    last: Vec<(String, Last)>,
    news: VecDeque<Value>,
    waiting: Queue,
    tracks: Vec<Tracked>,
    telling: VecDeque<Telling>,
    /// The printers there are.
    printers: Vec<String>,
    owner: Owner,
    /// Another hub on this computer tells of a printer.
    other: bool,
    working: bool,
    testing: bool,
    tested: i64,
    closing: bool,
    /// The hub's door is closed: an answer of a printer that was under way
    /// is not told, nor claimed.
    asleep: bool,
    /// Phones went, and the file still has them.
    unwritten: bool,
}

struct Inner {
    file: PathBuf,
    /// The way to the service, or why there is none.
    service: Result<Service, String>,
    state: Mutex<State>,
    changed: Condvar,
    /// Why what was kept could not be read.
    trouble: String,
}

/// The notifications of one hub. What is under way ends when it is dropped.
pub struct Push(Arc<Inner>);

/// What a registration changes in the list of known phones.
pub struct Registered {
    pub key: String,
    /// The key it had before, when it has another now.
    pub before: Option<String>,
    pub label: String,
}

impl Push {
    /// Those kept in `file`. They are on until they are turned off, as in
    /// the C++ application; the hub itself is off until it is turned on.
    pub fn open(
        file: PathBuf,
        claims: PathBuf,
        address: Option<&str>,
        identity: Option<Identity>,
    ) -> Result<Self, String> {
        let (read, trouble) = match std::fs::read(&file) {
            Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(read) if read.is_object() => (read, String::new()),
                // Never on again by accident.
                _ => (
                    json!({ "on": false }),
                    "The list of phones to notify cannot be read.".to_owned(),
                ),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (Value::Null, String::new())
            }
            Err(error) => (
                json!({ "on": false }),
                format!("{}: {error}", file.display()),
            ),
        };
        let service = match (address, identity) {
            (Some(address), Some(identity)) => Service::new(address, identity),
            _ => Err("This hub has no way to a push service.".into()),
        };
        let key = read["ids"].as_str().and_then(unhex);
        let kept = || read["devices"].as_array().into_iter().flatten().take(MOST);
        let mut state = State {
            on: read["on"].as_bool().unwrap_or(true),
            key: match key.and_then(|key| key.try_into().ok()) {
                Some(key) => key,
                None => random()?,
            },
            devices: kept().filter_map(Device::read).collect(),
            last: Vec::new(),
            news: VecDeque::new(),
            waiting: Queue::default(),
            tracks: kept().flat_map(Tracked::read).collect(),
            telling: VecDeque::new(),
            printers: Vec::new(),
            owner: Owner::new(claims),
            other: false,
            working: false,
            testing: false,
            tested: 0,
            closing: false,
            asleep: false,
            unwritten: false,
        };
        state.prune();
        Ok(Self(Arc::new(Inner {
            file,
            service,
            state: Mutex::new(state),
            changed: Condvar::new(),
            trouble,
        })))
    }

    /// The folder the hubs of this computer settle in who tells.
    pub fn claims() -> PathBuf {
        Owner::usual()
    }

    /// "Notifications on the phones" on or off.
    pub fn turn(&self, on: bool) -> Result<(), String> {
        let mut state = self.0.lock();
        let before = std::mem::replace(&mut state.on, on);
        if let Err(error) = self.0.save(&state) {
            state.on = before;
            return Err(error);
        }
        if !on {
            state.quiet();
        }
        Ok(())
    }

    /// Nothing more, of what has happened so far or happens, until
    /// [`Push::wake`]; the phones stay.
    pub fn hush(&self) {
        let mut state = self.0.lock();
        state.asleep = true;
        state.quiet();
    }

    pub fn wake(&self) {
        self.0.lock().asleep = false;
    }

    /// Whether a phone that registers now will be told.
    pub fn works(&self) -> bool {
        let open = (self.0.service.as_ref()).is_ok_and(|service| service.closed(now()).is_none());
        open && self.0.lock().on
    }

    /// For the person at this computer: no token, no key.
    pub fn state(&self) -> Value {
        let trouble = match &self.0.service {
            Ok(_) if !self.0.trouble.is_empty() => self.0.trouble.clone(),
            Ok(service) => service.trouble(),
            Err(why) => why.clone(),
        };
        let state = self.0.lock();
        let phones: Vec<Value> = (state.devices.iter())
            .map(|device| {
                let last = state.last.iter().find(|(id, _)| *id == device.id);
                let last = last.map(|(_, last)| last.clone()).unwrap_or_default();
                json!({
                    "id": device.id, "label": device.label, "app": device.app, "os": device.os,
                    "key": device.p256dh, "added": device.added, "sent": last.at, "error": last.error,
                })
            })
            .collect();
        json!({
            "on": state.on,
            "available": self.0.service.is_ok(),
            "trouble": trouble,
            "phones": phones,
            "waiting": state.waiting.len() + state.news.len(),
            "other_hub": state.other,
        })
    }

    /// `POST /push/device`: every start of an app says it again.
    pub fn register(&self, said: &Value) -> (u16, Value, Option<Registered>) {
        let refused = |status, why: &str| (status, json!({ "error": why }), None);
        let mut device = match Device::asked(said) {
            Ok(device) => device,
            Err(why) => return refused(400, why),
        };
        let mut state = self.0.lock();
        let same = state.devices.iter().position(|d| d.is_same(&device));
        let before = same.map(|at| state.devices[at].clone());
        match &before {
            Some(before) => {
                device.id.clone_from(&before.id);
                device.added = before.added;
            }
            None if state.devices.len() >= MOST => {
                return refused(
                    429,
                    "this hub is already pushing to as many devices as it will",
                );
            }
            None => {
                let Ok(id) = random::<8>() else {
                    return refused(500, "the system gave no random numbers");
                };
                (device.id, device.added) = (hex(&id), now());
            }
        }
        let registered = Registered {
            key: device.p256dh.clone(),
            before: (before.as_ref())
                .map(|b| b.p256dh.clone())
                .filter(|key| *key != device.p256dh),
            label: device.label.clone(),
        };
        let id = device.id.clone();
        if before.as_ref() != Some(&device) {
            let kept = state.devices.clone();
            // The token and the key may have been two rows.
            state.devices.retain(|d| !d.is_same(&device));
            state.devices.push(device);
            state.prune();
            if self.0.save(&state).is_err() {
                state.devices = kept;
                return refused(500, "the hub could not write its settings");
            }
        }
        state.last.retain(|(of, _)| *of != id);
        let answer = json!({
            "ok": true, "id": id, "count": state.devices.len(), "features": FEATURES,
        });
        (200, answer, Some(registered))
    }

    /// `DELETE /push/device`, by the app: the key of the phone that was
    /// there. Whether one was is not told to who asks, but whether the list
    /// could be written is.
    pub fn unregister(&self, said: &Value) -> (Option<String>, Result<(), String>) {
        let text = |key: &str| said[key].as_str().unwrap_or_default().trim();
        let (platform, token) = (text("platform"), text("token"));
        let is_it =
            |d: &Device| d.token == token && (platform.is_empty() || d.platform == platform);
        let (mut gone, kept) = self.remove(is_it);
        (gone.pop(), kept)
    }

    /// The person at this computer lets a phone go; all of them for none,
    /// as a new link does. They are told nothing more also when that could
    /// not be written, but then would be again after a restart.
    pub fn forget(&self, key: Option<&str>) -> Result<(), String> {
        let is_it = |device: &Device| key.is_none_or(|key| device.p256dh == key);
        self.remove(is_it).1
    }

    /// The keys of those that went.
    fn remove(&self, is_it: impl Fn(&Device) -> bool) -> (Vec<String>, Result<(), String>) {
        let mut state = self.0.lock();
        let (gone, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut state.devices)
            .into_iter()
            .partition(is_it);
        state.devices = stay;
        for device in &gone {
            state.waiting.forget(&device.id);
            state.last.retain(|(id, _)| *id != device.id);
        }
        state.prune();
        if state.devices.is_empty() {
            state.quiet();
        }
        let kept = match gone.is_empty() && !state.unwritten {
            true => Ok(()),
            false => self.0.save(&state),
        };
        // Asked again, it is written again.
        state.unwritten = kept.is_err();
        (gone.into_iter().map(|device| device.p256dh).collect(), kept)
    }

    /// Something happened on a printer, as `/events` tells it. `claim` is
    /// the printer's name between the hubs of this computer.
    pub fn event(&self, event: &Value, claim: impl FnOnce() -> String) {
        let wanted = |state: &State| state.tells() && !state.devices.is_empty();
        if self.0.service.is_err() || !wanted(&self.0.lock()) {
            return;
        }
        let claim = claim();
        let mut state = self.0.lock();
        if !wanted(&state) {
            return;
        }
        if !state.owner.claim(&claim) {
            state.other = true;
            return;
        }
        if state.news.len() >= NEWS {
            state.news.pop_front();
        }
        state.news.push_back(event.clone());
        self.0.work(&mut state);
    }

    /// The id a printer goes by where others can read it ("push_id").
    pub fn id(&self, printer: &str) -> String {
        Ids::new(&self.0.lock().key).thread(printer)
    }

    /// `POST /push/activity`: an activity the phone has, which this hub is
    /// to keep up to date (`register_activity`).
    pub fn activity(&self, said: &Value) -> (u16, Value) {
        let refused = |status, why: &str| (status, json!({ "error": why }));
        let text = |key: &str| said[key].as_str().unwrap_or_default().trim();
        let (token, printer) = (text("token"), text("printer"));
        let (activity, job) = (text("activity_token"), text("job"));
        if text("platform") != "apns" {
            return refused(
                400,
                "Live Activities are an iOS thing: platform must be apns",
            );
        }
        if token.is_empty() || printer.is_empty() || printer.len() > 200 {
            return refused(400, "name this phone's push token and the printer");
        }
        if !live::is_token(activity) {
            return refused(400, "activity_token must be the activity's hex push token");
        }
        if job.len() > 64 {
            return refused(400, "job must be the app's job key");
        }
        let now = now();
        let began = said["started_at"].as_f64().map_or(0, |s| s as i64);
        let began = Some(began.saturating_mul(1000)).filter(|ms| (1..=now).contains(ms));
        let mut state = self.0.lock();
        let Some(device) = (state.devices.iter()).find(|d| d.is_apple() && d.token == token) else {
            return refused(
                404,
                "this phone is not registered with the hub; it registers on its next launch",
            );
        };
        if !device.live {
            return refused(409, "Lock Screen updates are off for this phone");
        }
        let id = device.id.clone();
        let Some(printer) = state.named(printer) else {
            return refused(404, "this hub has no such printer");
        };
        let Some(track) = state.track(&id, &printer) else {
            return refused(429, "too many printers for one phone");
        };
        let before = track.kept(&printer);
        track.register(activity.to_owned(), job.to_owned(), began, now);
        // Every start of the app says it again.
        if before != track.kept(&printer) && self.0.save(&state).is_err() {
            return refused(500, "the hub could not write its settings");
        }
        (200, json!({ "ok": true, "printer": printer }))
    }

    /// `DELETE /push/activity`: it ended, or its person took it away.
    /// Whether there was one is not told.
    pub fn end_activity(&self, said: &Value) {
        let text = |key: &str| said[key].as_str().unwrap_or_default().trim();
        let mut state = self.0.lock();
        let is_it = |d: &&Device| d.is_apple() && d.token == text("token");
        let Some(id) = state.devices.iter().find(is_it).map(|d| d.id.clone()) else {
            return;
        };
        let printer = state.named(text("printer"));
        let is_it = |t: &&mut Tracked| t.device == id && Some(&t.printer) == printer.as_ref();
        if let Some(tracked) = state.tracks.iter_mut().find(is_it) {
            tracked.track.end(said["dismissed"] == true);
            // It is over on the phone either way.
            let _ = self.0.save(&state);
        }
    }

    /// The printers there are now: what was followed of others ends.
    pub fn printers(&self, ids: Vec<String>) {
        let mut state = self.0.lock();
        state.printers = ids;
        let mut gone: Vec<String> = (state.tracks.iter())
            .map(|tracked| tracked.printer.clone())
            .filter(|id| !state.printers.contains(id))
            .collect();
        gone.sort();
        gone.dedup();
        for id in gone {
            self.0.follow(&mut state, &id, None, "");
        }
    }

    /// A printer was asked; `row` is its row of `/summary`, and `claim` its
    /// name between the hubs of this computer.
    pub fn progress(&self, row: &Value, claim: &str) {
        let Some(id) = row["id"].as_str() else { return };
        let mut state = self.0.lock();
        if !state.devices.iter().any(|d| d.live) {
            return;
        }
        self.0.follow(&mut state, id, Some(row), claim);
    }

    /// `POST /push/test`: one to the phone that asks, now or a little
    /// later, so that it can be put away first. The answer waits for it.
    pub fn test(&self, said: &Value) -> (u16, Value) {
        let refused = |status, why: &str| (status, json!({ "error": why }));
        let text = |key: &str| said[key].as_str().unwrap_or_default().trim();
        let (platform, token) = (text("platform"), text("token"));
        let kind = Some(text("kind"))
            .filter(|k| !k.is_empty())
            .unwrap_or("failed");
        if !KINDS.contains(&kind) {
            return refused(400, "kind must be one of the event kinds");
        }
        if token.is_empty() {
            return refused(400, "name this device's push token");
        }
        let wait = Duration::from_secs(said["delay_s"].as_u64().unwrap_or(0).min(TEST_WAIT));
        let mut state = self.0.lock();
        let is_it =
            |d: &&Device| d.token == token && (platform.is_empty() || d.platform == platform);
        let Some(device) = state.devices.iter().find(is_it).cloned() else {
            return refused(
                404,
                "this device is not registered with the hub; open the app once so it registers",
            );
        };
        if state.testing || now() - state.tested < TEST_GAP_MS {
            return refused(429, "one test at a time; try again in a few seconds");
        }
        state.testing = true;
        let _testing = Testing(&self.0);
        let (state, _) = (self.0.changed)
            .wait_timeout_while(state, wait, |state| !state.closing)
            .unwrap_or_else(PoisonError::into_inner);
        let (closing, on) = (state.closing || state.asleep, state.on);
        let there = state.devices.iter().any(|d| d.id == device.id);
        drop(state);
        if closing {
            return refused(503, "the hub is stopping");
        }
        (200, self.0.tried(&device, kind, on && there))
    }
}

/// A test under way, over however it ends.
struct Testing<'a>(&'a Inner);

impl Drop for Testing<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        (state.testing, state.tested) = (false, now());
    }
}

/// The thread that sends. Should it break, the next thing to tell starts
/// another; what it had in hand is lost with it.
struct Working<'a>(&'a Inner);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        // Ended as it should, it has said so itself, with the lock held in
        // which it saw that nothing waits.
        if std::thread::panicking() {
            let mut state = self.0.lock();
            state.working = false;
            state.telling.clear();
            for tracked in &mut state.tracks {
                tracked.track.busy = false;
            }
        }
    }
}

impl Drop for Push {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.closing = true;
        state.quiet();
        self.0.changed.notify_all();
    }
}

impl State {
    /// Whether phones are told of anything now.
    fn tells(&self) -> bool {
        self.on && !self.closing && !self.asleep
    }

    /// Nothing more of what has not been sent, and other hubs may tell.
    fn quiet(&mut self) {
        self.news.clear();
        self.waiting.clear();
        self.telling.clear();
        for tracked in &mut self.tracks {
            tracked.track.busy = false;
        }
        self.owner.release();
        self.other = false;
    }

    /// Nothing is followed for a phone that went or wants it no more.
    fn prune(&mut self) {
        let devices = &self.devices;
        let wanted = |id: &str| devices.iter().any(|d| d.live && d.id == id);
        self.tracks.retain(|t| wanted(&t.device));
        self.telling.retain(|t| wanted(&t.device.id));
    }

    /// Whether the phone still wants to be told this, as it is now.
    fn wants(&self, of: &Telling) -> bool {
        let Telling { device, .. } = of;
        let is_it = |d: &Device| {
            d.id == device.id && d.token == device.token && d.live && d.start == device.start
        };
        let track = |t: &Tracked| {
            t.device == device.id && t.printer == of.printer && t.track.token == of.token
        };
        self.tells() && self.devices.iter().any(is_it) && self.tracks.iter().any(track)
    }

    /// The printer a phone means, by its id or by the one it was sent.
    fn named(&self, given: &str) -> Option<String> {
        let ids = Ids::new(&self.key);
        let mut all = self.printers.iter();
        all.find(|id| *id == given || ids.thread(id) == given)
            .cloned()
    }

    /// What is followed there of what is told.
    fn known(&mut self, of: &Telling) -> Option<&mut Track> {
        let is_it = |t: &&mut Tracked| t.device == of.device.id && t.printer == of.printer;
        (self.tracks.iter_mut().find(is_it)).map(|tracked| &mut tracked.track)
    }

    fn track(&mut self, device: &str, printer: &str) -> Option<&mut Track> {
        let is_it = |t: &Tracked| t.device == device && t.printer == printer;
        let at = match self.tracks.iter().position(is_it) {
            Some(at) => at,
            None if self.tracks.iter().filter(|t| t.device == device).count() >= FOLLOWED => {
                return None;
            }
            None => {
                self.tracks.push(Tracked {
                    device: device.to_owned(),
                    printer: printer.to_owned(),
                    track: Track::default(),
                });
                self.tracks.len() - 1
            }
        };
        Some(&mut self.tracks[at].track)
    }

    fn told(&mut self, id: &str, error: &str) {
        self.last.retain(|(of, _)| of != id);
        let last = Last {
            at: now(),
            error: error.to_owned(),
        };
        self.last.push((id.to_owned(), last));
    }
}

impl Tracked {
    fn read(device: &Value) -> Vec<Self> {
        let all = device["activities"].as_array().into_iter().flatten();
        all.filter_map(Track::read)
            .take(FOLLOWED)
            .map(|(printer, track)| Self {
                device: device["id"].as_str().unwrap_or_default().to_owned(),
                printer,
                track,
            })
            .collect()
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, state: &State) -> Result<(), String> {
        let said = |error: std::io::Error| format!("{}: {error}", self.file.display());
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).map_err(said)?;
        }
        let devices = state.devices.iter().map(|device| {
            let mut kept = device.kept();
            let of = state.tracks.iter().filter(|t| t.device == device.id);
            let of: Vec<Value> = of.filter_map(|t| t.track.kept(&t.printer)).collect();
            if !of.is_empty() {
                kept["activities"] = json!(of);
            }
            kept
        });
        let whole = json!({
            "on": state.on,
            "ids": hex(&state.key),
            "devices": devices.collect::<Vec<_>>(),
        });
        write_whole(&self.file, whole.to_string().as_bytes(), true).map_err(said)
    }

    /// Sees to it that somebody sends what there is.
    fn work(self: &Arc<Self>, state: &mut State) {
        if !state.working {
            let inner = self.clone();
            let thread = std::thread::Builder::new().name("hub-push".into());
            state.working = thread.spawn(move || inner.run()).is_ok();
        }
        self.changed.notify_all();
    }

    /// What each phone that follows prints is to be told of this one now
    /// (`live_activity_tick`).
    fn follow(
        self: &Arc<Self>,
        state: &mut State,
        printer: &str,
        row: Option<&Value>,
        claim: &str,
    ) {
        if self.service.is_err() || !state.tells() {
            return;
        }
        let at = now();
        for device in state.devices.clone().into_iter().filter(|d| d.live) {
            let Some(track) = state.track(&device.id, printer) else {
                continue;
            };
            let can_start = !device.start.is_empty();
            if let Some(step) = track.next(row, !device.is_apple(), can_start, at) {
                // An activity the phone has was given to this hub. Whatever
                // else another hub of this computer may be telling already.
                let own = !track.token.is_empty();
                if !own && !state.owner.claim(claim) {
                    state.other = true;
                    continue;
                }
                let Some(track) = state.track(&device.id, printer) else {
                    continue;
                };
                track.busy = true;
                let token = track.token.clone();
                state.telling.push_back(Telling {
                    device,
                    printer: printer.to_owned(),
                    token,
                    step,
                    row: row.cloned(),
                    at,
                });
            }
        }
        (state.tracks).retain(|t| t.printer != printer || !t.track.is_empty());
        if !state.telling.is_empty() {
            self.work(state);
        }
    }

    /// Tells it, once: by the time of another try there is newer.
    fn show(&self, of: &Telling, ids: &Ids) {
        let (step, device) = (&of.step, &of.device);
        let mut ended = false;
        // The phone may have gone, or the switch been turned, meanwhile.
        let wanted = || {
            let mut state = self.lock();
            let wanted = state.wants(of);
            if !wanted && let Some(track) = state.known(of) {
                track.busy = false;
            }
            wanted
        };
        if !wanted() {
            return;
        }
        let answer = if device.is_apple() {
            let start = matches!(step.what, Do::Start | Do::Restart);
            let end = match step.what {
                Do::Update | Do::Repeat => Some(step.content.update(of.at)),
                Do::End | Do::Restart => Some(step.content.end(of.at, step.gone)),
                Do::Start => None,
            };
            let first = end.map(|aps| self.send(&device.activity(&of.token, aps, step.urgent)));
            match first {
                Some(answer) if !start || !answer.ok => answer,
                first => {
                    ended = first.is_some();
                    if ended && !wanted() {
                        let mut state = self.lock();
                        if let Some(track) = state.known(of).filter(|t| t.token == of.token) {
                            track.end(false);
                            let _ = self.save(&state);
                        }
                        return;
                    }
                    let aps = step.content.start(&ids.thread(&of.printer), of.at);
                    self.send(&device.activity(&device.start, aps, true))
                }
            }
        } else {
            match device.progress(of, ids) {
                Ok(message) => self.send(&message),
                Err(error) => Answer {
                    status: 400,
                    error,
                    ..Answer::default()
                },
            }
        };
        self.shown(of, &answer, ended);
    }

    /// What the answer means for the print on that phone (`la_record`).
    /// `ended`: the old activity is over, and `answer` is of the new one.
    fn shown(&self, of: &Telling, answer: &Answer, ended: bool) {
        let mut state = self.lock();
        let Some(track) = state.known(of) else {
            return;
        };
        track.busy = false;
        let (before, android) = (track.kept(&of.printer), !of.device.is_apple());
        let starting = ended || of.step.what == Do::Start;
        // The phone may have another by now.
        if track.token != of.token {
            if starting {
                track.answered_late(of.row.as_ref());
            }
            return;
        }
        let mut start_gone = false;
        if answer.ok {
            track.done(&of.step, of.row.as_ref(), android, of.at);
        } else {
            if ended {
                track.end(false);
            }
            // No answer, or one of something on the way there: it may have
            // got through.
            if starting && !answer.upstream && (answer.status == 0 || answer.status >= 500) {
                track.unclear(of.row.as_ref(), of.at);
            }
            let wait = match answer.next() {
                Next::Gone if starting => {
                    start_gone = true;
                    0
                }
                // Its person took it away, or the phone ended it.
                Next::Gone if !android => {
                    track.end(of.step.what != Do::End);
                    0
                }
                Next::Later => answer.retry_after.unwrap_or(0).max(0) * 1000,
                _ => REFUSED_MS,
            };
            track.held = of.at + wait.max(HELD_MS);
        }
        let changed = before != track.kept(&of.printer);
        // Of a printer that is gone nobody asks again.
        state.tracks.retain(|t| !t.track.is_empty());
        if start_gone {
            let devices = state.devices.iter_mut();
            for device in devices.filter(|d| d.start == of.device.start) {
                device.start.clear();
            }
        }
        if changed || start_gone {
            // Lost with the hub, it is found out again.
            let _ = self.save(&state);
        }
    }

    fn run(&self) {
        let _working = Working(self);
        let mut state = self.lock();
        loop {
            if state.closing {
                break;
            }
            if let Some(event) = state.news.pop_front() {
                let devices = state.devices.clone();
                let ids = Ids::new(&state.key);
                drop(state);
                self.tell(&event, &devices, &ids);
                state = self.lock();
                continue;
            }
            if let Some(one) = state.telling.pop_front() {
                let ids = Ids::new(&state.key);
                drop(state);
                self.show(&one, &ids);
                state = self.lock();
                continue;
            }
            if let Some((one, late)) = state.waiting.due(now()) {
                if late {
                    state.told(&one.device, "Given up: the push service did not answer.");
                    continue;
                }
                drop(state);
                let answer = self.send(&one.message);
                let (device, token) = (one.device.clone(), one.message.token.clone());
                self.settle(&device, &token, &answer, || one.again(now(), &answer));
                state = self.lock();
                continue;
            }
            let Some(next) = state.waiting.next() else {
                break;
            };
            let wait = Duration::from_millis(u64::try_from(next - now()).unwrap_or(0));
            (state, _) = (self.changed)
                .wait_timeout(state, wait.clamp(Duration::from_millis(1), NAP))
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.working = false;
    }

    fn tell(&self, event: &Value, devices: &[Device], ids: &Ids) {
        let text = text_of(event);
        for device in devices {
            {
                // It may have gone while another was told.
                let state = self.lock();
                if !state.tells() || !state.devices.iter().any(|d| d.id == device.id) {
                    continue;
                }
            }
            // Its time runs from when it happened, not from when it is told:
            // others may have been in the way.
            let since = event["time"].as_i64().unwrap_or(i64::MAX).min(now());
            match device.message(event, &text, ids) {
                Ok(message) if since + message.ttl * 1000 <= now() => {
                    self.lock().told(&device.id, "Too late to be told.");
                }
                Ok(message) => {
                    let answer = self.send(&message);
                    self.settle(&device.id, &device.token, &answer, || {
                        Waiting::after(&device.id, message, since, now(), &answer)
                    });
                }
                Err(error) => self.lock().told(&device.id, &error),
            }
        }
    }

    fn send(&self, message: &Message) -> Answer {
        match &self.service {
            Ok(service) => service.send(message, now),
            Err(_) => Answer::default(),
        }
    }

    /// What an answer means for the phone. One that went while it was asked
    /// is not tried again (the C++ hub does: its queue has not got it then),
    /// and what is said of a token it has no more is not said of the phone.
    fn settle(
        &self,
        id: &str,
        token: &str,
        answer: &Answer,
        later: impl FnOnce() -> Option<Waiting>,
    ) {
        let mut state = self.lock();
        let there = |d: &Device| d.id == id && d.token == token;
        if !state.tells() || !state.devices.iter().any(there) {
            return;
        }
        match answer.next() {
            Next::Gone => {
                state.devices.retain(|d| d.id != id);
                state.waiting.forget(id);
                state.last.retain(|(of, _)| of != id);
                state.prune();
                let _ = self.save(&state);
            }
            Next::Later => {
                state.told(id, &answer.error);
                if let Some(out) = later().and_then(|one| state.waiting.push(one)) {
                    state.told(&out.device, "Too many newer notifications were waiting.");
                }
            }
            _ => state.told(id, &answer.error),
        }
    }

    /// The test's answer. It is number 0, which no app keeps.
    fn tried(&self, device: &Device, kind: &str, on: bool) -> Value {
        let severity = match kind {
            "failed" | "error" => "error",
            "paused" | "runout" => "warning",
            _ => "info",
        };
        let failed = |error: &str| json!({ "ok": false, "status": 0, "error": error });
        if !on {
            return failed("notifications are turned off on the hub");
        }
        if let Err(why) = &self.service {
            return failed(why);
        }
        let event = json!({
            "id": 0,
            "time": now(),
            "kind": kind,
            "severity": severity,
            "title": format!("Test: {kind}"),
            "text": format!("A test \"{kind}\" notification from the hub, sent to this phone only."),
            "printer": { "id": "test", "name": "Test printer", "kind": "printhost" },
        });
        let ids = Ids::new(&self.lock().key);
        let message = match device.message(&event, &text_of(&event), &ids) {
            Ok(message) => message,
            Err(why) => return failed(&why),
        };
        // Once: somebody waits for the answer.
        let answer = self.send(&message);
        self.settle(&device.id, &device.token, &answer, || None);
        json!({
            "ok": answer.ok,
            "status": answer.status,
            "host": answer.host,
            "error": answer.error,
            "kind": kind,
            "severity": severity,
            "priority": if message.urgent { 10 } else { 5 },
            "ttl": message.ttl,
            "interruption_level": message.level,
            "content_available": message.wake,
            "mode": "hosted",
        })
    }
}

#[cfg(test)]
#[path = "push_tests.rs"]
pub(crate) mod tests;
