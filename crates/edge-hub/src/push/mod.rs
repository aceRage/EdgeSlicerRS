//! Notifications on the phones (the C++ application's AppPush.cpp, as a hub
//! without keys of its own has them): a phone registers its push token and
//! the public half of a key pair it made; what happens on a printer is
//! sealed with that key and handed to EdgeSlicer's push service.
//!
//! Nobody is asked anything until a phone has registered, and nothing runs
//! while there is nothing to send: a thread is started for what happened and
//! ends when it is told. What is kept is written when a phone registers or
//! goes, not when something is sent.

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

use owner::Owner;
pub use owner::{by_address, shared};
use seal::Ids;
pub use service::{ADDRESS, Identity};
use service::{Answer, Message, Next, Queue, Service, Waiting};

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
const FEATURES: [&str; 5] = [
    "priority_kinds",
    "all_events",
    "level_hint",
    "push_test",
    "wake",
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
            ..Self::default()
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
        })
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
        let apple = self.platform == "apns";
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
        let devices = read["devices"].as_array().into_iter().flatten();
        let state = State {
            on: read["on"].as_bool().unwrap_or(true),
            key: match key.and_then(|key| key.try_into().ok()) {
                Some(key) => key,
                None => random()?,
            },
            devices: devices.filter_map(Device::read).take(MOST).collect(),
            last: Vec::new(),
            news: VecDeque::new(),
            waiting: Queue::default(),
            owner: Owner::new(claims),
            other: false,
            working: false,
            testing: false,
            tested: 0,
            closing: false,
            asleep: false,
            unwritten: false,
        };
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
        let open = (self.0.service.as_ref()).is_ok_and(|service| service.closed().is_none());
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
            self.0.lock().working = false;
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
        self.owner.release();
        self.other = false;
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

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, state: &State) -> Result<(), String> {
        let said = |error: std::io::Error| format!("{}: {error}", self.file.display());
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).map_err(said)?;
        }
        let whole = json!({
            "on": state.on,
            "ids": hex(&state.key),
            "devices": state.devices.iter().map(Device::kept).collect::<Vec<_>>(),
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
