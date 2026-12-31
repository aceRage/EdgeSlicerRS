//! The printers' cameras for the phones (BambuCamRelay.cpp,
//! ElegooCamRelay.cpp): pictures one after another in one answer that does
//! not end (`multipart/x-mixed-replace`), which is what the apps' own
//! camera screens play. However many look, a printer is asked once: one
//! thread takes its pictures and each viewer is handed the newest, so a
//! slow phone misses pictures and never holds up the others or fills the
//! memory. A moment after the last viewer left, the printer is let go.
//!
//! Only what already comes as single pictures. A camera that sends H.264
//! would have to be decoded and encoded again, which is out of reach for a
//! small computer and is not done here.

use std::{
    collections::HashMap,
    io::Write,
    net::TcpStream,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use edge_devices::{
    desk::Found,
    device::{
        Caps, Reading,
        elegoo_camera::{Failed, Relays, Source, Target, target_of},
    },
};
use serde_json::{Value, json};

use crate::http::{Answer, decoded};

/// A printer is let go this long after the last viewer (`kLingerMs`).
const LINGER: Duration = Duration::from_millis(1500);
/// The longest a viewer waits for a first picture, and for another one.
const FIRST: Duration = Duration::from_secs(15);
const NEXT: Duration = Duration::from_secs(20);
/// A phone that takes nothing for so long is gone.
const TAKES: Duration = Duration::from_secs(10);
/// Between two pictures, where the family does not say.
const PACE: Duration = Duration::from_millis(100);
/// Viewers of all cameras together.
const MOST: usize = 32;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the apps call the route of a printer's camera: "p1" (`/bambu`) or
/// "elegoo" (`/elegoo`, asked for its state first). None for a camera they
/// cannot be shown from here.
pub fn kind(caps: &Caps, reading: &Reading, ip: &str) -> Option<&'static str> {
    if caps.camera_frames {
        return Some(if caps.family == "elegoo" {
            "elegoo"
        } else {
            "p1"
        });
    }
    stream_of(caps, reading, ip).map(|_| "p1")
}

/// A webcam's plain stream, on the printer's own host alone: what a printer
/// says must not send the hub elsewhere on the network.
fn stream_of(caps: &Caps, reading: &Reading, ip: &str) -> Option<Target> {
    let url = (reading.camera.as_deref()).filter(|_| caps.camera && !caps.camera_page)?;
    target_of(url, ip).filter(|target| !target.host.is_empty())
}

#[derive(Default)]
struct Now {
    viewers: usize,
    left: Option<Instant>,
    seq: u64,
    picture: Arc<Vec<u8>>,
    kind: &'static str,
    /// It is over, and why.
    ended: Option<String>,
}

#[derive(Default)]
struct Feed {
    now: Mutex<Now>,
    changed: Condvar,
}

/// The cameras being looked at.
#[derive(Default)]
pub struct Cameras(Arc<Mutex<HashMap<String, Arc<Feed>>>>);

/// One who looks. The camera is let go with the last of them.
pub struct Viewer(Arc<Feed>);

impl Drop for Viewer {
    fn drop(&mut self) {
        let mut now = lock(&self.0.now);
        now.viewers -= 1;
        now.left = Some(Instant::now());
    }
}

/// Where the pictures come from.
pub enum Pictures {
    Family(Found),
    Stream(Target),
}

impl Pictures {
    pub fn of(found: Found, caps: &Caps, reading: &Reading, ip: &str) -> Option<Self> {
        if caps.camera_frames {
            return Some(Self::Family(found));
        }
        stream_of(caps, reading, ip).map(Self::Stream)
    }

    fn run(self, feed: &Feed) -> Result<(), String> {
        match self {
            Self::Family(found) => {
                let call = |action: &str, args: Value| found.device.camera(action, &args);
                // The apps are shown pictures; the desktop's page plays more.
                let started = call("start", json!({ "h264": false }))?;
                if started["kind"]
                    .as_str()
                    .is_some_and(|kind| !matches!(kind, "jpeg" | "mjpeg"))
                {
                    let _ = call("stop", json!({}));
                    return Err("This camera's video has to be converted for a phone, which this hub does not do.".into());
                }
                let pace = started["pace"].as_u64().map_or(PACE, Duration::from_millis);
                let ended = pump(feed, pace, |after| call("frame", json!({ "after": after })));
                let _ = call("stop", json!({}));
                ended
            }
            Self::Stream(target) => {
                // One of its own: two printers may be on one host.
                let relays = Arc::new(Relays::default());
                let host = target.host.clone();
                relays.start(Source {
                    target,
                    viewers: None,
                    turn_on: Box::new(|| Err(Failed::Other)),
                });
                let ended = pump(feed, PACE, |after| relays.frame(&host, after));
                relays.end();
                ended
            }
        }
    }
}

/// Takes pictures until nobody looks.
fn pump(
    feed: &Feed,
    pace: Duration,
    mut next: impl FnMut(Option<u64>) -> Result<Value, String>,
) -> Result<(), String> {
    let mut after = None;
    loop {
        {
            let mut now = lock(&feed.now);
            if now.viewers == 0 && now.left.is_none_or(|at| at.elapsed() >= LINGER) {
                // Said under the lock: who comes now begins anew.
                now.ended = Some(String::new());
                return Ok(());
            }
        }
        let since = Instant::now();
        let answer = next(after)?;
        if let Some((bytes, kind)) = answer["picture"].as_str().and_then(decoded) {
            after = answer["seq"].as_u64().or(after);
            let mut now = lock(&feed.now);
            now.seq += 1;
            now.picture = Arc::new(bytes);
            now.kind = kind;
            feed.changed.notify_all();
        }
        std::thread::sleep(pace.saturating_sub(since.elapsed()));
    }
}

impl Cameras {
    /// One more looks at the camera of `id`: at the one that runs, or at
    /// what `pictures` gives.
    pub fn watch(
        &self,
        id: &str,
        told: impl Fn(&str) -> String + Send + 'static,
        pictures: impl FnOnce() -> Result<Pictures, String>,
    ) -> Result<Viewer, String> {
        let mut feeds = lock(&self.0);
        if feeds
            .values()
            .map(|feed| lock(&feed.now).viewers)
            .sum::<usize>()
            >= MOST
        {
            return Err("Too many look at the cameras at once.".into());
        }
        if let Some(feed) = feeds.get(id) {
            let mut now = lock(&feed.now);
            if now.ended.is_none() {
                now.viewers += 1;
                drop(now);
                return Ok(Viewer(feed.clone()));
            }
        }
        let pictures = pictures()?;
        let feed = Arc::new(Feed::default());
        lock(&feed.now).viewers = 1;
        feeds.insert(id.to_owned(), feed.clone());
        let (all, of, runs) = (self.0.clone(), id.to_owned(), feed.clone());
        std::thread::Builder::new()
            .name("hub camera".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let ended = pictures.run(&runs);
                let mut now = lock(&runs.now);
                now.ended = Some(ended.err().map_or_else(String::new, |why| told(&why)));
                now.picture = Arc::default();
                runs.changed.notify_all();
                drop(now);
                // Only itself: another may have begun meanwhile.
                let mut feeds = lock(&all);
                if feeds.get(&of).is_some_and(|feed| Arc::ptr_eq(feed, &runs)) {
                    feeds.remove(&of);
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Viewer(feed))
    }

    /// How a camera is just now (`/elegoo/status`).
    pub fn state(&self, id: &str) -> Value {
        let feed = lock(&self.0).get(id).cloned();
        let state = feed.map_or("idle", |feed| {
            // Locked once: a second time in one expression waits for itself.
            let now = lock(&feed.now);
            match (&now.ended, now.seq) {
                (Some(_), _) => "failed",
                (None, 0) => "connecting",
                (None, _) => "live",
            }
        });
        json!({ "state": state, "message": "" })
    }
}

impl Viewer {
    /// The next picture after `after`, waited for no longer than `wait`.
    fn next(
        &self,
        after: u64,
        wait: Duration,
    ) -> Result<(u64, Arc<Vec<u8>>, &'static str), String> {
        let end = Instant::now() + wait;
        let mut now = lock(&self.0.now);
        loop {
            if let Some(why) = &now.ended {
                return Err(why.clone());
            }
            if now.seq > after {
                return Ok((now.seq, now.picture.clone(), now.kind));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("The camera sends no picture.".into());
            }
            now = (self.0.changed.wait_timeout(now, left))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Plays to a phone until it goes. `fps` 0 is every picture.
    pub fn play(&self, mut stream: TcpStream, fps: u32) {
        let first = match self.next(0, FIRST) {
            Ok(first) => first,
            Err(why) => {
                let body = json!({ "state": "failed", "message": why });
                let _ = (Answer::json(503, &body).with("X-Elegoo-Camera: failed"))
                    .send(&mut stream, false);
                return;
            }
        };
        let _ = stream.set_write_timeout(Some(TAKES));
        let head = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\n\
                    Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let least = fps.checked_sub(1).map(|_| Duration::from_secs(1) / fps);
        let mut next = Ok(first);
        while let Ok((seq, picture, kind)) = next {
            let sent = Instant::now();
            let head = format!(
                "--frame\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                picture.len()
            );
            let whole = (stream.write_all(head.as_bytes()))
                .and_then(|()| stream.write_all(&picture))
                .and_then(|()| stream.write_all(b"\r\n"));
            if whole.is_err() {
                return;
            }
            drop(picture);
            if let Some(least) = least {
                std::thread::sleep(least.saturating_sub(sent.elapsed()));
            }
            next = self.next(seq, NEXT);
        }
    }
}

#[cfg(test)]
#[path = "cameras_tests.rs"]
mod more_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_ends_with_is_told_as_the_printer_is() {
        // A port nobody listens at any more.
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/stream", gone.local_addr().unwrap());
        drop(gone);
        let target = target_of(&url, "127.0.0.1").unwrap();
        let cameras = Cameras::default();
        let told = |why: &str| format!("masked, {} bytes", why.len());
        let viewer = (cameras.watch("1", told, || Ok(Pictures::Stream(target)))).unwrap();
        let ended = viewer.next(0, FIRST).unwrap_err();
        assert!(ended.starts_with("masked, "), "{ended}");
    }
}
