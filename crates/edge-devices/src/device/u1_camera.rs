//! The live camera of a Snapmaker U1 with its own firmware, on the local
//! network: the printer is told to keep a picture of its camera up to date
//! and the picture is fetched again and again.
//!
//! What the reference shows of it (pin 9506ccd10b):
//! - `camera.start_monitor` with `domain` "lan", `interval` 0 and
//!   `expect_pw` true, and `camera.stop_monitor` with `domain`: what
//!   Snapmaker's bundled page asks (resources/web/flutter_web, main.*.js),
//!   passed on by GUI/SSWCP.cpp l.3474 and Utils/MoonRaker.cpp l.2377.
//! - The answer is `{ state: "success", url }`; on the local network the
//!   picture is at `http://<printer>/server<url>` (the page also names it
//!   outright: `/server/files/camera/monitor.jpg`), a plain JPEG, asked for
//!   anew 100 ms after the last one came. An address ending in `.enc` is an
//!   encrypted picture.
//! - For a printer reached through its account `domain` is "wan", and the
//!   picture is encrypted at an address of the account's side (`sealed`).
//! - The printer ends a monitor by itself after some minutes; the page asks
//!   again every 300 s. One left running behind a hidden page went on for
//!   nine hours, each picture told to every client of the printer, and may
//!   have brought down its server (Utils/CameraMonitorGate.hpp).
//!
//! Assumed, for want of a printer to ask: that the printer's own websocket
//! takes the call, as it takes the page's others (`hosts::rpc`; the page's
//! own route there is the reference's GUI/U1WsRoute.hpp), and that the
//! monitor outlives the connection that asked for it, as it does over MQTT.
//!
//! So nothing is left running here: a monitor whose pictures nobody asked
//! for in `UNSEEN` is stopped, whatever became of the page, and all of them
//! at the app's end. The reference waits two minutes after the page is
//! hidden.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::sealed::Sealed;
use crate::hosts::{Http, PICTURE_LIMIT, base64, picture_type, rpc::Failure};

/// How long after one picture the page asks for the next (the bundled
/// page's, on the local network), in milliseconds.
const PACE: u64 = 100;
/// The same for a picture from the account's side, which comes over the
/// internet: this app's own, the page's is not known.
const PACE_FAR: u64 = 1000;
/// How long the app's end waits for the printer to take the stop.
const AT_THE_END: Duration = Duration::from_secs(2);

/// How long each thing is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// A monitor whose pictures nobody asked for in this long is stopped.
    pub unseen: Duration,
    /// Asked for again after this long: before the printer ends it.
    pub renew: Duration,
    /// Asked again this long after a renewal that failed.
    pub retry: Duration,
    /// No picture for this long: the camera does not answer.
    pub patience: Duration,
    /// The very same picture for this long: it is no live picture.
    pub still: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            unseen: Duration::from_secs(10),
            renew: Duration::from_secs(240),
            retry: Duration::from_secs(15),
            patience: Duration::from_secs(6),
            still: Duration::from_secs(20),
        }
    }
}

/// The monitors running, by the printer's address.
#[derive(Default)]
pub struct Monitors {
    running: Mutex<HashMap<String, Arc<Monitor>>>,
    times: Times,
}

struct Monitor {
    http: Http,
    now: Mutex<Now>,
    ended: Condvar,
}

struct Now {
    at: At,
    /// When a picture was last asked for, and when one last came, and when
    /// one last differed from the one before.
    asked: Instant,
    came: Instant,
    changed: Instant,
    renew_at: Instant,
    seq: u64,
    picture: u64,
    ended: bool,
}

/// Where the picture is.
#[derive(Clone)]
enum At {
    /// Its path under the printer's address.
    Printer(String),
    /// Encrypted, on the account's side (`sealed`).
    Far(Arc<Sealed>),
}

/// Whose side the picture is for: "wan" where the printer is reached
/// through its account.
fn domain(http: &Http) -> &'static str {
    if http.serial().is_some() {
        "wan"
    } else {
        "lan"
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `camera.start_monitor`: where the picture is.
fn begin(http: &Http) -> Result<At, String> {
    let params = json!({ "domain": domain(http), "interval": 0, "expect_pw": true });
    let answer = match http.rpc("camera.start_monitor", &params, http.timeouts.ask) {
        Ok(answer) => answer,
        Err(Failure::NoSuchMethod) => {
            return Err(match http.serial() {
                Some(_) => "This printer's firmware does not offer its camera to the account.",
                None => "This printer's firmware does not offer its camera on the local network.",
            }
            .into());
        }
        Err(Failure::Error(error)) => return Err(error),
    };
    if answer["state"] != "success" {
        return Err(match answer["message"].as_str().filter(|m| !m.is_empty()) {
            Some(why) => format!("The printer could not start its camera: {why}"),
            None => "The printer could not start its camera.".into(),
        });
    }
    let at = match http.serial() {
        Some(serial) => Sealed::read(&answer, serial).map(|sealed| At::Far(Arc::new(sealed))),
        None => picture_path(answer["url"].as_str().unwrap_or_default()).map(At::Printer),
    };
    if at.is_err() {
        // It runs, and nobody here can look.
        let _ = end(http, http.timeouts.ask);
    }
    at
}

/// The path of the picture an answer names, on the printer itself.
fn picture_path(url: &str) -> Result<String, String> {
    if url.ends_with(".enc") {
        return Err(
            "The printer sends its camera's picture encrypted, which this app cannot read.".into(),
        );
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    if !url.starts_with('/') || url.contains("..") || !url.chars().all(plain) {
        return Err("The printer named no picture of its camera that this app can fetch.".into());
    }
    Ok(format!("server{url}"))
}

/// `camera.stop_monitor`, answered within `within`.
fn end(http: &Http, within: Duration) -> Result<(), String> {
    match http.rpc(
        "camera.stop_monitor",
        &json!({ "domain": domain(http) }),
        within,
    ) {
        Ok(_) | Err(Failure::NoSuchMethod) => Ok(()),
        Err(Failure::Error(error)) => Err(error),
    }
}

impl Monitors {
    #[cfg(any(test, feature = "mock"))]
    pub fn with(times: Times) -> Self {
        Self {
            times,
            ..Self::default()
        }
    }

    /// Tells the printer to start, and looks after it until it is stopped.
    pub fn start(self: &Arc<Self>, http: &Http) -> Result<Value, String> {
        let at = begin(http)?;
        let pace = if matches!(at, At::Far(_)) {
            PACE_FAR
        } else {
            PACE
        };
        let now = Instant::now();
        let monitor = Arc::new(Monitor {
            http: http.clone(),
            now: Mutex::new(Now {
                at,
                asked: now,
                came: now,
                changed: now,
                renew_at: now + self.times.renew,
                seq: 0,
                picture: 0,
                ended: false,
            }),
            ended: Condvar::new(),
        });
        let before = lock(&self.running).insert(http.address.base.clone(), monitor.clone());
        // The printer has one: this start took the place of the one before.
        if let Some(before) = before {
            before.over();
        }
        let monitors = self.clone();
        std::thread::spawn(move || monitors.look_after(&monitor));
        Ok(json!({ "kind": "mjpeg", "pace": pace }))
    }

    fn look_after(&self, monitor: &Arc<Monitor>) {
        let tick = (self.times.unseen / 10).min(Duration::from_secs(1));
        let mut now = lock(&monitor.now);
        while !now.ended {
            if now.asked.elapsed() > self.times.unseen {
                drop(now);
                let _ = self.stop_one(monitor, monitor.http.timeouts.ask);
                return;
            }
            if Instant::now() >= now.renew_at {
                drop(now);
                let at = begin(&monitor.http);
                now = lock(&monitor.now);
                if now.ended {
                    drop(now);
                    // Stopped while it was asked for again: the stop may
                    // have come first.
                    if !lock(&self.running).contains_key(&monitor.http.address.base) {
                        let _ = end(&monitor.http, monitor.http.timeouts.ask);
                    }
                    return;
                }
                let wait = if at.is_ok() {
                    self.times.renew
                } else {
                    self.times.retry
                };
                if let Ok(at) = at {
                    now.at = at;
                }
                now.renew_at = Instant::now() + wait;
            }
            now = monitor
                .ended
                .wait_timeout(now, tick)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn stop_one(&self, monitor: &Arc<Monitor>, within: Duration) -> Result<(), String> {
        {
            let mut running = lock(&self.running);
            let key = &monitor.http.address.base;
            match running.get(key) {
                Some(one) if Arc::ptr_eq(one, monitor) => running.remove(key),
                // Another took its place: that one is not stopped for it.
                _ => return Ok(()),
            };
        }
        monitor.over();
        end(&monitor.http, within)
    }

    /// The picture now: `{ seq, picture }`, the picture null while the one
    /// before still stands; or why there is none any more, the monitor
    /// stopped.
    pub fn frame(&self, http: &Http) -> Result<Value, String> {
        let monitor = lock(&self.running).get(&http.address.base).cloned();
        let Some(monitor) = monitor else {
            return Err("The camera is not running.".into());
        };
        let at = {
            let mut now = lock(&monitor.now);
            now.asked = Instant::now();
            now.at.clone()
        };
        let fetched = match at {
            // The page's own way past every cache.
            At::Printer(path) => http.get_bytes(
                &format!("{path}?_nocache={}", crate::hosts::uuid()),
                PICTURE_LIMIT,
            ),
            // Its address is signed as it is: nothing is added to it.
            At::Far(sealed) => sealed.fetch(http.timeouts),
        };
        let bad = match fetched {
            Ok((200, bytes)) => match picture_type(&bytes) {
                Some(kind) => return self.came(&monitor, kind, &bytes),
                None => "The printer's camera sent no picture.".to_owned(),
            },
            Ok((status, _)) => format!("The printer's camera sent no picture (HTTP {status})."),
            Err(error) => error,
        };
        if lock(&monitor.now).came.elapsed() < self.times.patience {
            return Ok(json!({ "seq": null, "picture": null }));
        }
        let _ = self.stop_one(&monitor, http.timeouts.ask);
        Err(bad)
    }

    fn came(&self, monitor: &Arc<Monitor>, kind: &str, bytes: &[u8]) -> Result<Value, String> {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let picture = hasher.finish();
        let mut now = lock(&monitor.now);
        now.came = Instant::now();
        if now.seq > 0 && now.picture == picture {
            if now.changed.elapsed() < self.times.still {
                return Ok(json!({ "seq": now.seq, "picture": null }));
            }
            drop(now);
            let _ = self.stop_one(monitor, monitor.http.timeouts.ask);
            return Err("The printer's camera sends no new picture.".into());
        }
        now.picture = picture;
        now.changed = now.came;
        now.seq += 1;
        Ok(json!({ "seq": now.seq, "picture": format!("data:{kind};base64,{}", base64(bytes)) }))
    }

    pub fn stop(&self, http: &Http) -> Result<(), String> {
        let monitor = lock(&self.running).get(&http.address.base).cloned();
        match monitor {
            Some(monitor) => self.stop_one(&monitor, http.timeouts.ask),
            None => Ok(()),
        }
    }

    /// The app ends: every monitor is stopped, without waiting long.
    pub fn end(&self) {
        self.end_those(|_| true);
    }

    /// Signed out: those of the account's printers are stopped.
    pub fn end_far(&self) {
        self.end_those(|http| http.serial().is_some());
    }

    fn end_those(&self, which: impl Fn(&Http) -> bool) {
        let running: Vec<Arc<Monitor>> = (lock(&self.running).values())
            .filter(|monitor| which(&monitor.http))
            .cloned()
            .collect();
        std::thread::scope(|scope| {
            for monitor in &running {
                scope.spawn(|| self.stop_one(monitor, AT_THE_END));
            }
        });
    }
}

impl Monitor {
    fn over(&self) {
        lock(&self.now).ended = true;
        self.ended.notify_all();
    }
}

#[cfg(test)]
#[path = "u1_camera_tests.rs"]
mod tests;
