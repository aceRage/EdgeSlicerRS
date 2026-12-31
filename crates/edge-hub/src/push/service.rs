//! The way to a phone: EdgeSlicer's push service (HostedProvider.cpp). Apple
//! and Google take notifications for an app only from who publishes it, so
//! the service holds those keys and passes on what a hub hands it. It is
//! given a phone's push token, a sealed text nobody but the phone can read,
//! and ids that tell nothing; and who the hub is, which signs each request
//! with the key its `hubid` comes from.
//!
//! No text of an error holds a token or a sealed text: they are taken out
//! before an answer is even read.

use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

use edge_devices::test_mode;
use ring::signature::Ed25519KeyPair;
use serde_json::{Value, json};

use crate::{
    known::b64url,
    settings::{hex, random},
};

pub const ADDRESS: &str = "https://push.edgeslicer.com";

const CONNECT: Duration = Duration::from_secs(5);
const WHOLE: Duration = Duration::from_secs(20);
/// An answer is a few lines; more is not one.
const LIMIT: u64 = 64 * 1024;
/// Notifications waiting for the service, and for how long at most.
pub const WAITING: usize = 32;
const GIVE_UP_MS: i64 = 30 * 60 * 1000;
/// How long a service that suspended this hub is left alone.
const SUSPENDED_MS: i64 = 24 * 60 * 60 * 1000;

/// Who the hub is to the service.
pub struct Identity {
    pub hubid: String,
    /// In hexadecimal digits, as `/pair` tells it.
    pub public_key: String,
    pub pair: Ed25519KeyPair,
}

/// One notification for one phone, sealed already.
#[derive(Clone, Default)]
pub struct Message {
    /// "apns" or "fcm".
    pub platform: String,
    pub token: String,
    /// Apple's "production" or "sandbox".
    pub env: String,
    pub bundle: String,
    pub sealed: String,
    pub collapse: String,
    pub thread: String,
    pub urgent: bool,
    /// Seconds it is worth telling.
    pub ttl: i64,
    /// "time-sensitive", when the phone asked for the hint.
    pub level: &'static str,
    /// Wakes the app beside the alert.
    pub wake: bool,
    pub live: Live,
}

/// Whether it tells the progress of a print, and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Live {
    #[default]
    No,
    /// Sealed, for Android.
    Progress,
    /// Apple's, which the phone's system reads itself: the `aps`.
    Activity(Value),
}

/// The very bytes that are signed and sent.
pub fn body_of(message: &Message, seconds: i64, nonce: &str) -> String {
    let apple = message.platform == "apns";
    let mut body = json!({
        "v": 1,
        "op": "send",
        "ts": seconds,
        "nonce": nonce,
        "platform": message.platform,
        "token": message.token,
        "bundle": message.bundle,
        "e": message.sealed,
        "collapse": message.collapse,
        "thread": message.thread,
        "priority": if message.urgent { 10 } else { 5 },
        "ttl": message.ttl.clamp(0, 86400),
    });
    match &message.live {
        Live::No => {}
        Live::Progress => body["push_type"] = json!("progress"),
        Live::Activity(aps) => {
            body["push_type"] = json!("liveactivity");
            body["la"] = aps.clone();
            if let Some(body) = body.as_object_mut() {
                for key in ["e", "collapse", "thread"] {
                    body.remove(key);
                }
            }
        }
    }
    if apple {
        body["env"] = json!(match message.env.as_str() {
            "sandbox" => "sandbox",
            _ => "production",
        });
        if !message.level.is_empty() {
            body["level"] = json!(message.level);
        }
        if message.wake {
            body["wake"] = json!(true);
        }
    }
    body.to_string()
}

/// What came back over the wire; `status` 0 when nothing did.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub retry_after: Option<i64>,
}

/// The service's answer to one request (`parse_answer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub ok: bool,
    /// 0 when it was not the service that answered.
    pub status: i64,
    /// The platform says that the phone is not there any more.
    pub gone: bool,
    pub code: String,
    /// Apple or Google answered, not the service itself.
    pub upstream: bool,
    pub retry_after: Option<i64>,
    pub server_time: Option<i64>,
    /// Whose answer it is, for `/push/test`.
    pub host: String,
    pub error: String,
}

/// What to do with an answer (`Next`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Done,
    /// The phone is gone: its row goes.
    Gone,
    WithKey,
    WithClock,
    WithNonce,
    Later,
    Drop,
    /// The day's share is used up, or the service has no keys.
    Quota,
    Suspended,
    /// Something is wrong here, not there.
    Fault,
}

fn one_line(text: &str, most: usize) -> String {
    let line: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    crate::events::clip(&line.join(" "), most).to_owned()
}

/// `text` without what must not be seen of `message`.
fn scrubbed(mut text: String, message: Option<&Message>) -> String {
    let Some(message) = message else {
        return text;
    };
    for secret in [&message.token, &message.sealed, &message.thread] {
        if secret.len() >= 6 {
            text = text.replace(secret.as_str(), "***");
        }
    }
    text
}

impl Answer {
    pub fn read(reply: &Reply, host: &str) -> Self {
        let mut answer = Self {
            host: host.to_owned(),
            retry_after: reply.retry_after,
            ..Self::default()
        };
        let read: Value = serde_json::from_str(&reply.body).unwrap_or_default();
        if read.get("status").is_none() {
            answer.error = match reply.status {
                0 => "The push service could not be reached.".into(),
                status => format!("The push service is not answering (HTTP {status})."),
            };
            return answer;
        }
        let text = |key: &str| read[key].as_str().unwrap_or_default();
        answer.status = read["status"].as_i64().unwrap_or(reply.status.into());
        answer.ok = read["ok"] == true;
        answer.code = one_line(text("error"), 80);
        answer.upstream = matches!(text("source"), "apns" | "fcm");
        // These two are most often a mix-up of Apple's two services: the
        // phone is there, and stays.
        let mixed_up = matches!(text("error"), "BadDeviceToken" | "DeviceTokenNotForTopic");
        answer.gone = read["gone"] == true && text("source") != "forwarder" && !mixed_up;
        if !answer.ok {
            answer.error = match answer.code.as_str() {
                "" => format!("HTTP {}", answer.status),
                code => code.to_owned(),
            };
            let message = one_line(text("message"), 240);
            if !message.is_empty() {
                answer.error = format!("{}: {message}", answer.error);
            }
        }
        if !text("host").is_empty() {
            answer.host = one_line(text("host"), 100);
        }
        if let Some(seconds) = read["retry_after"].as_f64() {
            answer.retry_after = Some(seconds.clamp(0.0, 86400.0) as i64);
        }
        answer.server_time = read["server_time"].as_i64();
        answer
    }

    pub fn next(&self) -> Next {
        if self.ok {
            return Next::Done;
        }
        if self.status == 0 {
            return Next::Later;
        }
        if self.gone {
            return Next::Gone;
        }
        let code = self.code.as_str();
        match self.status {
            429 | 500.. if self.upstream => Next::Later,
            _ if self.upstream => Next::Drop,
            401 => match code {
                "unknown_hub" => Next::WithKey,
                "stale_timestamp" => Next::WithClock,
                _ => Next::Fault,
            },
            403 if code == "suspended" => Next::Suspended,
            405 => Next::Fault,
            409 => Next::WithNonce,
            429 if matches!(code, "daily_quota" | "device_limit") => Next::Quota,
            429 => Next::Later,
            503 if code == "credentials_not_installed" => Next::Quota,
            500.. => Next::Later,
            _ => Next::Drop,
        }
    }
}

/// How long to wait before the next try, after `tries` of them were made
/// again already; `jitter` is between -1 and 1.
pub fn wait_ms(tries: usize, jitter: f64) -> i64 {
    let step = [5_000.0, 30_000.0, 120_000.0, 300_000.0][tries.min(3)];
    (step * (1.0 + 0.2 * jitter.clamp(-1.0, 1.0))).round() as i64
}

fn jitter() -> f64 {
    random::<2>().map_or(0.0, |bytes| {
        f64::from(u16::from_be_bytes(bytes)) / 32767.5 - 1.0
    })
}

/// A notification that waits for the service. In memory alone: it holds a
/// phone's token, and a hub started again has news of its own.
pub struct Waiting {
    pub device: String,
    pub message: Message,
    first: i64,
    next: i64,
    tries: usize,
}

impl Waiting {
    /// One the service could not take at `first`, tried again when it says
    /// or as the schedule has it. None when that is too late to be news.
    pub fn after(
        device: &str,
        message: Message,
        first: i64,
        now: i64,
        answer: &Answer,
    ) -> Option<Self> {
        let waiting = Self {
            device: device.to_owned(),
            message,
            first,
            next: now,
            tries: 0,
        };
        waiting.put_off(now, answer)
    }

    fn put_off(mut self, now: i64, answer: &Answer) -> Option<Self> {
        let asked = answer.retry_after.unwrap_or(0).max(0) * 1000;
        self.next = now + wait_ms(self.tries, jitter()).max(asked);
        (self.next < self.end()).then_some(self)
    }

    /// The same after one more try that did not get through.
    pub fn again(mut self, now: i64, answer: &Answer) -> Option<Self> {
        self.tries += 1;
        self.put_off(now, answer)
    }

    fn end(&self) -> i64 {
        self.first + (self.message.ttl.max(0) * 1000).min(GIVE_UP_MS)
    }
}

/// Those that wait, the oldest first.
#[derive(Default)]
pub struct Queue(VecDeque<Waiting>);

impl Queue {
    /// Adds one, and gives back the one that had to make room.
    pub fn push(&mut self, one: Waiting) -> Option<Waiting> {
        self.0.push_back(one);
        (self.0.len() > WAITING)
            .then(|| self.0.pop_front())
            .flatten()
    }

    /// The next that is due, and whether it is too old by now.
    pub fn due(&mut self, now: i64) -> Option<(Waiting, bool)> {
        let at = (self.0.iter()).position(|one| now >= one.next.min(one.end()))?;
        let one = self.0.remove(at)?;
        let late = now >= one.end();
        Some((one, late))
    }

    pub fn next(&self) -> Option<i64> {
        self.0.iter().map(|one| one.next.min(one.end())).min()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn forget(&mut self, device: &str) {
        self.0.retain(|one| one.device != device);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// What the service last said of this hub.
#[derive(Default)]
struct Told {
    /// Its clock less this one's, in seconds.
    ahead: i64,
    /// Why it takes nothing from this hub, and until when it is not asked
    /// again.
    suspended: Option<(String, i64)>,
    /// Nothing more today: until when, and in its words. The service counts
    /// progress for itself, so that never keeps a notification back.
    spent: [Option<(i64, String)>; 2],
    /// Something a person should know of, until a request gets through.
    trouble: String,
}

/// The way there. `Post` is the web, or a test's.
pub type Post = Box<dyn Fn(&str, &[(&str, &str)], &str) -> Reply + Send + Sync>;

pub struct Service {
    address: String,
    identity: Identity,
    post: Post,
    told: Mutex<Told>,
}

/// The host in an address, without its port.
fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// Phones' tokens go over TLS alone; a test's service on this computer has
/// none, and is taken in a test copy only.
fn is_allowed(address: &str) -> bool {
    let clean = address.len() <= 200 && address.bytes().all(|b| b.is_ascii_graphic());
    let host = host_of(address);
    clean
        && !host.is_empty()
        && (address.starts_with("https://")
            || address.starts_with("http://")
                && test_mode::loopback_host(host)
                && (cfg!(test) || test_mode::enabled()))
}

/// Through the web. What went wrong is not told in the client's words: they
/// can hold an address of this network's own.
fn over_the_web(agent: &ureq::Agent, address: &str, headers: &[(&str, &str)], body: &str) -> Reply {
    let mut request = agent.post(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let Ok(mut answer) = request.send(body) else {
        return Reply::default();
    };
    let after = answer.headers().get("retry-after");
    Reply {
        status: answer.status().as_u16(),
        retry_after: after.and_then(|value| seconds(value.to_str().ok()?)),
        body: (answer.body_mut().with_config())
            .limit(LIMIT)
            .read_to_string()
            .unwrap_or_default(),
    }
}

fn suspension(why: &str) -> String {
    match why {
        "" => "The push service has suspended this hub.".to_owned(),
        why => format!("The push service has suspended this hub: {why}"),
    }
}

/// A "Retry-After", within a day like the one in the answer itself.
fn seconds(text: &str) -> Option<i64> {
    Some(text.trim().parse::<i64>().ok()?.clamp(0, 86400))
}

/// The client, kept from the first request on: its list of trusted
/// certificates is made once, and only by a hub that has something to send.
fn web() -> Post {
    let kept = OnceLock::new();
    let make = || {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // The request is signed for the one it goes to.
            .max_redirects(0)
            // The service learns the hub's id, and nothing of the computer.
            .user_agent("")
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(WHOLE))
            .build();
        test_mode::agent(config)
    };
    Box::new(move |address, headers, body| {
        over_the_web(kept.get_or_init(make), address, headers, body)
    })
}

impl Service {
    pub fn new(address: &str, identity: Identity) -> Result<Self, String> {
        Self::through(address, identity, web())
    }

    pub fn through(address: &str, identity: Identity, post: Post) -> Result<Self, String> {
        let address = address.trim().trim_end_matches('/');
        if !is_allowed(address) {
            return Err("The push service's address must begin with https://.".into());
        }
        Ok(Self {
            address: address.to_owned(),
            identity,
            post,
            told: Mutex::default(),
        })
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why it takes nothing from this hub now, if it does not. A day later
    /// it is asked again (the C++ client asks when somebody looks at it).
    pub fn closed(&self, now: i64) -> Option<String> {
        let told = self.told();
        let suspended = told.suspended.as_ref();
        (suspended.filter(|(_, until)| *until > now)).map(|(why, _)| suspension(why))
    }

    /// What a person should know of, or nothing.
    pub fn trouble(&self) -> String {
        let told = self.told();
        // Also when it may be asked again: nobody has heard better yet.
        (told.suspended.as_ref()).map_or_else(|| told.trouble.clone(), |(why, _)| suspension(why))
    }

    /// One signed request, with a time and a number of its own: one sent
    /// again is another one.
    fn once(&self, op: &str, message: Option<&Message>, with_key: bool, now: i64) -> Answer {
        let host = host_of(&self.address);
        let Ok(nonce) = random::<16>() else {
            return Answer {
                error: "The system gave no random numbers.".into(),
                ..Answer::default()
            };
        };
        let (seconds, nonce) = (now / 1000 + self.told().ahead, hex(&nonce));
        let key = self.identity.public_key.as_str();
        let body = match message {
            Some(message) => body_of(message, seconds, &nonce),
            None => json!({ "v": 1, "op": op, "ts": seconds, "nonce": nonce, "pubkey": key })
                .to_string(),
        };
        let signed = b64url(self.identity.pair.sign(body.as_bytes()).as_ref());
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("X-Hub-Id", self.identity.hubid.as_str()),
            ("X-Hub-Sig", signed.as_str()),
        ];
        if with_key {
            headers.push(("X-Hub-Key", key));
        }
        let mut reply = (self.post)(&format!("{}/v1/{op}", self.address), &headers, &body);
        reply.body = scrubbed(reply.body, message);
        Answer::read(&reply, host)
    }

    /// Sends one, with the tries the protocol wants made at once: a hub it
    /// does not know yet, a clock that is off, a number used before; each
    /// once (`HostedProvider::call`).
    pub fn send(&self, message: &Message, now: impl Fn() -> i64) -> Answer {
        let refused = |status, error| Answer {
            status,
            error,
            // Nobody was asked: it is not for later.
            code: "daily_quota".into(),
            host: host_of(&self.address).to_owned(),
            ..Answer::default()
        };
        if let Some(why) = self.closed(now()) {
            return refused(403, why);
        }
        let share = usize::from(message.live != Live::No);
        if let Some((until, why)) = &self.told().spent[share]
            && *until > now()
        {
            return refused(429, why.clone());
        }
        let (mut key, mut clock, mut nonce) = (false, false, false);
        let answer = loop {
            let answer = self.once("send", Some(message), true, now());
            match answer.next() {
                Next::WithKey if !key => {
                    key = true;
                    self.once("register", None, false, now());
                }
                Next::WithClock if !clock && answer.server_time.is_some_and(|time| time > 0) => {
                    clock = true;
                    self.told().ahead = answer.server_time.unwrap_or(0) - now() / 1000;
                }
                Next::WithNonce if !nonce => nonce = true,
                _ => break answer,
            }
        };
        self.note(&answer, share, now());
        answer
    }

    fn note(&self, answer: &Answer, share: usize, now: i64) {
        let mut told = self.told();
        match answer.next() {
            Next::Done => {
                told.trouble.clear();
                told.suspended = None;
                told.spent[share] = None;
            }
            Next::Suspended => {
                let why = answer.error.split_once(": ").map_or("", |(_, why)| why);
                told.suspended = Some((why.to_owned(), now + SUSPENDED_MS));
            }
            Next::Quota => {
                told.trouble.clone_from(&answer.error);
                if let (true, Some(seconds)) = (answer.code == "daily_quota", answer.retry_after) {
                    told.spent[share] = Some((now + seconds * 1000, answer.error.clone()));
                }
            }
            // The phone's own trouble, and it is told on its row.
            Next::Gone => {}
            Next::Drop if answer.upstream => {}
            _ => told.trouble.clone_from(&answer.error),
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
pub(crate) mod tests;
