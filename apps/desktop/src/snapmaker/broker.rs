//! A cloud U1 through its account's MQTT broker: one connection for the
//! account, JSON-RPC to each of its printers.
//!
//! The reference: `Utils/MoonRaker.cpp` `Moonraker_Mqtt` (the topics
//! `<serial>/request` and `<serial>/response`, QoS 1, the body),
//! `Utils/TimeSyncManager.cpp` (`cli_time`, `dev_time`), and Snapmaker's
//! bundled page (`/user/device/getMqttCert`, whose client certificate the
//! account signs in to the broker with; keep alive 30 s). Before each
//! connection the page has the service open the broker to the printer for
//! that certificate (`/user/device/checkAuth`); without it the broker takes
//! the account, and ends the connection at the first question about the
//! printer without a word.
//!
//! **Differs**: the reference checks the broker's certificate but not whose
//! it is (`Utils/MQTT.cpp` l.213, `set_verify(false)`), and writes the
//! account's private key to a temporary file. Here the certificate must be
//! the broker's own, and the key stays in memory.
//!
//! The connection is made when a printer is asked something, and ended when
//! none was asked for a while. A printer that stays silent has the way to it
//! opened anew (the page reconnects three times, 3 s apart, `checkAuth`
//! before each). When it breaks, whatever was still to be sent
//! is dropped with it, never sent later: a command the person was told had
//! failed must not reach the printer afterwards.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime},
};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde_json::{Value, json};

use super::mqtt::{self, Broken, Packet, Wire};
use super::service::{CERTIFICATE_OVER, Trouble};
use crate::api::i18n::tr;
use crate::hosts::{over_rpc::Way, rpc::Failure};

/// What the account signs in to its broker with (`getMqttCert`).
#[derive(Clone, PartialEq)]
pub struct Pass {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    /// The client certificate and its key, PEM.
    pub cert: String,
    pub key: String,
    /// What follows a printer's serial in its topics.
    pub request: String,
    pub response: String,
}

impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the key, nor the id the account is known to the broker by.
        f.debug_struct("Pass")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Pass {
    /// The `data` of `/user/device/getMqttCert`, by the names the bundled
    /// page takes; none without a host, an id, a certificate or a key.
    pub fn read(data: &Value) -> Option<Pass> {
        let text = |names: &[&str]| {
            (names.iter())
                .filter_map(|name| data[*name].as_str())
                .find(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let port = match &data["port"] {
            Value::Null => 8883,
            Value::String(port) if port.is_empty() => 8883,
            Value::String(port) => port.parse().ok()?,
            port => u16::try_from(port.as_u64()?).ok()?,
        };
        // `/request`: its second part is the topic's name, all of it what
        // follows the serial.
        let topic = |lists: [&Value; 2], name: &str| {
            (lists.iter())
                .filter_map(|list| list.as_array())
                .flatten()
                .filter_map(Value::as_str)
                .find(|topic| topic.split('/').nth(1) == Some(name))
                .map_or_else(|| format!("/{name}"), str::to_owned)
        };
        let topics = &data["topics"];
        Some(Pass {
            host: text(&["endpoint", "ip"])?,
            port,
            client_id: text(&["clientId", "clientid"])?,
            cert: text(&["cert", "secretId"])?,
            key: text(&["key", "secretKey"])?,
            request: topic([&topics["publish"], &data["publishTopics"]], "request"),
            response: topic([&topics["subscribe"], &data["subscribeTopics"]], "response"),
        })
    }
}

/// How long each thing is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// Connecting, the handshake and the broker's word together.
    pub connect: Duration,
    /// A connection nobody asked anything over for this long is ended.
    pub unused: Duration,
    /// Not tried again before this, once it broke or could not be made:
    /// half of it the first two times in a row, then doubled each time, up
    /// to eight times.
    pub again: Duration,
    /// How long a printer that has not answered yet on a connection is
    /// waited for, when it is only asked what it has.
    pub first: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(12),
            unused: Duration::from_secs(120),
            again: Duration::from_secs(4),
            first: Duration::from_secs(6),
        }
    }
}

const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// A connection that stood this long was not taken away at once.
const STEADY: Duration = Duration::from_secs(60);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH))
        .map_or(0, |since| since.as_secs() as i64)
}

/// The certificates a broker's own is checked against: Mozilla's, and in a
/// test the test's.
#[derive(Clone, Default)]
pub struct Trust(pub Vec<CertificateDer<'static>>);

impl Trust {
    fn config(&self, pass: &Pass) -> Result<rustls::ClientConfig, String> {
        let bad = || "The account's certificate for its broker could not be read.".to_owned();
        let mut roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        for own in &self.0 {
            roots.add(own.clone()).map_err(|_| bad())?;
        }
        let chain = CertificateDer::pem_slice_iter(pass.cert.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| bad())?;
        let key = PrivateKeyDer::from_pem_slice(pass.key.as_bytes()).map_err(|_| bad())?;
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| bad())?
            .with_root_certificates(roots)
            .with_client_auth_cert(chain, key)
            .map_err(|_| bad())
    }
}

/// A connection that stands, until it breaks.
struct Link {
    wire: Wire,
    pass: Pass,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    /// The serials whose answers are listened to; held while one is added.
    heard: Mutex<HashSet<String>>,
    /// The serials that have answered.
    answered: Mutex<HashSet<String>>,
    subscribed: Mutex<HashMap<u16, mpsc::Sender<bool>>>,
    /// By serial, how far the printer's clock is ahead of this one.
    ahead: Mutex<HashMap<String, i64>>,
    since: Instant,
    used: Mutex<Instant>,
    /// What was done last ([`HEARING`], [`ASKING`], [`ANSWERED`]), to say
    /// where it broke: the broker gives no reason.
    step: AtomicU8,
    packets: AtomicU16,
    broken: AtomicBool,
    /// Ended because nobody used it.
    unused: AtomicBool,
}

impl Link {
    fn open(pass: &Pass, trust: &Trust, times: &Times) -> Result<Arc<Link>, String> {
        let until = Instant::now() + times.connect;
        let config = Arc::new(trust.config(pass)?);
        let link = Arc::new(Link {
            wire: Wire::open(&pass.host, pass.port, config, until).map_err(|e| said(&e))?,
            pass: pass.clone(),
            waiting: Mutex::default(),
            heard: Mutex::default(),
            answered: Mutex::default(),
            subscribed: Mutex::default(),
            ahead: Mutex::default(),
            since: Instant::now(),
            used: Mutex::new(Instant::now()),
            step: AtomicU8::new(ANSWERED),
            packets: AtomicU16::new(0),
            broken: AtomicBool::new(false),
            unused: AtomicBool::new(false),
        });
        (link.wire.send(&mqtt::connect(&pass.client_id, KEEP_ALIVE)))
            .map_err(|error| said(&error.into()))?;
        let (stands, standing) = mpsc::channel();
        let (reading, unused) = (link.clone(), times.unused);
        std::thread::spawn(move || {
            let mut stands = Some(stands);
            if let Err(broken) = reading.look_after(&mut stands, unused)
                && let Some(stands) = stands
            {
                let _ = stands.send(Err(said(&broken)));
            }
            reading.wire.close();
            reading.broken.store(true, Ordering::Release);
            // Whoever waits is told at once.
            lock(&reading.waiting).clear();
            lock(&reading.subscribed).clear();
        });
        match standing.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Ok(())) => Ok(link),
            Ok(Err(why)) => Err(why),
            Err(_) => {
                link.wire.close();
                Err("Snapmaker's broker did not answer in time.".into())
            }
        }
    }

    /// Reads until the connection breaks or nobody has used it for
    /// `unused`; `stands` is told once, when the broker has said yes or no.
    fn look_after(
        &self,
        stands: &mut Option<mpsc::Sender<Result<(), String>>>,
        unused: Duration,
    ) -> Result<(), Broken> {
        let mut bytes = Vec::new();
        let (mut spoke, mut heard) = (Instant::now(), Instant::now());
        while lock(&self.used).elapsed() < unused {
            if spoke.elapsed() > KEEP_ALIVE / 2 {
                self.wire.send(&mqtt::PING)?;
                spoke = Instant::now();
            }
            // The broker answers each ping: silence is a broken line.
            if heard.elapsed() > KEEP_ALIVE * 3 / 2 {
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
            }
            if !(self.wire).receive(&mut bytes, Duration::from_millis(500).min(unused))? {
                continue;
            }
            heard = Instant::now();
            while let Some((first, body)) = mqtt::whole(&mut bytes)? {
                match mqtt::read(first, &body)? {
                    Packet::ConnAck(code) => {
                        let Some(stands) = stands.take() else {
                            continue;
                        };
                        let _ = stands.send(match code {
                            0 => Ok(()),
                            _ => Err("Snapmaker's broker refused the account.".into()),
                        });
                        if code != 0 {
                            return Ok(());
                        }
                    }
                    Packet::SubAck(id, taken) => {
                        if let Some(waiting) = lock(&self.subscribed).remove(&id) {
                            let _ = waiting.send(taken);
                        }
                    }
                    Packet::Publish { topic, payload, id } => {
                        if let Some(id) = id {
                            self.wire.send(&mqtt::acknowledge(id))?;
                        }
                        self.came(&topic, &payload);
                    }
                    Packet::Other(_) => {}
                }
            }
        }
        self.unused.store(true, Ordering::Release);
        Ok(())
    }

    /// An answer of a printer's.
    fn came(&self, topic: &str, payload: &[u8]) {
        let Some(serial) = topic.strip_suffix(&self.pass.response) else {
            return;
        };
        let Ok(answer) = serde_json::from_slice::<Value>(payload) else {
            return;
        };
        if let Some(theirs) = answer["dev_time"].as_i64()
            && answer["cli_time"].is_number()
        {
            lock(&self.ahead).insert(serial.to_owned(), theirs - now());
        }
        // Other programs of the account ask the printer too, and their
        // answers come here as well.
        let waiting = (answer["id"].as_u64()).and_then(|id| lock(&self.waiting).remove(&id));
        if let Some(waiting) = waiting {
            self.step.store(ANSWERED, Ordering::Release);
            lock(&self.answered).insert(serial.to_owned());
            let _ = waiting.send(answer);
        }
    }

    /// A packet's number: never 0.
    fn packet(&self) -> u16 {
        loop {
            let id = self.packets.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                return id;
            }
        }
    }

    /// The printer's answers are listened to.
    fn listen(&self, serial: &str, until: Instant) -> Result<(), String> {
        let mut heard = lock(&self.heard);
        if heard.contains(serial) {
            return Ok(());
        }
        let (tell, told) = mpsc::channel();
        let id = self.packet();
        lock(&self.subscribed).insert(id, tell);
        self.step.store(HEARING, Ordering::Release);
        let topic = format!("{serial}{}", self.pass.response);
        let taken = self.sent(&mqtt::subscribe(id, &topic), &told, until);
        lock(&self.subscribed).remove(&id);
        if !taken? {
            return Err("Snapmaker's broker does not let this account hear the printer.".into());
        }
        heard.insert(serial.to_owned());
        Ok(())
    }

    /// `packet` sent and what `told` then says, whose sender is waiting
    /// already.
    fn sent<T>(
        &self,
        packet: &[u8],
        told: &mpsc::Receiver<T>,
        until: Instant,
    ) -> Result<T, String> {
        // Broken before the question was put down: nobody would be told.
        if self.wire.send(packet).is_err() {
            self.broken.store(true, Ordering::Release);
        }
        if self.broken.load(Ordering::Acquire) {
            return Err(self.broke());
        }
        (told.recv_timeout(until.saturating_duration_since(Instant::now()))).map_err(|error| {
            match error {
                mpsc::RecvTimeoutError::Timeout => {
                    "The printer did not answer through Snapmaker's broker.".into()
                }
                mpsc::RecvTimeoutError::Disconnected => self.broke(),
            }
        })
    }

    /// That it broke off, and at what.
    fn broke(&self) -> String {
        match self.step.load(Ordering::Acquire) {
            HEARING => "Snapmaker's broker broke the connection off when the printer was to be listened to.",
            ASKING => "Snapmaker's broker broke the connection off when the printer was asked.",
            _ => "The connection to Snapmaker's broker broke off.",
        }
        .into()
    }

    /// Whether the printer has answered over this connection.
    fn answers(&self, serial: &str) -> bool {
        lock(&self.answered).contains(serial)
    }

    /// One question to a printer listened to already.
    fn ask(
        &self,
        serial: &str,
        method: &str,
        params: &Value,
        until: Instant,
    ) -> Result<Value, String> {
        let id = next_id();
        let (tell, told) = mpsc::channel();
        lock(&self.waiting).insert(id, tell);
        let cli_time = now();
        let dev_time = (lock(&self.ahead).get(serial)).map_or(-1, |ahead| cli_time + ahead);
        let mut body = json!({
            "jsonrpc": "2.0", "method": method, "id": id,
            "cli_time": cli_time, "dev_time": dev_time,
        });
        if params.as_object().is_some_and(|params| !params.is_empty()) {
            body["params"] = params.clone();
        }
        let topic = format!("{serial}{}", self.pass.request);
        let packet = mqtt::publish(self.packet(), &topic, body.to_string().as_bytes());
        self.step.store(ASKING, Ordering::Release);
        let answer = self.sent(&packet, &told, until);
        lock(&self.waiting).remove(&id);
        answer
    }
}

const HEARING: u8 = 1;
const ASKING: u8 = 2;
const ANSWERED: u8 = 3;

/// Why there is no connection. The system's words are not shown: they can
/// hold the address.
fn said(broken: &Broken) -> String {
    match broken {
        Broken::Tls => {
            "The certificate of Snapmaker's broker is not trusted, or it refused the account's."
        }
        Broken::Io(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            "Snapmaker's broker did not answer in time."
        }
        Broken::Io(_) => "Snapmaker's broker could not be reached.",
    }
    .into()
}

/// An id no other program of the account is likely to use at the same time:
/// they hear one another's answers. It fits a JSON number (53 bits).
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH))
        .map_or(0, |since| since.as_nanos() as u64);
    let _ = NEXT.compare_exchange(
        0,
        (nanos & 0xffff_ffff_ffff) | 1,
        Ordering::Relaxed,
        Ordering::Relaxed,
    );
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The account's session is over.
const OVER: &str = "Login information expired. Please login again.";

/// Where the pass comes from: the account's service.
pub type Source = Arc<dyn Fn() -> Result<Pass, Trouble> + Send + Sync>;

/// Has the service open the broker to one printer for a pass.
pub type Allow = Arc<dyn Fn(&Pass) -> Result<(), Trouble> + Send + Sync>;

/// The account's broker, connected when it is needed.
pub struct Broker {
    now: Mutex<Standing>,
    trust: Trust,
    times: Times,
}

#[derive(Default)]
struct Standing {
    link: Option<Arc<Link>>,
    pass: Option<Pass>,
    /// By serial, what the service said for this connection: a printer the
    /// broker is open to, or why it is not and when to ask again.
    allowed: HashMap<String, Result<(), (Instant, String)>>,
    /// By serial, how often in a row a printer could not be opened or did
    /// not answer.
    tries: HashMap<String, u32>,
    /// Failures in a row, when it may be tried again, and the last reason.
    failed: u32,
    not_before: Option<Instant>,
    why: String,
    /// Signed out.
    ended: bool,
    /// The service no longer took the account's session.
    refused: bool,
}

impl Default for Broker {
    fn default() -> Self {
        Self::with(Trust::default(), Times::default())
    }
}

impl Broker {
    pub fn trusting(trust: Trust) -> Self {
        Self::with(trust, Times::default())
    }

    pub fn with(trust: Trust, times: Times) -> Self {
        Self {
            now: Mutex::default(),
            trust,
            times,
        }
    }

    /// Whether the printer can be asked without the account's service.
    pub fn stands_for(&self, serial: &str) -> bool {
        let now = lock(&self.now);
        (now.link.as_ref()).is_some_and(|link| !link.broken.load(Ordering::Acquire))
            && matches!(now.allowed.get(serial), Some(Ok(())))
    }

    /// Whether the service said that the account's session is over.
    pub fn refused(&self) -> bool {
        lock(&self.now).refused
    }

    /// Signed out: the connection ended, the pass forgotten, and none made
    /// again, whoever still holds one of the printers.
    pub fn end(&self) {
        let before = std::mem::replace(
            &mut *lock(&self.now),
            Standing {
                ended: true,
                ..Standing::default()
            },
        );
        if let Some(link) = before.link {
            link.wire.close();
        }
    }

    /// The connection, made if there is none, and open to the printer. Held
    /// while it is made: the broker takes one connection for an account.
    fn link(&self, printer: &Printer) -> Result<Arc<Link>, String> {
        let mut now = lock(&self.now);
        if now.ended {
            return Err(tr(OVER));
        }
        if let Some(link) = now.link.take_if(|link| link.broken.load(Ordering::Acquire)) {
            // Each connection is opened to its printers anew.
            now.allowed.clear();
            if !link.unused.load(Ordering::Acquire) {
                // Another program of the account may have taken its place
                // at the broker, and would again: at once the first time
                // only.
                now.why = link.broke();
                if now.failed == 0 {
                    now.failed = 1;
                } else {
                    now.fail(self.times.again);
                }
            }
        }
        match (&now.link, now.allowed.get(&printer.serial)) {
            (Some(link), Some(Ok(()))) => return Ok(link.clone()),
            (_, Some(Err((until, why)))) if Instant::now() < *until => return Err(why.clone()),
            (None, _) if now.not_before.is_some_and(|at| Instant::now() < at) => {
                return Err(now.why.clone());
            }
            _ => {}
        }
        let (mut pass, kept) = match now.pass.clone() {
            Some(pass) => (pass, true),
            None => (now.ask_pass(&printer.source, self.times.again)?, false),
        };
        let mut allowed = (printer.allow)(&pass);
        if kept && allowed == Err(Trouble::Certificate) {
            // The pass is over: once more with another.
            if let Some(link) = now.link.take() {
                link.wire.close();
            }
            now.allowed.clear();
            pass = now.ask_pass(&printer.source, self.times.again)?;
            allowed = (printer.allow)(&pass);
        }
        if let Err(trouble) = allowed {
            if trouble == Trouble::Certificate {
                now.pass = None;
            }
            // This printer only: the others may well be open.
            let why = now.said(trouble);
            now.hold(&printer.serial, &why, self.times.again);
            return Err(why);
        }
        let link = match now.link.clone() {
            Some(link) => link,
            None => match Link::open(&pass, &self.trust, &self.times) {
                Ok(link) => link,
                Err(why) => {
                    now.failed_with(&why, self.times.again);
                    return Err(why);
                }
            },
        };
        now.link = Some(link.clone());
        now.allowed.insert(printer.serial.clone(), Ok(()));
        Ok(link)
    }

    /// The person wants the printer now: no wait is kept to, and unless it
    /// answered when last asked the way to it is opened anew.
    pub fn afresh(&self, serial: &str) {
        let mut now = lock(&self.now);
        now.not_before = None;
        let silent = now.tries.remove(serial).is_some();
        if silent || !(now.link.as_ref()).is_some_and(|link| link.answers(serial)) {
            now.reopen(serial);
        }
    }

    /// The printer did not answer over `link`. The broker says nothing when
    /// it does not pass a question on, so the way to it is opened anew: at
    /// once where it has never answered, else the second time in a row. One
    /// that stays silent is probably off, and is then asked less often.
    fn silent(&self, link: &Arc<Link>, serial: &str, why: &str) {
        let mut now = lock(&self.now);
        if !(now.link.as_ref()).is_some_and(|stands| Arc::ptr_eq(stands, link)) {
            return;
        }
        let tries = now.tries.entry(serial.to_owned()).or_default();
        *tries += 1;
        let tries = *tries;
        if link.answers(serial) && tries < 2 {
            return;
        }
        now.reopen(serial);
        if tries > 3 {
            let until = Instant::now() + self.times.again * 4;
            (now.allowed).insert(serial.to_owned(), Err((until, why.to_owned())));
        }
    }
}

impl Standing {
    /// The service is asked for the printer again and its answers are
    /// listened to again, on another connection unless this one serves
    /// another printer or somebody waits on it.
    fn reopen(&mut self, serial: &str) {
        self.allowed.remove(serial);
        let Some(link) = &self.link else { return };
        lock(&link.heard).remove(serial);
        let others = lock(&link.answered).iter().any(|other| other != serial);
        if !others && lock(&link.waiting).is_empty() {
            link.wire.close();
            self.link = None;
            self.allowed.clear();
        }
    }

    /// The service would not open the broker to the printer: when it is
    /// asked again.
    fn hold(&mut self, serial: &str, why: &str, again: Duration) {
        let tries = self.tries.entry(serial.to_owned()).or_default();
        *tries += 1;
        let wait = if *tries > 2 { again * 4 } else { again / 2 };
        let refused = Err((Instant::now() + wait, why.to_owned()));
        self.allowed.insert(serial.to_owned(), refused);
    }

    /// Another pass from the service.
    fn ask_pass(&mut self, source: &Source, again: Duration) -> Result<Pass, String> {
        match source() {
            Ok(pass) => {
                self.pass = Some(pass.clone());
                Ok(pass)
            }
            Err(trouble) => {
                let why = self.said(trouble);
                self.failed_with(&why, again);
                Err(why)
            }
        }
    }

    /// The service's trouble in words.
    fn said(&mut self, trouble: Trouble) -> String {
        match trouble {
            Trouble::Ended => {
                self.refused = true;
                tr(OVER)
            }
            Trouble::Unreachable => "Snapmaker's service could not be reached.".into(),
            Trouble::Certificate => CERTIFICATE_OVER.into(),
            Trouble::Said(said) => said,
        }
    }

    fn failed_with(&mut self, why: &str, again: Duration) {
        // A new pass is asked for next time: this one may be over.
        self.pass = None;
        self.why = why.to_owned();
        self.fail(again);
    }

    fn fail(&mut self, again: Duration) {
        let wait = match self.failed {
            0 | 1 => again / 2,
            failed => again * 2u32.pow((failed - 2).min(3)),
        };
        self.failed += 1;
        self.not_before = Some(Instant::now() + wait);
    }
}

/// One of the account's printers over its broker.
pub struct Printer {
    pub broker: Arc<Broker>,
    pub source: Source,
    pub allow: Allow,
    pub serial: String,
}

impl Way for Printer {
    fn ask(&self, method: &str, params: &Value, within: Duration) -> Result<Value, Failure> {
        let mut link = self.broker.link(self).map_err(Failure::Error)?;
        let first = self.broker.times.first;
        loop {
            *lock(&link.used) = Instant::now();
            let Err(why) = link.listen(&self.serial, Instant::now() + within.min(first)) else {
                break;
            };
            if !link.broken.load(Ordering::Acquire) {
                self.broker.silent(&link, &self.serial, &why);
                return Err(Failure::Error(why));
            }
            // Nothing was asked yet: once more on another connection, as
            // often as the broker lets it be tried at once.
            link = self.broker.link(self).map_err(Failure::Error)?;
        }
        let looks = method.starts_with("printer.objects.") && !link.answers(&self.serial);
        let within = if looks { within.min(first) } else { within };
        let answer = match link.ask(&self.serial, method, params, Instant::now() + within) {
            Ok(answer) => answer,
            Err(why) => {
                if !link.broken.load(Ordering::Acquire) {
                    self.broker.silent(&link, &self.serial, &why);
                }
                return Err(Failure::Error(why));
            }
        };
        {
            let mut now = lock(&self.broker.now);
            now.tries.remove(&self.serial);
            if link.since.elapsed() > STEADY {
                // It holds: the next break is the first in a row.
                now.failed = 0;
            }
        }
        if let Some(error) = answer.get("error").filter(|error| !error.is_null()) {
            return Err(Failure::of(error));
        }
        Ok(answer["result"].clone())
    }

    fn serial(&self) -> &str {
        &self.serial
    }
}

#[cfg(test)]
#[path = "broker_tests.rs"]
mod tests;
