//! The printers' cameras for the phones (BambuCamRelay.cpp,
//! ElegooCamRelay.cpp): pictures one after another in one answer that does
//! not end (`multipart/x-mixed-replace`), which is what the apps' own
//! camera screens play. However many look, a printer is asked once: one
//! thread takes its pictures and each viewer is handed the newest, so a
//! slow phone misses pictures and never holds up the others or fills the
//! memory. A moment after the last viewer left, the printer is let go.
//!
//! That is for cameras that send single pictures. The video of one that
//! sends H.264 is handed on as it is, in another wrapping (`video.rs`):
//! decoding and encoding it again is out of reach for a small computer and
//! is not done here.

use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, TcpStream},
    panic::AssertUnwindSafe,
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

use crate::{
    http::{Answer, decoded},
    video::Video,
};

/// A printer is let go this long after the last viewer (`kLingerMs`).
const LINGER: Duration = Duration::from_millis(1500);
/// The longest a viewer waits for a first picture, and for another one.
const FIRST: Duration = Duration::from_secs(15);
const NEXT: Duration = Duration::from_secs(20);
/// A phone that takes nothing for so long is gone.
const TAKES: Duration = Duration::from_secs(10);
/// Between two pictures, where the family does not say.
const PACE: Duration = Duration::from_millis(100);
/// How long a camera waits for the one before it to be let go.
const LET_GO: Duration = Duration::from_secs(5);
const BROKE: &str = "The camera broke off.";
const ONE_AT_A_TIME: &str = "Another Bambu printer's camera is being shown, and only one can be at a time. Close that one first.";
/// Viewers of all cameras together, and from one address: one phone must
/// not keep the others out.
const MOST: usize = 32;
const FROM_ONE: usize = 12;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Bambu models whose camera sends single pictures ("local" for
/// `liveview` in the reference's resources/printers); the others send H.264.
const BAMBU_PICTURES: [&str; 5] = ["P1P", "P1S", "A1", "A1 mini", "A2L"];

/// What the apps call the route of a printer's camera: "p1" (`/bambu`),
/// "elegoo" (`/elegoo`, asked for its state first) or "go2rtc" (H.264, over
/// `/api/ws`). None for a camera they cannot be shown from here.
pub fn kind(caps: &Caps, reading: &Reading, ip: &str, model: &str) -> Option<&'static str> {
    if caps.camera_frames {
        let model = model.trim();
        let model = model.strip_prefix("Bambu Lab ").unwrap_or(model);
        return Some(match caps.family {
            "elegoo" => "elegoo",
            "bambu" if !model.is_empty() && !BAMBU_PICTURES.contains(&model) => VIDEO,
            _ => "p1",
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

/// The kind of a camera that sends H.264.
pub const VIDEO: &str = "go2rtc";

#[derive(Default)]
pub(crate) struct Now {
    /// Where each of them looks from.
    viewers: Vec<IpAddr>,
    left: Option<Instant>,
    pub video: Video,
    seq: u64,
    picture: Arc<Vec<u8>>,
    kind: &'static str,
    /// It is over, and why.
    pub ended: Option<String>,
    /// The printer has been let go too.
    done: bool,
}

#[derive(Default)]
pub(crate) struct Feed {
    pub now: Mutex<Now>,
    pub changed: Condvar,
    way: Way,
}

/// How a camera is come by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    /// Its H.264 is wanted, not single pictures.
    pub video: bool,
    /// Of the cameras with this only one can be had at a time (a Bambu
    /// printer's: ULTRANET_BRIDGE.md, section 15.1).
    pub alone: bool,
}

/// The cameras being looked at.
#[derive(Default)]
pub struct Cameras(Arc<Mutex<HashMap<String, Arc<Feed>>>>);

/// One who looks. The camera is let go with the last of them.
pub struct Viewer(pub(crate) Arc<Feed>, IpAddr);

impl Drop for Viewer {
    fn drop(&mut self) {
        let mut now = lock(&self.0.now);
        if let Some(at) = now.viewers.iter().position(|from| *from == self.1) {
            now.viewers.swap_remove(at);
        }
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
                let started = call("start", json!({ "h264": feed.way.video }))?;
                let video = started["kind"] == "h264";
                if video != feed.way.video {
                    let _ = call("stop", json!({}));
                    return Err(
                        "This camera sends another kind of video than its model does.".into(),
                    );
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

/// Takes pictures until nobody looks. A device library that breaks over
/// them ends the camera alone, which is then let go as ever.
fn pump(
    feed: &Feed,
    pace: Duration,
    next: impl FnMut(Option<u64>) -> Result<Value, String>,
) -> Result<(), String> {
    std::panic::catch_unwind(AssertUnwindSafe(|| taken(feed, pace, next)))
        .unwrap_or_else(|_| Err(BROKE.into()))
}

fn taken(
    feed: &Feed,
    pace: Duration,
    mut next: impl FnMut(Option<u64>) -> Result<Value, String>,
) -> Result<(), String> {
    let mut after = None;
    loop {
        {
            let mut now = lock(&feed.now);
            if now.ended.is_some() {
                return Ok(());
            }
            if now.viewers.is_empty() && now.left.is_none_or(|at| at.elapsed() >= LINGER) {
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
        let units = answer["units"].as_array().map_or(&[][..], Vec::as_slice);
        if feed.way.video && !units.is_empty() {
            let mut now = lock(&feed.now);
            for unit in units {
                after = unit["seq"].as_u64().or(after);
                if now.video.take(unit) {
                    now.seq += 1;
                }
            }
            feed.changed.notify_all();
        }
        std::thread::sleep(pace.saturating_sub(since.elapsed()));
    }
}

/// A camera's thread. However that ends, or if it never began, the camera
/// is over then: one left standing would keep itself, and every other
/// Bambu camera, from being shown again.
struct Run<F: Fn(&str) -> String> {
    all: Arc<Mutex<HashMap<String, Arc<Feed>>>>,
    id: String,
    feed: Arc<Feed>,
    ended: Result<(), String>,
    told: F,
}

impl<F: Fn(&str) -> String> Run<F> {
    fn go(mut self, before: Vec<Arc<Feed>>, pictures: Pictures) {
        for feed in before {
            feed.let_go();
        }
        self.ended = pictures.run(&self.feed);
    }
}

impl<F: Fn(&str) -> String> Drop for Run<F> {
    fn drop(&mut self) {
        let why = (self.ended.as_ref().err()).map_or_else(String::new, |why| (self.told)(why));
        let mut now = lock(&self.feed.now);
        now.done = true;
        now.ended = Some(why);
        now.picture = Arc::default();
        now.video = Video::default();
        self.feed.changed.notify_all();
        drop(now);
        // Only itself: another may have begun meanwhile.
        let mut feeds = lock(&self.all);
        if (feeds.get(&self.id)).is_some_and(|feed| Arc::ptr_eq(feed, &self.feed)) {
            feeds.remove(&self.id);
        }
    }
}

impl Cameras {
    /// One more looks at the camera of `id`, from `from`: at the one that
    /// runs, or at what `pictures` gives.
    pub fn watch(
        &self,
        id: &str,
        from: IpAddr,
        way: Way,
        told: impl Fn(&str) -> String + Send + 'static,
        pictures: impl FnOnce() -> Result<Pictures, String>,
    ) -> Result<Viewer, String> {
        let mut feeds = lock(&self.0);
        let (mut all, mut mine) = (0, 0);
        for feed in feeds.values() {
            let now = lock(&feed.now);
            all += now.viewers.len();
            mine += now.viewers.iter().filter(|other| **other == from).count();
        }
        if all >= MOST || mine >= FROM_ONE {
            return Err("Too many look at the cameras at once.".into());
        }
        if let Some(feed) = feeds.get(id) {
            let mut now = lock(&feed.now);
            if now.ended.is_none() {
                if feed.way != way {
                    return Err("This camera is not shown that way.".into());
                }
                now.viewers.push(from);
                drop(now);
                return Ok(Viewer(feed.clone(), from));
            }
        }
        // The one before it is let go first, or its end would be this
        // one's: the same camera's, or the last of those only one of which
        // can be had.
        let mut before = Vec::new();
        for (other, feed) in feeds.iter() {
            if other == id || (way.alone && feed.way.alone) {
                let now = lock(&feed.now);
                if !now.viewers.is_empty() && now.ended.is_none() {
                    return Err(ONE_AT_A_TIME.into());
                }
                drop(now);
                before.push(feed.clone());
            }
        }
        let pictures = pictures()?;
        for feed in &before {
            lock(&feed.now).ended.get_or_insert_default();
        }
        let feed = Arc::new(Feed {
            way,
            ..Feed::default()
        });
        lock(&feed.now).viewers.push(from);
        let viewer = Viewer(feed.clone(), from);
        feeds.insert(id.to_owned(), feed.clone());
        // Not under the lock: a thread that cannot begin ends its camera.
        drop(feeds);
        let run = Run {
            all: self.0.clone(),
            id: id.to_owned(),
            feed,
            ended: Err(BROKE.into()),
            told,
        };
        std::thread::Builder::new()
            .name("hub camera".into())
            .stack_size(512 * 1024)
            .spawn(move || run.go(before, pictures))
            .map_err(|error| error.to_string())?;
        Ok(viewer)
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

impl Feed {
    /// Waits until its printer has been let go, or takes too long over it.
    fn let_go(&self) {
        let now = lock(&self.now);
        drop(
            self.changed
                .wait_timeout_while(now, LET_GO, |now| !now.done),
        );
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

    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn a_camera_whose_thread_never_ran_is_over_and_gone() {
        let cameras = Cameras::default();
        let feed = Arc::new(Feed::default());
        lock(&cameras.0).insert("1".into(), feed.clone());
        drop(Run {
            all: cameras.0.clone(),
            id: "1".into(),
            feed: feed.clone(),
            ended: Err(BROKE.into()),
            told: str::to_owned,
        });
        assert_eq!(lock(&feed.now).ended.as_deref(), Some(BROKE));
        assert!(lock(&feed.now).done && lock(&cameras.0).is_empty());
    }

    #[test]
    fn what_a_camera_ends_with_is_told_as_the_printer_is() {
        // A port nobody listens at any more.
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/stream", gone.local_addr().unwrap());
        drop(gone);
        let target = target_of(&url, "127.0.0.1").unwrap();
        let cameras = Cameras::default();
        let told = |why: &str| format!("masked, {} bytes", why.len());
        let viewer = (cameras.watch("1", HERE, Way::default(), told, || {
            Ok(Pictures::Stream(target))
        }))
        .unwrap();
        let ended = viewer.next(0, FIRST).unwrap_err();
        assert!(ended.starts_with("masked, "), "{ended}");
    }
}
