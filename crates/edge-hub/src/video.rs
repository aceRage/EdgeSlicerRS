//! The H.264 of a camera for the apps, as go2rtc gives it to the C++ hub's
//! phones (`/api/ws?src=`, its "mse" mode): over a WebSocket the player
//! says which codecs it has, is told which one comes, and then gets an
//! MP4's start and one fragment a picture. The printer's own pictures go
//! out as they came (`mp4.rs`); nothing is decoded here.

use std::{
    collections::VecDeque,
    net::TcpStream,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tungstenite::{
    Error, Message, WebSocket,
    protocol::{Role, WebSocketConfig},
};

use crate::{
    cameras::{Viewer, lock},
    http::base64,
    mp4::{self, Pace, Track},
};

/// Kept of one camera: what a player needs to begin (all since a key
/// picture) and the round of pictures before it, for one that is a little
/// behind.
const MOST_BYTES: usize = 8 << 20;
const MOST_SHOTS: usize = 600;
/// The largest message a player may send: it only says its codecs.
const HELLO: usize = 4096;
const HELLO_TIME: Duration = Duration::from_secs(10);
/// How long a player waits for the first picture, and for another one.
const FIRST: Duration = Duration::from_secs(20);
const NEXT: Duration = Duration::from_secs(20);
/// A phone that takes nothing for so long is gone.
const TAKES: Duration = Duration::from_secs(10);
/// How often it is looked whether the player said something (a ping, or
/// that it goes).
const LISTENS: Duration = Duration::from_secs(1);

/// One picture.
struct Shot {
    seq: u64,
    key: bool,
    lasts: u32,
    track: Arc<Track>,
    sample: Vec<u8>,
}

/// The last pictures of a camera.
#[derive(Default)]
pub struct Video {
    track: Option<Arc<Track>>,
    shots: VecDeque<Arc<Shot>>,
    bytes: usize,
    seq: u64,
    pace: Pace,
}

impl Video {
    /// One picture as the device library gives it. False when it is of no
    /// use: nothing can be shown before a key picture.
    pub fn take(&mut self, unit: &Value) -> bool {
        let Some(data) = unit["h264"].as_str().and_then(base64) else {
            return false;
        };
        let units = mp4::units(&data);
        let key = unit["key"] == true;
        if key {
            // Most say the same again and again: a player goes on then.
            match Track::of(&units) {
                Some(track) if self.track.as_deref() != Some(&track) => {
                    self.track = Some(Arc::new(track));
                }
                Some(_) => {}
                None => return false,
            }
            let last = self.shots.iter().rposition(|shot| shot.key).unwrap_or(0);
            for old in self.shots.drain(..last) {
                self.bytes -= old.sample.len();
            }
        }
        let Some(track) = self.track.clone() else {
            return false;
        };
        let sample = mp4::sample(&units);
        if self.shots.len() >= MOST_SHOTS || self.bytes + sample.len() > MOST_BYTES {
            self.shots.clear();
            self.bytes = 0;
        }
        if sample.is_empty() || (self.shots.is_empty() && !key) || sample.len() > MOST_BYTES {
            return false;
        }
        self.seq += 1;
        self.bytes += sample.len();
        self.shots.push_back(Arc::new(Shot {
            seq: self.seq,
            key,
            lasts: self.pace.lasts(unit["time"].as_i64().unwrap_or(0)),
            track,
            sample,
        }));
        true
    }

    /// What a player that had `after` is shown next: the one after it, or
    /// the last key picture when that is gone or it has only come.
    fn next(&self, after: u64) -> Option<Arc<Shot>> {
        let first = self.shots.front()?;
        if after >= first.seq {
            return self.shots.get((after + 1 - first.seq) as usize).cloned();
        }
        if after + 1 == first.seq && after > 0 {
            return Some(first.clone());
        }
        self.shots.iter().rfind(|shot| shot.key).cloned()
    }
}

/// Whether a player that offers `codecs` plays H.264. One that offers
/// nothing takes what comes.
fn plays(codecs: &str) -> bool {
    codecs.trim().is_empty() || (codecs.split(',')).any(|codec| codec.trim().starts_with("avc1"))
}

impl Viewer {
    fn shot(&self, after: u64, wait: Duration) -> Result<Arc<Shot>, String> {
        let end = Instant::now() + wait;
        let mut now = lock(&self.0.now);
        loop {
            if let Some(why) = &now.ended {
                return Err(why.clone());
            }
            if let Some(shot) = now.video.next(after) {
                return Ok(shot);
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
}

struct Player(WebSocket<TcpStream>);

impl Player {
    fn say(&mut self, kind: &str, value: &str) -> Result<(), Error> {
        let text = json!({ "type": kind, "value": value }).to_string();
        self.0.send(Message::text(text))
    }

    /// The codecs the player has, once it has said so.
    fn hello(&mut self) -> Result<Option<String>, Error> {
        let until = Instant::now() + HELLO_TIME;
        while Instant::now() < until {
            match self.0.read()? {
                Message::Text(text) => {
                    let said: Value = serde_json::from_str(&text).unwrap_or_default();
                    return Ok((said["type"] == "mse")
                        .then(|| said["value"].as_str().unwrap_or_default().to_owned()));
                }
                Message::Ping(_) | Message::Pong(_) => {}
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Answers what the player sent meanwhile, without waiting for it.
    fn listen(&mut self) -> Result<(), Error> {
        self.0.get_ref().set_nonblocking(true)?;
        let mut said = Ok(());
        // One that talks without end is not listened to for longer.
        for _ in 0..8 {
            match self.0.read() {
                Ok(_) => {}
                Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    said = Err(error);
                    break;
                }
            }
        }
        self.0.get_ref().set_nonblocking(false)?;
        said
    }

    fn play(&mut self, viewer: &Viewer) -> Result<(), Error> {
        let mut shot = match viewer.shot(0, FIRST) {
            Ok(shot) => shot,
            Err(why) => return self.say("error", &why),
        };
        let kind = format!("video/mp4; codecs=\"{}\"", shot.track.codec);
        self.say("mse", &kind)?;
        self.0.send(Message::binary(shot.track.start.clone()))?;
        let (mut number, mut time, mut heard) = (0u32, 0u64, Instant::now());
        loop {
            number = number.wrapping_add(1);
            let fragment = mp4::fragment(number, time, shot.lasts, shot.key, &shot.sample);
            self.0.send(Message::binary(fragment))?;
            time += u64::from(shot.lasts);
            if heard.elapsed() >= LISTENS {
                self.listen()?;
                heard = Instant::now();
            }
            let next = match viewer.shot(shot.seq, NEXT) {
                Ok(next) => next,
                Err(why) => return self.say("error", &why),
            };
            if !Arc::ptr_eq(&next.track, &shot.track) {
                self.0.send(Message::binary(next.track.start.clone()))?;
            }
            shot = next;
        }
    }
}

/// Plays to a phone whose WebSocket has just been opened, until it goes.
/// `watch` is asked for the camera once the player has said what it takes.
pub fn play(stream: TcpStream, watch: impl FnOnce() -> Result<Viewer, String>) {
    let _ = stream.set_write_timeout(Some(TAKES));
    let _ = stream.set_read_timeout(Some(HELLO_TIME));
    let limits = WebSocketConfig::default()
        .max_message_size(Some(HELLO))
        .max_frame_size(Some(HELLO));
    let mut player = Player(WebSocket::from_raw_socket(
        stream,
        Role::Server,
        Some(limits),
    ));
    let played = match player.hello() {
        Ok(Some(codecs)) if plays(&codecs) => match watch() {
            Ok(viewer) => player.play(&viewer),
            Err(why) => player.say("error", &why),
        },
        Ok(Some(_)) => player.say("error", "This device does not play H.264 video."),
        Ok(None) => player.say("error", "This hub sends a camera's video as MSE alone."),
        Err(error) => Err(error),
    };
    if played.is_ok() {
        let _ = player.0.close(None);
        let _ = player.0.flush();
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
