//! The live camera of an Elegoo Centauri Carbon (the first), read as the
//! fork's hub relays it (GUI/ElegooCamRelay.cpp at pin 9506ccd10b):
//!
//! - The printer serves JPEGs one after another at
//!   `http://<printer>:3031/video` and lets four viewers in at once. So one
//!   connection is held to a printer however many look, opened with the
//!   first one and closed a moment (1.5 s) after the last one left, which
//!   gives its place back. The reference sends no "off" either.
//! - That address is asked first. Only if it gives nothing is SDCP command
//!   386 `{"Enable":1}` sent, whose `Ack` says whether the printer is full
//!   (1) or has no camera (2) and whose `VideoUrl` says where the stream
//!   is; that is taken on the printer's own host alone (`target_of`).
//! - A stream that breaks off is asked for again twice.
//!
//! A Centauri Carbon 2's is read the same way from its own address
//! (`Source`, made in `cc2`).
//!
//! The page takes the frames through the session (`Device::camera`), as a
//! Snapmaker U1's (`u1_camera`). A page that went away without saying so is
//! noticed by its asking no more.
//!
//! **Differs**, on purpose: the reference never counts the two tries anew,
//! so a stream that broke off three times in a day ends for good; here one
//! that played for a while has its two tries again.

use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    hosts::{base64, elegoo::ElegooLink},
    words::tr,
};

/// `kVideoPort`, `kStreamLimit`.
pub const VIDEO_PORT: u16 = 3031;
pub const VIEWERS: u32 = 4;
/// How long after one frame the page asks for the next, in milliseconds.
const PACE: u64 = 100;
/// `kMaxReconnects`; and how long a stream plays to have them again.
const RECONNECTS: u32 = 2;
const PLAYED: Duration = Duration::from_secs(30);
/// `JpegSplitter::next`'s guard against a stream that is no picture.
const FRAME_LIMIT: usize = 4 * 1024 * 1024;
/// The longest head of an answer that is read.
const HEAD_LIMIT: usize = 16 * 1024;

/// How long each thing is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// `kConnectMs`: connecting, and the answer's head.
    pub connect: Duration,
    /// `kStallMs`: no byte of a stream that was playing.
    pub stall: Duration,
    /// `kIdleGraceMs`: after the last one left.
    pub grace: Duration,
    /// Nobody asked for a frame, and nobody said so either (a page gone).
    pub unseen: Duration,
    /// `kFirstFrameMs`, `kFrameWaitMs`: until the first picture, the next.
    pub first: Duration,
    pub next: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(6),
            stall: Duration::from_secs(10),
            grace: Duration::from_millis(1500),
            unseen: Duration::from_secs(10),
            first: Duration::from_secs(25),
            next: Duration::from_secs(12),
        }
    }
}

/// Where the stream is.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// `video_target_from_reply`: the `VideoUrl` of command 386, taken only if
/// it names the printer itself (or "this host"), over plain HTTP.
pub fn target_of(said: &str, printer: &str) -> Option<Target> {
    let said = said.trim();
    let rest = match said.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return None,
        None => said,
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => {
            (host, port.parse().ok().filter(|port| *port > 0)?)
        }
        Some(_) => return None,
        None => (authority, 80),
    };
    let own = ["", "0.0.0.0", "localhost", "127.0.0.1"]
        .iter()
        .any(|own| host.eq_ignore_ascii_case(own))
        || host.eq_ignore_ascii_case(printer);
    let plain = path.len() <= 200 && path.bytes().all(|b| b.is_ascii_graphic());
    (!said.is_empty() && own && plain).then(|| Target {
        host: printer.to_owned(),
        port,
        path: path.to_owned(),
    })
}

/// Asks a printer for its camera: the address it says, where it says one.
type TurnOn = Box<dyn Fn() -> Result<Option<String>, Failed> + Send>;

/// A printer's camera: where its stream is, and how the printer is asked
/// for it when that gives nothing.
pub struct Source {
    pub target: Target,
    /// How many it lets in, where that is known.
    pub viewers: Option<u32>,
    pub turn_on: TurnOn,
}

impl From<ElegooLink> for Source {
    /// The first Carbon's, with command 386.
    fn from(link: ElegooLink) -> Self {
        Self {
            target: Target {
                host: link.host().to_owned(),
                port: link.video_port,
                path: "/video".into(),
            },
            viewers: Some(VIEWERS),
            turn_on: Box::new(move || {
                let answer = link
                    .ask(386, json!({ "Enable": 1 }))
                    .map_err(|_| Failed::Other)?;
                match answer["Ack"].as_i64() {
                    Some(0) => Ok(answer["VideoUrl"].as_str().map(str::to_owned)),
                    Some(1) => Err(Failed::Busy),
                    Some(2) => Err(Failed::NoCamera),
                    _ => Err(Failed::Other),
                }
            }),
        }
    }
}

/// Why there is no picture (`message_for`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failed {
    Busy,
    NoCamera,
    Other,
}

impl Failed {
    fn said(self, viewers: Option<u32>) -> String {
        match (self, viewers) {
            (Self::Busy, Some(viewers)) => {
                format!("Camera busy: too many viewers (Elegoo allows {viewers}).")
            }
            (Self::NoCamera, _) => "This printer reports no camera.".into(),
            (Self::Other, Some(viewers)) => format!(
                "Can't read the printer's camera. Check that it is on and on this network. If other viewers are open, the printer lets only {viewers} in."
            ),
            (Self::Busy | Self::Other, None) => tr(
                "Can't read the printer's camera. Check that the printer is on and on this network, and close other programs that show its camera: it may let only one in.",
            ),
        }
    }
}

/// `JpegSplitter`: the pictures (FF D8 .. FF D9) out of a stream, whatever
/// stands between them.
#[derive(Default)]
struct Splitter {
    kept: Vec<u8>,
    /// How far the picture begun was looked through for its end.
    looked: usize,
}

impl Splitter {
    fn feed(&mut self, bytes: &[u8]) {
        self.kept.extend_from_slice(bytes);
    }

    fn next(&mut self) -> Option<Vec<u8>> {
        let find = |bytes: &[u8], mark: u8| bytes.windows(2).position(|two| two == [0xFF, mark]);
        if self.looked == 0 {
            let Some(start) = find(&self.kept, 0xD8) else {
                // The last byte may be the first half of a mark.
                let half = self.kept.last() == Some(&0xFF);
                self.kept.clear();
                if half {
                    self.kept.push(0xFF);
                }
                return None;
            };
            self.kept.drain(..start);
            self.looked = 2;
        }
        match find(&self.kept[self.looked..], 0xD9) {
            Some(at) => {
                let end = self.looked + at + 2;
                self.looked = 0;
                let rest = self.kept.split_off(end);
                Some(std::mem::replace(&mut self.kept, rest))
            }
            None if self.kept.len() > FRAME_LIMIT => {
                self.kept.clear();
                self.looked = 0;
                None
            }
            None => {
                self.looked = (self.kept.len() - 1).max(2);
                None
            }
        }
    }
}

/// The cameras read, by the printer's host.
#[derive(Default)]
pub struct Relays {
    running: Mutex<HashMap<String, Arc<Relay>>>,
    times: Times,
}

struct Relay {
    viewers: Option<u32>,
    now: Mutex<Now>,
}

struct Now {
    began: Instant,
    /// When a frame was last asked for, and when the last one who looked
    /// said it looks no more.
    asked: Instant,
    left: Option<Instant>,
    came: Option<Instant>,
    seq: u64,
    picture: Vec<u8>,
    failed: Option<Failed>,
    ended: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads for at most a moment at a time, so that nobody looking any more is
/// seen soon.
const SLICE: Duration = Duration::from_millis(200);

fn waits(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

impl Relay {
    /// Whether nobody looks any more (or the app ends).
    fn over(&self, times: &Times) -> bool {
        let now = lock(&self.now);
        now.ended
            || now.asked.elapsed() > times.unseen
            || now.left.is_some_and(|left| left.elapsed() > times.grace)
    }

    /// Reads until the relay ends: `Ok` when nobody looks any more.
    fn run(&self, source: Source, times: &Times) -> Result<(), Failed> {
        let Source {
            mut target,
            turn_on,
            ..
        } = source;
        let mut enable = true;
        let mut again = 0;
        loop {
            let began = Instant::now();
            let ended = self.stream(&target, times);
            if self.over(times) {
                return Ok(());
            }
            if lock(&self.now).seq > 0 {
                // It was playing and broke off.
                enable = false;
                if began.elapsed() > PLAYED {
                    again = 0;
                }
                if again == RECONNECTS {
                    return Err(Failed::Other);
                }
                again += 1;
                continue;
            }
            match ended {
                Some(429 | 503) => return Err(Failed::Busy),
                _ if !enable => return Err(Failed::Other),
                _ => {}
            }
            enable = false;
            // The printer is asked, since the address alone gave nothing.
            if let Some(said) = turn_on()?.and_then(|said| target_of(&said, &target.host)) {
                target = said;
            }
        }
    }

    /// One connection to the stream, until it ends: the HTTP status, where
    /// there was one.
    fn stream(&self, target: &Target, times: &Times) -> Option<u16> {
        crate::test_mode::reach(&target.host, "a printer's camera").ok()?;
        let address = (target.host.as_str(), target.port)
            .to_socket_addrs()
            .ok()?
            .next()?;
        let mut socket = TcpStream::connect_timeout(&address, times.connect).ok()?;
        socket.set_read_timeout(Some(SLICE)).ok()?;
        socket.set_write_timeout(Some(times.connect)).ok()?;
        let host = if target.host.contains(':') {
            format!("[{}]", target.host)
        } else {
            target.host.clone()
        };
        // HTTP/1.0 as the reference (`video_request`): never in chunks,
        // which would stand in the middle of a picture.
        let request = format!(
            "GET {} HTTP/1.0\r\nHost: {host}:{}\r\nAccept: */*\r\nUser-Agent: EdgeSlicer\r\nConnection: close\r\n\r\n",
            target.path, target.port
        );
        socket.write_all(request.as_bytes()).ok()?;
        let mut head = Vec::new();
        let mut status = None;
        let mut splitter = Splitter::default();
        let mut bytes = vec![0; 65536];
        let mut heard = Instant::now();
        loop {
            if self.over(times) {
                return status;
            }
            let limit = if status.is_some() {
                times.stall
            } else {
                times.connect
            };
            let got = match socket.read(&mut bytes) {
                Ok(0) => return status,
                Ok(got) => &bytes[..got],
                Err(error) if waits(&error) && heard.elapsed() < limit => continue,
                Err(_) => return status,
            };
            // The head has its time as a whole; a stream from byte to byte.
            if status.is_some() {
                heard = Instant::now();
                splitter.feed(got);
            } else {
                head.extend_from_slice(got);
                match head.windows(4).position(|four| four == b"\r\n\r\n") {
                    Some(end) => {
                        status = status_of(&head[..end]);
                        if status != Some(200) {
                            return status;
                        }
                        heard = Instant::now();
                        splitter.feed(&head[end + 4..]);
                    }
                    None if head.len() > HEAD_LIMIT || heard.elapsed() > limit => return None,
                    None => {}
                }
            }
            while let Some(picture) = splitter.next() {
                let mut now = lock(&self.now);
                now.seq += 1;
                now.picture = picture;
                now.came = Some(Instant::now());
            }
        }
    }
}

/// `parse_http_status`: "HTTP/1.1 200 OK".
fn status_of(head: &[u8]) -> Option<u16> {
    let line = String::from_utf8_lossy(head.split(|b| *b == b'\r').next()?).into_owned();
    line.strip_prefix("HTTP/")?.split(' ').nth(1)?.parse().ok()
}

impl Relays {
    #[cfg(any(test, feature = "mock"))]
    pub fn with(times: Times) -> Self {
        Self {
            times,
            ..Self::default()
        }
    }

    /// Somebody looks: at the connection there is, or a new one.
    pub fn start(self: &Arc<Self>, source: impl Into<Source>) -> Value {
        let source = source.into();
        let mut running = lock(&self.running);
        let host = source.target.host.clone();
        let live = running.get(&host).is_some_and(|relay| {
            let mut now = lock(&relay.now);
            let live = !now.ended && now.failed.is_none();
            if live {
                now.asked = Instant::now();
                now.left = None;
            }
            live
        });
        if !live {
            let relay = Arc::new(Relay {
                viewers: source.viewers,
                now: Mutex::new(Now {
                    began: Instant::now(),
                    asked: Instant::now(),
                    left: None,
                    came: None,
                    seq: 0,
                    picture: Vec::new(),
                    failed: None,
                    ended: false,
                }),
            });
            running.insert(host, relay.clone());
            let times = self.times;
            std::thread::spawn(move || {
                let ended = relay.run(source, &times);
                let mut now = lock(&relay.now);
                now.failed = ended.err();
                now.ended = true;
                now.picture = Vec::new();
            });
        }
        json!({ "kind": "mjpeg", "pace": PACE })
    }

    /// The picture now: `{ seq, picture }`, the picture null while the one
    /// numbered `after` still stands; or why there is none.
    pub fn frame(&self, host: &str, after: Option<u64>) -> Result<Value, String> {
        let mut running = lock(&self.running);
        let Some(relay) = running.get(host).cloned() else {
            return Err("The camera is not running.".into());
        };
        let mut now = lock(&relay.now);
        let late = match now.came {
            Some(came) => came.elapsed() > self.times.next,
            None => now.began.elapsed() > self.times.first,
        };
        if now.ended || late {
            now.ended = true;
            running.remove(host);
            return Err(now.failed.unwrap_or(Failed::Other).said(relay.viewers));
        }
        now.asked = Instant::now();
        now.left = None;
        if now.seq == 0 || after == Some(now.seq) {
            return Ok(json!({ "seq": after, "picture": null }));
        }
        Ok(json!({
            "seq": now.seq,
            "picture": format!("data:image/jpeg;base64,{}", base64(&now.picture)),
        }))
    }

    /// One who looked looks no more. The connection ends a moment later,
    /// unless a frame is asked for by then.
    pub fn stop(&self, host: &str) {
        if let Some(relay) = lock(&self.running).get(host) {
            lock(&relay.now).left = Some(Instant::now());
        }
    }

    /// The app ends.
    pub fn end(&self) {
        for (_, relay) in lock(&self.running).drain() {
            lock(&relay.now).ended = true;
        }
    }
}

#[cfg(test)]
#[path = "elegoo_camera_tests.rs"]
mod tests;
