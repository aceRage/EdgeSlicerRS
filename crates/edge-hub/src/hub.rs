//! The hub itself: its settings, its door, and what is answered where
//! (RemoteHub.cpp `serve`, `handle_phone`, `handle_discover`).

use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use edge_devices::test_mode;
use ring::hmac;
use serde_json::{Value, json};

use crate::{
    announce::{Announcer, Place, Told},
    cameras::VIDEO,
    events::Events,
    http::{self, Answer, Request, form, percent_decode, percent_encode},
    known::{CHALLENGE_MS, Challenges},
    net, pairing,
    pairing::{Created, Requests, State},
    printers::{Board, Hide, Listed, News, Printers, skip},
    push::{self, Identity, Push},
    remote::{self, Entry, Remote},
    server::{self, Listening, Ports, Reach, Reply, Serve, Wrong},
    settings::Settings,
};

/// A body of the pairing routes, and of anything else a phone sends now.
const SMALL: usize = 4 * 1024;

/// What this hub can do, as the apps look for it (`pair_features`). What a
/// later stage brings is left out, so that an app shows what it shows with
/// a hub from before it.
const FEATURES: [&str; 11] = [
    "events",
    "control",
    "summary",
    "thumbnail",
    "hubid",
    "lan_discovery",
    "known_device",
    "printer_skip_objects",
    "apppush",
    "push_levels",
    "live_activity",
];

/// How long a phone waits for printers that have not been asked lately.
const FRESH: Duration = Duration::from_millis(1200);

pub struct Config {
    /// A folder of the hub's own.
    pub folder: PathBuf,
    pub version: String,
    pub ports: Ports,
    pub reach: Reach,
    /// Whether the apps can find it on the network.
    pub announce: bool,
    /// The printers it tells of.
    pub printers: Arc<dyn Printers>,
    /// What opens `/hub/...` to a program of the same person on this
    /// computer ([`secret`]); none, and there is no such door.
    pub control: Option<String>,
    /// Tailscale's program, for one that is not in its usual place.
    pub tailscale: Option<PathBuf>,
    /// The push service notifications go through ([`crate::PUSH_SERVICE`]);
    /// none, and phones are not notified.
    pub push: Option<String>,
}

/// A secret for [`Config::control`].
pub fn secret() -> Result<String, String> {
    Ok(crate::settings::hex(&crate::settings::random::<32>()?))
}

/// Before Tailscale is asked again for what did not work; then longer.
const PAUSE: Duration = if edge_devices::MOCKED {
    Duration::from_millis(200)
} else {
    Duration::from_secs(60)
};

#[derive(Default)]
struct Door {
    listening: Option<Listening>,
    announcer: Option<Announcer>,
    board: Option<Arc<Board>>,
    /// Why it is not open though it is turned on.
    trouble: String,
}

struct Inner {
    config: Config,
    host: String,
    settings: Mutex<Settings>,
    requests: Mutex<Requests>,
    challenges: Mutex<Challenges>,
    wrong: Mutex<Wrong>,
    door: Mutex<Door>,
    events: Arc<Mutex<Events>>,
    remote: Remote,
    push: Arc<Push>,
}

/// One hub. It closes when this is dropped.
pub struct Hub(Arc<Inner>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn now() -> i64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |past| past.as_millis() as i64)
}

impl Hub {
    /// The hub kept in the folder, open if it was left on. Trouble with
    /// opening the door is told by [`Hub::state`], and is no error here.
    pub fn open(mut config: Config) -> Result<Self, String> {
        // A copy of the app that an agent drives has its hub on this
        // computer alone, away from the ports of the person's own.
        if test_mode::enabled() {
            (config.ports, config.reach) = (Ports::Any, Reach::Here);
            config.announce = false;
            // Nor does it notify anybody, but through a pretend service.
            config.push = std::env::var("EDGE_PUSH_URL").ok();
        }
        let settings = Settings::open(&config.folder)?;
        (config.printers).hide(Hide::new(&settings.ids));
        let events = Events::open(config.folder.join("events.json"));
        let on = settings.phone;
        let own = test_mode::enabled() || cfg!(test);
        let notes = Push::open(
            config.folder.join("push.json"),
            match own {
                true => config.folder.join("claims"),
                false => Push::claims(),
            },
            config.push.as_deref(),
            settings.pair().map(|pair| Identity {
                hubid: settings.hubid.clone(),
                public_key: settings.public_key.clone(),
                pair,
            }),
        )?;
        let hub = Self(Arc::new(Inner {
            host: net::host_name(),
            remote: Remote::open(&config.folder, config.tailscale.take(), &settings.hubid),
            config,
            settings: Mutex::new(settings),
            requests: Mutex::default(),
            challenges: Mutex::default(),
            wrong: Mutex::default(),
            events: Arc::new(Mutex::new(events)),
            push: Arc::new(notes),
            door: Mutex::default(),
        }));
        if !on || hub.open_door().is_err() {
            // What a hub before this one left published is taken away.
            hub.0.settle(None);
        }
        Ok(hub)
    }

    fn open_door(&self) -> Result<(), String> {
        let inner = &self.0;
        let mut door = lock(&inner.door);
        if door.listening.is_some() {
            return Ok(());
        }
        let before = lock(&inner.settings).port;
        let serve = Arc::new(Route(Arc::downgrade(inner)));
        match server::start(inner.config.ports, inner.config.reach, before, serve) {
            Ok(listening) => {
                inner.push.wake();
                let mut settings = lock(&inner.settings);
                if inner.config.ports == Ports::Usual && settings.port != Some(listening.port) {
                    settings.port = Some(listening.port);
                    settings.save()?;
                }
                drop(settings);
                door.listening = Some(listening);
                door.board = Some(Arc::new(inner.board()?));
                door.trouble.clear();
                inner.announce(&mut door);
                drop(door);
                inner.settle(None);
                Ok(())
            }
            Err(error) => {
                door.trouble.clone_from(&error);
                Err(error)
            }
        }
    }

    /// "Phone access" on or off. Off closes the door and every connection.
    pub fn turn(&self, on: bool) -> Result<(), String> {
        let kept = {
            let mut settings = lock(&self.0.settings);
            match std::mem::replace(&mut settings.phone, on) == on {
                true => Ok(()),
                false => settings.save(),
            }
        };
        if on {
            kept?;
            return self.open_door();
        }
        // Closed all the same when that could not be written.
        let mut door = lock(&self.0.door);
        *door = Door::default();
        lock(&self.0.requests).drop_all();
        // The printers are not watched now: another hub may tell of them.
        self.0.push.hush();
        drop(door);
        self.0.settle(None);
        kept
    }

    /// Remote access on or off; none looks once more at what is missing.
    /// It takes Tailscale a while: [`Hub::state`] tells how it went.
    pub fn remote(&self, on: Option<bool>) -> Result<(), String> {
        self.0.turn_remote(on)
    }

    /// "New link": every phone paired by the one before is out. `forget`
    /// also the ones that could come back by themselves, first.
    pub fn new_link(&self, forget: bool) -> Result<(), String> {
        self.0.new_link(forget, None)
    }

    /// The person's word on a phone that asks to be paired. False when it
    /// does not wait any more.
    pub fn decide(&self, id: &str, allow: bool) -> bool {
        self.0.decide(id, allow)
    }

    /// Lets a phone paired before not come back by itself any more; all of
    /// them for no key.
    pub fn forget(&self, key: Option<&str>) -> Result<(), String> {
        let mut settings = lock(&self.0.settings);
        match key {
            Some(key) => {
                settings.known.forget(key);
            }
            None => settings.known.forget_all(),
        }
        let kept = settings.save();
        // Nor is it told any more what happens here.
        kept.and(self.0.push.forget(key))
    }

    /// "Notifications on the phones" on or off.
    pub fn notify(&self, on: bool) -> Result<(), String> {
        self.0.push.turn(on)
    }

    /// Whether phones may ask to be paired, whether known ones come back by
    /// themselves, and the hub's name; what is None stays.
    pub fn set(
        &self,
        lan_pairing: Option<bool>,
        reconnect_known: Option<bool>,
        name: Option<&str>,
    ) -> Result<(), String> {
        {
            let mut settings = lock(&self.0.settings);
            settings.lan_pairing = lan_pairing.unwrap_or(settings.lan_pairing);
            settings.reconnect_known = reconnect_known.unwrap_or(settings.reconnect_known);
            if let Some(name) = name {
                settings.name = pairing::clean(name);
            }
            settings.save()?;
        }
        // What is announced says both.
        self.0.announce(&mut lock(&self.0.door));
        Ok(())
    }

    /// The link to pair a phone with, for the person at this computer. None
    /// while the hub is closed or no network is there.
    pub fn link(&self) -> Option<String> {
        self.0.links().into_iter().next()
    }

    pub fn port(&self) -> Option<u16> {
        self.0.port()
    }

    /// The printers as the phones are shown them.
    pub fn printers(&self, wait: Duration) -> Vec<Value> {
        let Some(board) = self.0.printers() else {
            return Vec::new();
        };
        board.look(wait);
        board.rows("")
    }

    /// What the person at this computer is shown. It holds the link: never
    /// for a log.
    pub fn state(&self) -> Value {
        self.0.state()
    }

    /// Closes it, as dropping it does: what has to be said of the address
    /// it had in the person's Tailscale, when that could not be taken away.
    pub fn close(self) -> Option<&'static str> {
        self.0.close()
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl remote::Door for Inner {
    fn port(&self) -> Option<u16> {
        Self::port(self)
    }

    fn cut(&self) {
        if let Some(listening) = &lock(&self.door).listening {
            listening.cut_sent_on();
        }
    }
}

impl Inner {
    fn close(&self) -> Option<&'static str> {
        *lock(&self.door) = Door::default();
        self.remote.close()
    }

    /// What is published follows what is open and what is wanted (`on`; none
    /// for as before), on a thread of its own: Tailscale takes its time.
    fn settle(self: &Arc<Self>, on: Option<bool>) {
        let Some(mut wish) = self.remote.wish(on) else {
            return;
        };
        let inner = Arc::downgrade(self);
        std::thread::spawn(move || {
            let mut pause = PAUSE;
            // Tailscale may start after the hub, or not answer for a while.
            while let Some(it) = inner.upgrade()
                && !it.remote.settle(wish, &*it)
            {
                drop(it);
                std::thread::sleep(pause);
                pause = (pause * 2).min(16 * PAUSE);
                match inner.upgrade().and_then(|it| it.remote.again(wish)) {
                    Some(next) => wish = next,
                    None => return,
                }
            }
        });
    }

    fn turn_remote(self: &Arc<Self>, on: Option<bool>) -> Result<(), String> {
        if on == Some(true) && self.port().is_none() {
            return Err("Let phones connect first.".into());
        }
        self.settle(on);
        if on == Some(false) {
            // Nobody new is let in from here on; now those who were.
            remote::Door::cut(&**self);
        }
        Ok(())
    }

    /// Remote access, for the person at this computer.
    fn remote_state(&self) -> Value {
        let standing = self.remote.standing();
        let link = self.remote.link(&lock(&self.settings).token);
        let action = standing
            .action
            .map(|(words, page)| json!({ "words": words, "page": page }));
        json!({
            "on": self.remote.is_on(),
            "state": standing.state.word(),
            "message": standing.message,
            "left": self.remote.left(),
            "action": action,
            "link": Some(link).filter(|link| !link.is_empty()),
        })
    }

    /// "New link": every phone paired by the one before is out. `forget`
    /// also the ones that could come back by themselves, first.
    fn new_link(&self, forget: bool, asked_by: Option<SocketAddr>) -> Result<(), String> {
        let kept = {
            let mut settings = lock(&self.settings);
            if forget {
                settings.known.forget_all();
            }
            let kept = settings.new_link();
            lock(&self.requests).drop_all();
            // Whoever had the old link is told nothing more either. What
            // could not be written holds until the hub ends all the same.
            kept.and(self.push.forget(None))
        };
        if let Some(listening) = &lock(&self.door).listening {
            listening.cut_all(asked_by);
        }
        kept
    }

    /// The person's word on a phone that asks to be paired. False when it
    /// does not wait any more.
    fn decide(&self, id: &str, allow: bool) -> bool {
        lock(&self.requests).decide(id, allow, now())
    }

    /// What the person at this computer is shown. It holds the link: never
    /// for a log.
    fn state(&self) -> Value {
        let inner = self;
        let links = inner.links();
        let remote = inner.remote_state();
        let push = inner.push.state();
        let pending = lock(&inner.requests).pending(now());
        let door = lock(&inner.door);
        let settings = lock(&inner.settings);
        let known = |k: &crate::known::Known| json!({ "key": k.key, "label": k.label, "added": k.added, "seen": k.seen });
        json!({
            "on": settings.phone,
            "open": door.listening.is_some(),
            "trouble": door.trouble,
            "port": door.listening.as_ref().map(|up| up.port),
            "connections": door.listening.as_ref().map_or(0, Listening::connections),
            "announced": door.announcer.is_some(),
            "name": settings.shown_name(&inner.host),
            "link": links.first(),
            "links": links,
            "link_number": settings.token_version,
            "remote": remote,
            "lan_pairing": settings.lan_pairing,
            "reconnect_known": settings.reconnect_known,
            "push": push,
            "known": settings.known.all().iter().map(known).collect::<Vec<_>>(),
            "asking": pending.map(|p| json!({
                "id": p.id, "device": p.device, "ip": p.ip, "code": p.code, "expires_in": p.expires_in,
            })),
        })
    }

    /// The printers are watched while the door is open.
    fn board(&self) -> Result<Board, String> {
        let (events, push) = (self.events.clone(), self.push.clone());
        let printers = self.config.printers.clone();
        let instance = lock(&self.settings).instance.clone();
        Board::start(self.config.printers.clone(), move |news| {
            let event = match news {
                News::Event(event) => event,
                News::Row(row, claim) => return push.progress(&row, &claim),
                News::List(ids) => return push.printers(ids),
            };
            let mut events = lock(&events);
            if !events.add(event, &instance, now()) {
                return;
            }
            let Some(event) = events.newest().cloned() else {
                return;
            };
            drop(events);
            push.event(&event, || {
                let list = printers.list();
                let of = list.iter().find(|p| event["printer"]["id"] == p.id);
                of.map(Listed::claim).unwrap_or_default()
            });
        })
    }

    fn printers(&self) -> Option<Arc<Board>> {
        lock(&self.door).board.clone()
    }

    /// Whether a request has the link.
    fn knows(&self, request: &Request) -> bool {
        if request.path == SOCKET {
            return self.streamed(request).is_some();
        }
        let link = request.path.strip_prefix("/r/").unwrap_or_default();
        let token = link.split('/').next().unwrap_or_default();
        pairing::same(&lock(&self.settings).token, token)
    }

    /// The settings, while the link a request came by is still the one.
    /// What a request writes for its phone it writes while it holds these:
    /// else a new link could be made after the request was let in and before
    /// it writes, and the phone be back in the lists that were just emptied.
    fn linked(&self, link: u64) -> Result<MutexGuard<'_, Settings>, Answer> {
        let settings = lock(&self.settings);
        match settings.token_version == link {
            true => Ok(settings),
            false => Err(Answer::error(404, "that link was replaced")),
        }
    }

    fn announce(&self, door: &mut Door) {
        let Some(port) = door.listening.as_ref().map(|up| up.port) else {
            return;
        };
        if !self.config.announce || self.config.reach != Reach::Network {
            return;
        }
        let settings = lock(&self.settings);
        let told = Told {
            name: settings.shown_name(&self.host),
            hubid: settings.hubid.clone(),
            instance: settings.instance.clone(),
            version: self.config.version.clone(),
            pairing: settings.lan_pairing,
            port,
        };
        drop(settings);
        door.announcer = None;
        // Without it the hub still works by its link and its address.
        door.announcer = Announcer::start(Place::Network, told).ok();
    }

    fn port(&self) -> Option<u16> {
        lock(&self.door).listening.as_ref().map(|up| up.port)
    }

    /// The hosts a phone may try, best first.
    fn ips(&self) -> Vec<String> {
        match self.config.reach {
            Reach::Here => vec!["127.0.0.1".into()],
            Reach::Network => net::addresses().iter().map(ToString::to_string).collect(),
        }
    }

    fn links(&self) -> Vec<String> {
        let Some(port) = self.port() else {
            return Vec::new();
        };
        let token = lock(&self.settings).token.clone();
        (self.ips().iter())
            .map(|ip| format!("http://{ip}:{port}/r/{token}/"))
            .collect()
    }

    /// The names and addresses that `/pair`, `/summary` and `/state` share.
    fn who(&self) -> Value {
        let link = self.links().into_iter().next().unwrap_or_default();
        let settings = lock(&self.settings);
        json!({
            "name": self.host,
            "hub": settings.shown_name(&self.host),
            "host": self.host,
            "version": self.config.version,
            "hub_instance": settings.instance,
            "urls": { "lan": link, "remote": self.remote.link(&settings.token), "relay": "" },
        })
    }

    /// The pairing document (`pair_json`).
    fn pair(&self) -> Value {
        let mut out = self.who();
        let settings = lock(&self.settings);
        out["hubid"] = json!(settings.hubid);
        out["public_key"] = json!(settings.public_key);
        out["token_version"] = json!(settings.token_version);
        drop(settings);
        out["ips"] = json!(self.ips());
        // One service carries both kinds of phones.
        let push = self.push.works();
        out["push"] = json!({ "webpush": false, "apns": push, "fcm": push, "unified": false });
        out["features"] = json!(FEATURES);
        out["capabilities"] = json!(FEATURES);
        out
    }

    /// One answer for the apps' Devices screen (`summary_json`).
    fn summary(&self) -> Value {
        let mut out = self.who();
        out["lan_url"] = out["urls"]["lan"].clone();
        out["remote_url"] = out["urls"]["remote"].clone();
        out["last_id"] = json!(lock(&self.events).last());
        out["printers"] = json!(self.rows());
        out
    }

    fn rows(&self) -> Vec<Value> {
        let Some(board) = self.printers() else {
            return Vec::new();
        };
        board.look(FRESH);
        let link = format!("/r/{}", lock(&self.settings).token);
        let mut rows = board.rows(&link);
        for row in &mut rows {
            // What a Live Activity this hub starts names the printer by.
            let id = self.push.id(row["id"].as_str().unwrap_or_default());
            row["push_id"] = json!(id);
        }
        rows
    }

    /// The camera wall and the ways here (`state_for_phone`).
    fn wall(&self) -> Value {
        let link = self.links().into_iter().next().unwrap_or_default();
        let cameras = self.printers().map(|board| board.cameras());
        let token = lock(&self.settings).token.clone();
        let remote = self.remote.link(&token);
        let hosts: Vec<Value> = (cameras.into_iter().flatten())
            .map(|(id, alias, kind)| {
                let stream = match kind == VIDEO {
                    true => stream_name(&token, &id),
                    false => String::new(),
                };
                json!({
                    "id": id, "alias": alias, "rkind": kind, "rname": stream, "rurl": "",
                    "relay": false, "qnames": {},
                })
            })
            .collect();
        json!({
            "hosts": hosts,
            "active": [],
            "webrtc": false,
            "video_note": "",
            "quality": [],
            "quality_mjpeg": false,
            "mosaic": false,
            "lan_url": link,
            "remote_url": remote,
            "relay_url": "",
            "ips": self.ips(),
            "printers": self.rows(),
            "hub_instance": lock(&self.settings).instance,
        })
    }

    fn events(&self, since: u64) -> Value {
        let instance = lock(&self.settings).instance.clone();
        lock(&self.events).after(since, &instance)
    }

    /// The hub's own row of `/api/instances`: the apps ask a slicer window
    /// for the printers and their controls, and it stands for one.
    fn instances(&self) -> Value {
        let pid = std::process::id();
        json!({ "instances": [{
            "id": pid, "pid": pid, "index": 1, "title": "", "path": "", "hidden": false,
            "slicing": false, "needs_attention": false, "attention_reason": "",
        }] })
    }

    /// `/i/<pid>/api/...`: of what a slicer window answers, the printers.
    fn window(&self, request: &Request, rest: &str, body: &[u8]) -> Answer {
        let get = matches!(request.method.as_str(), "GET" | "HEAD");
        let (pid, route) = rest.split_once('/').unwrap_or((rest, ""));
        let Some(board) = self
            .printers()
            .filter(|_| pid == std::process::id().to_string())
        else {
            return Answer::error(404, "no such slicer instance");
        };
        if get && route == "api/printers" {
            return Answer::json(200, &json!({ "printers": self.rows() }));
        }
        if get && let Some(number) = route.strip_prefix("api/jobs/") {
            return match number.parse().ok().and_then(|number| board.job(number)) {
                Some(job) => Answer::json(200, &job),
                None => Answer::error(404, "no such job"),
            };
        }
        let of = route.strip_prefix("api/printers/");
        let phone = request.from.ip().to_canonical();
        if get && let Some(id) = of.and_then(|r| r.strip_suffix("/objects")) {
            return skip::answer(board.objects(&percent_decode(id), phone));
        }
        let of = of.and_then(|r| r.strip_suffix("/control"));
        match of.filter(|_| request.method == "POST") {
            Some(id) => {
                let body = String::from_utf8_lossy(body);
                let asked = form(if body.is_empty() {
                    &request.query
                } else {
                    &body
                });
                let id = percent_decode(id);
                let action = asked.iter().find(|(key, _)| key == "action");
                if action.is_some_and(|(_, action)| action == skip::ACTION) {
                    return skip::answer(board.skip(&id, phone, &asked));
                }
                match board.control(&id, &asked) {
                    Ok(job) => Answer::json(200, &job),
                    Err((status, why)) => Answer::error(status, &why),
                }
            }
            None => Answer::error(404, "route not proxied; see /api"),
        }
    }

    /// The pictures of a printer's camera, which go on until the phone
    /// leaves.
    fn camera(&self, request: &Request) -> Reply {
        let id = request.asked("id").unwrap_or_default();
        let watched = match self.printers() {
            Some(board) => board.watch(&id, request.from.ip().to_canonical(), false),
            None => Err("the hub is closing".into()),
        };
        // As the C++ relay: a number of no use is every picture.
        let fps = request.asked("fps").and_then(|fps| fps.parse().ok());
        let fps = fps.filter(|fps| *fps <= 60).unwrap_or(0);
        match watched {
            Ok(viewer) => Reply::Stream(Box::new(move |stream| viewer.play(stream, fps))),
            Err(why) if why.starts_with("no such") => Answer::text(404, "unknown camera").into(),
            Err(why) => Answer::json(503, &json!({ "state": "failed", "message": why }))
                .with("X-Elegoo-Camera: failed")
                .into(),
        }
    }

    /// The printer whose camera's video a request names. The name stands for
    /// the link here: only who has the link is told it (`/state`), it opens
    /// that one camera, and it ends with the link. So neither the apps'
    /// cookie is needed nor one of this hub's, which a browser would send
    /// to every other port of this computer too.
    fn streamed(&self, request: &Request) -> Option<(Arc<Board>, String)> {
        let name = request.asked("src")?;
        let token = lock(&self.settings).token.clone();
        let board = self.printers()?;
        let found = (board.cameras().into_iter())
            .filter(|(_, _, kind)| *kind == VIDEO)
            .map(|(id, _, _)| id)
            .fold(None, |found, id| {
                match pairing::same(&stream_name(&token, &id), &name) {
                    true => Some(id),
                    false => found,
                }
            })?;
        Some((board, found))
    }

    /// `/api/ws?src=`: go2rtc's way of the C++ hub, for the video of one
    /// camera (`video.rs`).
    fn video(&self, request: &Request) -> Reply {
        let Some((board, id)) = self.streamed(request) else {
            return self.wrong(request);
        };
        if foreign(request) {
            return Answer::error(403, "cross-site request refused").into();
        }
        let Some(accept) = http::socket_accept(request) else {
            return Answer::text(400, "a WebSocket is wanted here").into();
        };
        let from = request.from.ip().to_canonical();
        Reply::Stream(Box::new(move |mut stream| {
            let head = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            if std::io::Write::write_all(&mut stream, head.as_bytes()).is_ok() {
                crate::video::play(stream, move || board.watch(&id, from, true));
            }
        }))
    }

    /// `/hub/...`: for the commands of `apps/hub` on this computer.
    fn control(self: &Arc<Self>, request: &Request, what: &str, body: &[u8]) -> Answer {
        let known = match (&self.config.control, request.header("x-hub-secret")) {
            (Some(own), Some(said)) => pairing::same(own, said),
            _ => false,
        };
        let here = request.from.ip().to_canonical().is_loopback()
            && ["forwarded", "x-forwarded-for", "via", "origin"]
                .iter()
                .all(|name| request.header(name).is_none());
        if !known || !here || request.method != "POST" {
            return Answer::text(404, "not found");
        }
        let said = object(body).unwrap_or_default();
        let done = match what {
            "state" => Ok(()),
            "notify" => self.push.turn(said["on"] == true),
            "new_link" => self.new_link(said["forget"] == true, Some(request.from)),
            "remote" => match said["on"].as_bool() {
                Some(on) => self.turn_remote(Some(on)),
                None => Err("on or off?".into()),
            },
            "decide" => {
                let id = said["id"].as_str().unwrap_or_default();
                match self.decide(id, said["allow"] == true) {
                    true => Ok(()),
                    false => Err("no such phone waits".into()),
                }
            }
            _ => Err("there is no such command".into()),
        };
        match done {
            Ok(()) => Answer::json(200, &self.state()),
            Err(why) => Answer::error(400, &why),
        }
    }

    /// What is under the link, for a request whose token was right; `link`
    /// is the number the link had then.
    fn phone(&self, request: &Request, rest: &str, body: &[u8], link: u64) -> Reply {
        let get = matches!(request.method.as_str(), "GET" | "HEAD");
        if !get && foreign(request) {
            return Answer::error(403, "that came from another site").into();
        }
        match rest {
            "/" | "/index.html" if get => self.page().into(),
            "/pair" | "/pair/" if get => Answer::json(200, &self.pair()).into(),
            "/summary" | "/summary/" if get => Answer::json(200, &self.summary()).into(),
            "/state" | "/state/" if get => Answer::json(200, &self.wall()).into(),
            "/events" if get => {
                let since = request.asked("since").and_then(|since| since.parse().ok());
                Answer::json(200, &self.events(since.unwrap_or(0))).into()
            }
            "/api/instances" if get => Answer::json(200, &self.instances()).into(),
            "/bambu" | "/elegoo" if request.method == "GET" => self.camera(request),
            "/elegoo/status" if get => {
                let id = request.asked("id").unwrap_or_default();
                match self.printers() {
                    Some(board) => Answer::json(200, &board.camera_state(&id)).into(),
                    None => Answer::text(503, "the hub is closing").into(),
                }
            }
            "/known-device" if matches!(request.method.as_str(), "POST" | "DELETE") => {
                self.known_device(request, body, link).into()
            }
            "/push/device" if matches!(request.method.as_str(), "POST" | "DELETE") => {
                self.push_device(request, body, link).into()
            }
            "/push/activity" if matches!(request.method.as_str(), "POST" | "DELETE") => {
                match object(body) {
                    _ if !request.is_json() => not_json().into(),
                    said if request.method == "DELETE" => match self.linked(link) {
                        Ok(_link) => {
                            self.push.end_activity(&said.unwrap_or_default());
                            Answer::json(200, &json!({ "ok": true })).into()
                        }
                        Err(refused) => refused.into(),
                    },
                    Some(said) => match self.linked(link) {
                        Ok(_link) => {
                            let (status, answer) = self.push.activity(&said);
                            Answer::json(status, &answer).into()
                        }
                        Err(refused) => refused.into(),
                    },
                    None => Answer::error(400, "the body must be a JSON object").into(),
                }
            }
            "/push/test" if request.method == "POST" => match object(body) {
                _ if !request.is_json() => not_json().into(),
                Some(said) => {
                    let (status, answer) = self.push.test(&said);
                    Answer::json(status, &answer).into()
                }
                None => Answer::error(400, "the body must be a JSON object").into(),
            },
            _ => {
                if let Some(window) = rest.strip_prefix("/i/") {
                    return self.window(request, window, body).into();
                }
                let picture = rest.strip_prefix("/printers/");
                let picture = picture.and_then(|rest| rest.strip_suffix("/thumbnail.png"));
                if let Some(id) = picture.filter(|_| get) {
                    let found = self.printers().and_then(|b| b.picture(&percent_decode(id)));
                    return match found {
                        Some((bytes, kind)) => Answer::new(200, kind, bytes).into(),
                        None => Answer::error(404, "no picture").into(),
                    };
                }
                Answer::error(404, "no such route; see /api").into()
            }
        }
    }

    /// The cameras on one page: what the phone apps show in their Stream
    /// tab, and a browser of the link. It asks `/state` itself.
    fn page(&self) -> Answer {
        let settings = lock(&self.settings);
        let name = escaped(&settings.shown_name(&self.host));
        Answer::cameras(&include_str!("page.html").replacen("{{name}}", &name, 1))
    }

    /// A phone that wants to be told what happens, or does not any more
    /// (`AppPush::register_device`, `forget_device`).
    fn push_device(&self, request: &Request, body: &[u8], link: u64) -> Answer {
        if !request.is_json() {
            return not_json();
        }
        let said = object(body);
        let mut settings = match self.linked(link) {
            Ok(settings) => settings,
            Err(refused) => return refused,
        };
        if request.method == "DELETE" {
            let (key, kept) = self.push.unregister(&said.unwrap_or_default());
            // It leaves: nor does it come back by itself.
            let known = key.is_some_and(|key| settings.known.forget(&key));
            if kept.is_err() || known && settings.save().is_err() {
                return Answer::error(500, "the hub could not write its settings");
            }
            return Answer::json(200, &json!({ "ok": true }));
        }
        let Some(said) = said else {
            return Answer::error(400, "the body must be a JSON object");
        };
        let (status, answer, registered) = self.push.register(&said);
        if let Some(registered) = registered {
            // The same key brings the phone back after a new link.
            if let Some(before) = registered.before {
                settings.known.forget(&before);
            }
            if remember(&mut settings, &registered.key, Some(&registered.label)).is_err() {
                return Answer::error(500, "the hub could not write its settings");
            }
        }
        Answer::json(status, &answer)
    }

    /// The key a phone comes back with (section 4.5 of the document).
    fn known_device(&self, request: &Request, body: &[u8], link: u64) -> Answer {
        if !request.is_json() {
            return not_json();
        }
        let Some(said) = object(body) else {
            return Answer::error(400, "bad_json");
        };
        let key = said["key"]
            .as_str()
            .unwrap_or_default()
            .trim_end_matches('=');
        if !crate::known::is_key(key) {
            return Answer::error(400, "bad_key");
        }
        let mut settings = match self.linked(link) {
            Ok(settings) => settings,
            Err(refused) => return refused,
        };
        if request.method == "DELETE" {
            if settings.known.forget(key) && settings.save().is_err() {
                return Answer::error(500, "the hub could not write its settings");
            }
            return Answer::json(200, &json!({ "ok": true }));
        }
        let Ok(label) = remember(&mut settings, key, said["label"].as_str()) else {
            return Answer::error(500, "the hub could not write its settings");
        };
        Answer::json(200, &json!({ "ok": true, "known": true, "label": label }))
    }

    /// The routes without a link: who the hub is, and asking to be paired
    /// (`handle_discover`).
    fn discover(&self, request: &Request, rest: &str, body: &[u8]) -> Answer {
        let say = |status: u16, error: &str| Answer::json(status, &json!({ "error": error }));
        let (hubid, pairing_on, reconnect) = {
            let settings = lock(&self.settings);
            if rest == "id" {
                if request.method != "GET" {
                    return say(405, "method_not_allowed");
                }
                return Answer::json(
                    200,
                    &json!({
                        "service": "edgeslicer-hub",
                        "proto": 1,
                        "hubid": settings.hubid,
                        "hub_instance": settings.instance,
                        "name": settings.shown_name(&self.host),
                        "version": self.config.version,
                        "pairing": settings.lan_pairing,
                        "reconnect": settings.lan_pairing && settings.reconnect_known,
                    }),
                );
            }
            (
                settings.hubid.clone(),
                settings.lan_pairing,
                settings.reconnect_known,
            )
        };
        // Only a device on this network: whatever comes through this
        // computer (a tunnel, a proxy) could be anybody.
        let ip = request.from.ip().to_canonical();
        let through = [
            "forwarded",
            "x-forwarded-for",
            "tailscale-user-login",
            "via",
        ];
        if !pairing::is_private(ip) || through.iter().any(|name| request.header(name).is_some()) {
            return say(403, "not_lan");
        }
        if !pairing_on {
            return say(403, "pairing_off");
        }
        if request.method != "POST" {
            return say(405, "method_not_allowed");
        }
        if foreign(request) {
            return say(403, "cross_site");
        }
        if !request.is_json() {
            return say(415, "content_type");
        }
        let Some(said) = object(body) else {
            return say(400, "bad_json");
        };
        let text = |key: &str| said[key].as_str().unwrap_or_default();
        let (id, secret, now) = (text("id"), text("secret"), now());
        match rest {
            "pair/challenge" if !reconnect => say(403, "reconnect_off"),
            "pair/challenge" => match lock(&self.challenges).issue(ip, now) {
                Some((nonce, hub_key)) => Answer::json(
                    200,
                    &json!({ "nonce": nonce, "hub_key": hub_key, "expires_in": CHALLENGE_MS / 1000 }),
                ),
                None => say(503, "no_challenge"),
            },
            "pair" if !pairing::is_secret(secret) => say(400, "bad_secret"),
            "pair" => {
                let part = |key: &str| said["known"][key].as_str().unwrap_or_default();
                let key = part("key");
                // The question is spent even when the answer is not taken.
                let proved = !key.is_empty()
                    && lock(&self.challenges).answered(
                        part("nonce"),
                        key,
                        part("proof"),
                        secret,
                        &hubid,
                        now,
                    );
                // Held until the request stands: a phone forgotten meanwhile
                // must not come back by it.
                let mut settings = lock(&self.settings);
                let reconnect = settings.reconnect_known;
                let known = (settings.known.find(key))
                    .filter(|_| proved && reconnect)
                    .map(|known| known.label.clone());
                let device = known.as_deref().unwrap_or(text("device"));
                let made = lock(&self.requests).create(ip, device, secret, known.is_some(), now);
                let later = |status: u16, error: &str, wait: i64| {
                    let seconds = (wait + 999) / 1000;
                    Answer::json(status, &json!({ "error": error, "retry_after": seconds }))
                        .with(format!("Retry-After: {seconds}"))
                };
                match made {
                    Created::Busy(wait) => later(409, "busy", wait),
                    Created::TooMany(wait) => later(429, "rate_limited", wait),
                    Created::Failed => say(503, "no_challenge"),
                    Created::Yes { id, code } => {
                        if known.is_some() {
                            settings.known.touch(key, now);
                            let _ = settings.save();
                        }
                        Answer::json(
                            202,
                            &json!({ "id": id, "code": code, "expires_in": 120, "poll_after": 2, "auto": known.is_some() }),
                        )
                    }
                }
            }
            "pair/status" => {
                // The link it was let in for, and no newer one.
                let (found, token, link) = {
                    let settings = lock(&self.settings);
                    let found = lock(&self.requests).poll(id, secret, now);
                    (found, settings.token.clone(), settings.token_version)
                };
                match found {
                    None => say(404, "unknown"),
                    Some((State::Pending, left)) => Answer::json(
                        200,
                        &json!({ "state": "pending", "expires_in": (left + 999) / 1000, "poll_after": 2 }),
                    ),
                    Some((State::Approved, _)) => {
                        let pair = self.pair();
                        if pair["token_version"] != link {
                            return say(404, "unknown");
                        }
                        // At the address it asked at, which it can reach.
                        let url = match request.header("host").filter(|host| is_plain(host)) {
                            Some(host) => format!("http://{host}/r/{token}/"),
                            None => pair["urls"]["lan"].as_str().unwrap_or_default().to_owned(),
                        };
                        Answer::json(
                            200,
                            &json!({ "state": "approved", "token": token, "url": url, "pair": pair }),
                        )
                    }
                    Some((State::Denied, _)) => Answer::json(200, &json!({ "state": "denied" })),
                    Some((State::Expired, _)) => Answer::json(200, &json!({ "state": "expired" })),
                }
            }
            "pair/cancel" => {
                if lock(&self.requests).cancel(id, secret, now) {
                    Answer::json(200, &json!({ "state": "cancelled" }))
                } else {
                    say(404, "unknown")
                }
            }
            _ => say(404, "unknown"),
        }
    }

    fn answer(self: &Arc<Self>, request: &Request, body: &[u8]) -> Reply {
        // What was sent on to this computer is let in as the person's own
        // Tailscale lets it, and is then the phone's, not this computer's.
        let theirs = match self.remote.enter(request) {
            Entry::Own => None,
            Entry::Theirs(from) => Some(request.of(from)),
            Entry::Refused(why) => return Answer::text(403, why).into(),
        };
        // Neither who the hub is nor its commands are for outside.
        let is_inner = |part: &str| request.path.starts_with(part);
        if theirs.is_some() && (is_inner("/discover/") || is_inner("/hub/")) {
            return Answer::text(403, "only at home").into();
        }
        if let Some(rest) = request.path.strip_prefix("/discover/v1/") {
            // No link is asked for here, so a page elsewhere must not get
            // here under a name of its own (DNS rebinding).
            if !request
                .header("host")
                .is_some_and(|host| self.is_mine(host))
            {
                return Answer::error(421, "wrong_host").into();
            }
            return self.discover(request, rest, body).into();
        }
        if let Some(what) = request.path.strip_prefix("/hub/") {
            return self.control(request, what, body).into();
        }
        let request = theirs.as_ref().unwrap_or(request);
        let get = matches!(request.method.as_str(), "GET" | "HEAD");
        if get && request.path == SOCKET {
            return self.video(request);
        }
        if get && request.path == "/stream.html" {
            // The same for everyone: what it plays is named in its address
            // and asked for by `/api/ws`.
            return Answer::player(PLAYER, request.header("host").unwrap_or_default()).into();
        }
        let Some(link) = request.path.strip_prefix("/r/") else {
            return Answer::text(404, "not found").into();
        };
        let (token, rest) = match link.find('/') {
            Some(at) => link.split_at(at),
            None => (link, ""),
        };
        let (right, old, number) = {
            let settings = lock(&self.settings);
            let old = settings
                .old_tokens
                .iter()
                .fold(false, |old, one| old | pairing::same(one, token));
            (
                pairing::same(&settings.token, token),
                old,
                settings.token_version,
            )
        };
        if right && rest.is_empty() {
            return Answer::text(302, "")
                .with(format!("Location: /r/{}/", percent_encode(token)))
                .into();
        }
        if right {
            return self.phone(request, rest, body, number);
        }
        if old {
            return Answer::page(404, &replaced()).into();
        }
        self.wrong(request)
    }

    /// What a request without the link, or without a name it gave, gets.
    fn wrong(&self, request: &Request) -> Reply {
        // Only a wrong one is counted and refused: whoever shares a phone's
        // address, or a page open on it, must not shut the phone out.
        let ip = request.from.ip().to_canonical();
        let mut wrong = lock(&self.wrong);
        if let Some(seconds) = wrong.waits(ip, now()) {
            return Answer::text(429, "too many wrong links; wait a minute")
                .with(format!("Retry-After: {seconds}"))
                .into();
        }
        wrong.count(ip, now());
        Answer::text(404, "not found").into()
    }

    /// Whether a `Host` header names this computer: by an address, or by a
    /// name only a home network gives.
    fn is_mine(&self, host: &str) -> bool {
        let name = host.rsplit_once(':').map_or(host, |(name, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                name
            } else {
                host
            }
        });
        let name = name
            .trim_matches(['[', ']'])
            .trim_end_matches('.')
            .to_lowercase();
        let ends = [
            ".local",
            ".lan",
            ".home",
            ".home.arpa",
            ".internal",
            ".localdomain",
        ];
        !name.is_empty()
            && (name.parse::<std::net::IpAddr>().is_ok()
                || !name.contains('.')
                || ends.iter().any(|end| name.ends_with(end)))
    }
}

/// Where the apps open a camera's video, and the page an iPhone's printer
/// screen plays it with.
const SOCKET: &str = "/api/ws";
const PLAYER: &str = include_str!("stream.html");

/// What a camera's video is called for one link: nothing to be guessed, and
/// nothing that tells the printer or the link.
fn stream_name(token: &str, id: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, token.as_bytes());
    let tag = hmac::sign(&key, format!("camera {id}").as_bytes());
    format!("cam_{}", crate::settings::hex(&tag.as_ref()[..16]))
}

/// A `Host` that can be put in a link as it is.
fn is_plain(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && (host.bytes()).all(|b| b.is_ascii_alphanumeric() || b".-_:[]".contains(&b))
}

/// Whether a request that changes something was sent by a page of another
/// site: a browser says so, an app sends neither header.
fn foreign(request: &Request) -> bool {
    if (request.header("sec-fetch-site"))
        .is_some_and(|site| !matches!(site, "same-origin" | "none"))
    {
        return true;
    }
    match (request.header("origin"), request.header("host")) {
        (None, _) => false,
        (Some(origin), Some(host)) => {
            let there = origin.split_once("://").map_or("", |(_, there)| there);
            !there.eq_ignore_ascii_case(host)
        }
        (Some(_), None) => true,
    }
}

/// Keeps the key a phone comes back with; its name as it is kept.
fn remember(settings: &mut Settings, key: &str, label: Option<&str>) -> Result<String, String> {
    let now = now();
    let before = settings.known.find(key).cloned();
    let label = settings.known.remember(key, label, now);
    // Every start of the app says it again: only what is new, or a day old,
    // is written.
    let same = before.is_some_and(|b| b.label == label && now - b.seen < 24 * 60 * 60 * 1000);
    if !same {
        settings.save()?;
    }
    Ok(label)
}

fn object(body: &[u8]) -> Option<Value> {
    serde_json::from_slice(body).ok().filter(Value::is_object)
}

fn not_json() -> Answer {
    Answer::error(415, "Content-Type must be application/json")
}

fn escaped(text: &str) -> String {
    (text.replace('&', "&amp;").replace('<', "&lt;")).replace('>', "&gt;")
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width,initial-scale=1,viewport-fit=cover\"><meta name=\"robots\" \
         content=\"noindex\"><meta name=\"color-scheme\" content=\"dark light\"><title>{title}</title>\
         <style>body{{margin:0;background:#101318;color:#d6dbe3;font:15px/1.5 system-ui,sans-serif}}\
         main{{max-width:26em;margin:0 auto;padding:12vh 22px 22px}}h1{{font-size:20px;color:#fff}}\
         .note{{color:#8b93a1;font-size:13px}}</style></head><body><main><h1>{title}</h1>{body}</main>\
         </body></html>"
    )
}

/// What an old link shows (`REPLACED_LINK_PAGE`; the apps know it by its
/// title). It names neither the new link nor this computer.
fn replaced() -> String {
    page(
        "This link was replaced",
        "<p>A new phone link was made on the computer, so this one no longer works.</p>\
         <p>Open \"Mobile Hub\" in EdgeSlicer on the computer and scan the new code.</p>\
         <p class=\"note\">Anything saved from the old link, a bookmark or a home-screen icon, has \
         to be made again from the new one.</p>",
    )
}

/// The door's way to the hub. It holds none of it: a hub dropped is gone,
/// whatever a connection still does.
struct Route(Weak<Inner>);

impl Serve for Route {
    fn body_limit(&self, request: &Request) -> usize {
        match &request.path {
            path if path.ends_with("/push/device") => push::BODY,
            // The names of many objects, from a phone that has the link.
            path if path.ends_with("/control") && self.knows(request) => skip::FORM,
            _ => SMALL,
        }
    }

    fn knows(&self, request: &Request) -> bool {
        (self.0.upgrade()).is_some_and(|inner| inner.knows(request))
    }

    fn is_sent_on(&self, request: &Request) -> bool {
        Remote::is_sent_on(request)
    }

    fn answer(&self, request: &Request, body: &[u8]) -> Reply {
        match self.0.upgrade() {
            Some(inner) => inner.answer(request, body),
            None => Answer::text(503, "the hub is closing").into(),
        }
    }
}

#[cfg(test)]
#[path = "hub_tests.rs"]
pub(crate) mod tests;
