//! A phone's player at a printer whose camera sends H.264, over 127.0.0.1.

use std::{
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use edge_devices::{
    desk::{Desk, Found},
    device::{Caps, Command, Device, Reading},
};
use tungstenite::client::IntoClientRequest;

use super::*;
use crate::{
    hub::tests::Up,
    mp4::tests::{PPS, SPS, boxes, bytes},
    printers::{Listed, Printers},
};

fn encoded(data: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in data.chunks(3) {
        let all =
            part.iter().fold(0u32, |all, b| all << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        for at in 0..4 {
            out.push(match at <= part.len() {
                true => LETTERS[(all >> (18 - 6 * at) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

/// The `seq`th picture: every fifth, from the first, needs no other.
fn unit(seq: u64) -> Value {
    let key = seq % 5 == 1;
    let mut data = Vec::new();
    if key {
        for set in [SPS, PPS] {
            data.extend([0, 0, 0, 1]);
            data.extend(bytes(set));
        }
    }
    data.extend([0, 0, 0, 1, if key { 0x65 } else { 0x41 }, seq as u8, 0x80]);
    json!({ "seq": seq, "key": key, "time": seq * 40_000, "codec": "avc1.640028", "h264": encoded(&data) })
}

/// What was asked of the cameras.
#[derive(Default)]
struct Asked {
    starts: AtomicUsize,
    stops: AtomicUsize,
    seq: AtomicU64,
}

struct Filming(Arc<Asked>);

impl Device for Filming {
    fn caps(&self) -> Result<Caps, String> {
        Ok(Caps {
            family: "bambu",
            camera_frames: true,
            ..Caps::default()
        })
    }

    fn read(&self, _: &Caps) -> Result<Reading, String> {
        Ok(Reading::default())
    }

    fn command(&self, _: &Caps, _: &Command) -> Result<(), String> {
        Err("no".into())
    }

    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        match action {
            "start" => {
                assert_eq!(args["h264"], true);
                self.0.starts.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "kind": "h264", "pace": 10 }))
            }
            "stop" => {
                self.0.stops.fetch_add(1, Ordering::SeqCst);
                Ok(json!({}))
            }
            _ => {
                let seq = self.0.seq.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(json!({ "seq": null, "picture": null, "units": [unit(seq)], "waiting": null }))
            }
        }
    }
}

struct Printing(Vec<(&'static str, &'static str, Arc<Asked>)>);

impl Printers for Printing {
    fn list(&self) -> Vec<Listed> {
        (self.0.iter())
            .map(|(id, model, _)| Listed {
                id: (*id).into(),
                name: (*id).into(),
                model: (*model).into(),
                kind: "bambu",
                ip: String::new(),
                at: String::new(),
                serial: String::new(),
            })
            .collect()
    }

    fn found(&self, _: &Desk, id: &str) -> Result<Option<Found>, String> {
        let (_, _, asked) =
            (self.0.iter().find(|(own, ..)| *own == id)).ok_or("no such printer")?;
        Ok(Some(Found {
            device: Box::new(Filming(asked.clone())),
            key: id.into(),
            name: id.into(),
        }))
    }
}

/// A hub with these printers, once it knows them, and its `/state` hosts.
fn up(printers: &[(&'static str, &'static str, Arc<Asked>)]) -> (Up, Vec<Value>) {
    let up = Up::with(Printing(printers.to_vec()), None);
    for _ in 0..200 {
        let hosts = up.get("/state").1["hosts"].as_array().unwrap().clone();
        if hosts.len() == printers.len() {
            return (up, hosts);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the printers never came");
}

type Phone = WebSocket<TcpStream>;

/// As the apps open it (`MSEStream.swift`, `WsFmp4Session.kt`).
fn dial(up: &Up, name: &str, extra: &[(&'static str, &str)]) -> Result<Phone, u16> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut request = format!("ws://127.0.0.1:{}/api/ws?src={name}", up.port)
        .into_client_request()
        .unwrap();
    for (header, value) in extra {
        request
            .headers_mut()
            .insert(*header, value.parse().unwrap());
    }
    match tungstenite::client(request, stream) {
        Ok((phone, _)) => Ok(phone),
        Err(tungstenite::HandshakeError::Failure(Error::Http(answer))) => {
            Err(answer.status().as_u16())
        }
        Err(error) => panic!("{error}"),
    }
}

fn open(up: &Up, name: &str) -> Phone {
    let mut phone = dial(up, name, &[]).unwrap();
    let hello = r#"{"type":"mse","value":"avc1.640029,avc1.42E01E"}"#;
    phone.send(Message::text(hello)).unwrap();
    phone
}

fn told(phone: &mut Phone) -> Value {
    match phone.read().unwrap() {
        Message::Text(text) => serde_json::from_str(&text).unwrap(),
        other => panic!("{other:?}"),
    }
}

fn data(phone: &mut Phone) -> Vec<u8> {
    match phone.read().unwrap() {
        Message::Binary(data) => data.to_vec(),
        other => panic!("{other:?}"),
    }
}

/// Of a fragment: when it is shown, for how long, whether it needs no
/// other, and the last bytes of its picture.
fn shown(fragment: &[u8]) -> (u64, u32, bool, u8) {
    let all = boxes(fragment, "");
    let of = |name: &str| all.iter().find(|(path, _)| path == name).unwrap().1.clone();
    let (head, time, picture) = (of("moof/traf/tfhd"), of("moof/traf/tfdt"), of("mdat"));
    (
        u64::from_be_bytes(time[4..12].try_into().unwrap()),
        u32::from_be_bytes(head[8..12].try_into().unwrap()),
        head[17] & 1 == 0,
        picture[picture.len() - 2],
    )
}

fn wait_for(what: &str, is_so: impl Fn() -> bool) {
    let since = Instant::now();
    while !is_so() {
        assert!(since.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_phone_plays_the_h264_of_a_camera_as_from_go2rtc() {
    let asked = Arc::new(Asked::default());
    let (up, hosts) = up(&[("bambu-1", "X1 Carbon", asked.clone())]);
    assert_eq!(hosts[0]["rkind"], "go2rtc");
    let name = hosts[0]["rname"].as_str().unwrap();
    // Nothing of the link or the printer is in it.
    assert!(name.starts_with("cam_") && name.len() == 36, "{name}");
    assert!(!name.contains(&up.token) && !name.contains("bambu-1"));

    let mut phones: Vec<Phone> = (0..3).map(|_| open(&up, name)).collect();
    for phone in &mut phones {
        let kind = "video/mp4; codecs=\"avc1.640028\"";
        assert_eq!(told(phone), json!({ "type": "mse", "value": kind }));
        let start = boxes(&data(phone), "");
        assert_eq!((start[0].0.as_str(), start[1].0.as_str()), ("ftyp", "moov"));
        let first = shown(&data(phone));
        assert!(
            first.2 && first.0 == 0,
            "it begins at a key picture: {first:?}"
        );
        // One after another, without a gap in time or in the pictures.
        let (mut end, mut last) = (u64::from(first.1), first.3);
        for _ in 0..12 {
            let next = shown(&data(phone));
            assert_eq!((next.0, next.3), (end, last.wrapping_add(1)));
            assert_eq!(next.2, next.3 % 5 == 1);
            end += u64::from(next.1);
            last = next.3;
        }
    }
    assert_eq!(asked.starts.load(Ordering::SeqCst), 1, "one camera for all");
    assert_eq!(asked.stops.load(Ordering::SeqCst), 0);
    drop(phones);
    wait_for("the printer is let go", || {
        asked.stops.load(Ordering::SeqCst) == 1
    });
}

#[test]
fn the_door_to_a_camera_is_shut_without_its_name() {
    let asked = Arc::new(Asked::default());
    let (up, hosts) = up(&[
        ("bambu-1", "H2D", asked.clone()),
        ("bambu-2", "P1S", Arc::default()),
    ]);
    let name = hosts[0]["rname"].as_str().unwrap().to_owned();
    // One that sends pictures keeps its way.
    assert_eq!(
        (&hosts[1]["rkind"], &hosts[1]["rname"]),
        (&json!("p1"), &json!(""))
    );
    let cookie = format!("rt={}", up.token);
    for wrong in ["", "bambu-1", "cam_00000000000000000000000000000000"] {
        // Not even with the link's cookie: the name is what opens it.
        assert_eq!(
            dial(&up, wrong, &[("cookie", &cookie)]).err(),
            Some(404),
            "{wrong}"
        );
    }
    // A page of another site, even with the name.
    assert_eq!(
        dial(&up, &name, &[("origin", "http://elsewhere.example")]).err(),
        Some(403)
    );
    // No WebSocket.
    assert_eq!(up.ask("GET", &format!("/api/ws?src={name}"), "", "").0, 400);
    // The other way to the same camera.
    assert_eq!(up.get("/bambu?id=bambu-1").0, 503);
    // Guesses are slowed down; who has the name is not.
    let guess = || dial(&up, "cam_1", &[]).err();
    assert!((0..40).any(|_| guess() == Some(429)));
    drop(dial(&up, &name, &[]).unwrap());
    // It ends with the link.
    up.hub.new_link(false).unwrap();
    assert!(matches!(dial(&up, &name, &[]).err(), Some(404 | 429)));
    assert_eq!(
        asked.starts.load(Ordering::SeqCst),
        0,
        "no camera was started for any of it"
    );
}

#[test]
fn a_player_that_cannot_play_it_is_told_so() {
    let asked = Arc::new(Asked::default());
    let (up, hosts) = up(&[("bambu-1", "P2S", asked.clone())]);
    let name = hosts[0]["rname"].as_str().unwrap();
    for hello in [
        r#"{"type":"mse","value":"hvc1.1.6.L153.B0"}"#,
        r#"{"type":"webrtc/offer","value":"v=0"}"#,
        "nonsense",
    ] {
        let mut phone = dial(&up, name, &[]).unwrap();
        phone.send(Message::text(hello)).unwrap();
        assert_eq!(told(&mut phone)["type"], "error", "{hello}");
        assert!(matches!(phone.read(), Ok(Message::Close(_))));
    }
    // One that says too much is cut off.
    let mut phone = dial(&up, name, &[]).unwrap();
    let _ = phone.send(Message::text("a".repeat(HELLO * 4)));
    assert!(!matches!(
        phone.read(),
        Ok(Message::Text(_) | Message::Binary(_))
    ));
    assert_eq!(asked.starts.load(Ordering::SeqCst), 0);
}

#[test]
fn one_bambu_camera_at_a_time_and_the_next_when_it_is_left() {
    let (one, two) = (Arc::new(Asked::default()), Arc::new(Asked::default()));
    let (up, hosts) = up(&[
        ("bambu-1", "X1", one.clone()),
        ("bambu-2", "H2S", two.clone()),
    ]);
    let name = |at: usize| hosts[at]["rname"].as_str().unwrap();
    assert_ne!(name(0), name(1));
    let mut first = open(&up, name(0));
    assert_eq!(told(&mut first)["type"], "mse");
    let mut second = open(&up, name(1));
    let said = told(&mut second);
    assert_eq!(said["type"], "error");
    assert!(
        said["value"]
            .as_str()
            .unwrap()
            .contains("one can be at a time"),
        "{said}"
    );
    // The first plays on, and once it is left the other is let in, after
    // the first printer was let go.
    data(&mut first);
    data(&mut first);
    assert_eq!(two.starts.load(Ordering::SeqCst), 0);
    drop(first);
    wait_for("the other plays", || {
        let mut phone = open(&up, name(1));
        told(&mut phone)["type"] == "mse"
    });
    assert_eq!(one.stops.load(Ordering::SeqCst), 1);
}

#[test]
fn what_is_kept_of_a_camera_is_bounded() {
    let mut video = Video::default();
    assert!(!video.take(&unit(2)), "nothing before a key picture");
    for seq in 1..=1000 {
        assert!(video.take(&unit(seq)));
        assert!(video.shots.len() <= 10, "two rounds");
    }
    // A player that has only come, one that is up to date, one that is a
    // little behind, and one that is far behind.
    assert_eq!(video.next(0).unwrap().seq, 996);
    assert!(video.next(1000).is_none());
    assert_eq!(video.next(993).unwrap().seq, 994);
    assert_eq!(video.next(500).unwrap().seq, 996);
    // A camera that sends no key picture any more.
    let before = video.seq;
    let taken = (1..3000).filter(|n| video.take(&unit(n * 5 + 2))).count();
    assert!(taken <= MOST_SHOTS && video.seq - before == taken as u64);
    assert!(video.next(0).is_none());
    // One picture larger than any is let to be.
    let sets = [SPS, PPS].map(|set| [vec![0, 0, 1], bytes(set)].concat());
    let slice = [vec![0, 0, 1, 0x65], vec![7; MOST_SHOT]].concat();
    let data = [sets.concat(), slice].concat();
    let large = json!({ "seq": 1, "key": true, "time": 0, "h264": encoded(&data) });
    assert!(!video.take(&large));
    assert_eq!(video.bytes, 0);
}

#[test]
fn the_player_page_holds_nothing_and_needs_no_link() {
    let (up, _) = up(&[]);
    let (status, head, body) = up.ask("GET", "/stream.html?src=cam_1&mode=mse", "", "");
    assert_eq!(status, 200);
    assert!(head.contains("Content-Security-Policy: default-src 'none'"));
    // Sockets to this hub alone, by the name it was asked for by.
    assert!(head.contains("connect-src 'self' ws://127.0.0.1"), "{head}");
    assert!(!head.contains(" ws: ") && !head.contains(" wss:;"));
    let odd = crate::http::Answer::player("", "a; script-src *");
    assert!(odd.headers[0].contains("connect-src 'self'; "));
    assert!(!head.to_lowercase().contains("set-cookie"));
    assert!(
        !body.contains("http://") && !body.contains("https://"),
        "it loads nothing"
    );
    assert_eq!(up.ask("POST", "/stream.html", "", "").0, 404);
}

/// The names the phone apps go by in their Stream tab (`PageScript.swift`,
/// and `PageScript.kt` beside it).
#[test]
fn the_page_with_the_cameras_is_the_apps_stream_tab() {
    let (up, _) = up(&[]);
    let (status, head, body) = up.ask("GET", &format!("/r/{}/", up.token), "", "");
    assert_eq!(status, 200);
    assert!(head.contains("frame-ancestors 'none'") && head.contains("no-referrer"));
    assert!(!head.to_lowercase().contains("set-cookie"));
    for name in [
        "id=\"tabs\"",
        "class=\"tab\" type=\"button\" data-view=\"streams\"",
        "data-view=\"prepare\"",
        "id=\"topbar\"",
        "class=\"tbrow\"",
        "id=\"chips\"",
        "className = 'chip'",
        "window.__edgeActive = ",
        "'snorca_remote_view'",
    ] {
        assert!(body.contains(name), "{name}");
    }
    // The link is not written into it, and nothing comes from elsewhere.
    assert!(!body.contains(&up.token) && !body.contains("{{name}}"));
    assert!(!body.contains("http://") && !body.contains("https://"));
    // A name from outside is text, never markup.
    assert!(!body.contains("innerHTML"));
}

/// A masked frame without anything in it: `first` says of which kind.
fn empty(first: u8) -> [u8; 6] {
    [first, 0x80, 1, 2, 3, 4]
}

#[test]
fn a_message_that_never_ends_is_not_waited_for() {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut phone = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let wire = |left, time| Wire {
        stream: listener.accept().unwrap().0,
        left,
        until: Some(Instant::now() + time),
    };
    // A little of it now and then.
    let slow = wire(HEARD, Duration::from_millis(500));
    let sends = std::thread::spawn(move || {
        phone.write_all(&empty(0x01)).unwrap();
        while phone.write_all(&empty(0x00)).is_ok() {
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let since = Instant::now();
    let mut player = Player(WebSocket::from_raw_socket(slow, Role::Server, None));
    assert!(player.hello().is_err());
    assert!(since.elapsed() < Duration::from_secs(5));
    drop(player);
    sends.join().unwrap();
}

#[test]
fn a_player_that_says_too_much_is_let_go() {
    let asked = Arc::new(Asked::default());
    let (up, hosts) = up(&[("b", "X1", asked.clone())]);
    let name = hosts[0]["rname"].as_str().unwrap();
    let flood: Vec<u8> = (0..5000).flat_map(|_| empty(0x00)).collect();
    // Before it said its codecs: no camera is begun for it.
    let phone = dial(&up, name, &[]).unwrap();
    let mut wire = phone.get_ref().try_clone().unwrap();
    wire.write_all(&empty(0x01)).unwrap();
    let _ = wire.write_all(&flood);
    let since = Instant::now();
    while matches!(wire.read(&mut [0; 64]), Ok(1..)) {}
    assert!(since.elapsed() < Duration::from_secs(5));
    assert_eq!(asked.starts.load(Ordering::SeqCst), 0);
    // And while it is played to.
    let mut phone = open(&up, name);
    assert_eq!(told(&mut phone)["type"], "mse");
    let mut wire = phone.get_ref().try_clone().unwrap();
    wire.write_all(&empty(0x01)).unwrap();
    let _ = wire.write_all(&flood);
    let mut taken = vec![0; 65536];
    while matches!(wire.read(&mut taken), Ok(1..)) {}
    wait_for("the camera is let go", || {
        asked.stops.load(Ordering::SeqCst) == 1
    });
}

/// Printers whose cameras begin, and break over the first picture.
struct Breaks(Arc<Asked>);

impl Device for Breaks {
    fn caps(&self) -> Result<Caps, String> {
        Filming(self.0.clone()).caps()
    }
    fn read(&self, caps: &Caps) -> Result<Reading, String> {
        Filming(self.0.clone()).read(caps)
    }
    fn command(&self, _: &Caps, _: &Command) -> Result<(), String> {
        Err("no".into())
    }
    fn camera(&self, action: &str, args: &Value) -> Result<Value, String> {
        match action {
            "frame" => panic!("a test's camera breaks"),
            _ => Filming(self.0.clone()).camera(action, args),
        }
    }
}

struct Broken(Arc<Asked>);

impl Printers for Broken {
    fn list(&self) -> Vec<Listed> {
        Printing(vec![
            ("b", "X1", self.0.clone()),
            ("c", "X1", self.0.clone()),
        ])
        .list()
    }
    fn found(&self, _: &Desk, id: &str) -> Result<Option<Found>, String> {
        Ok(Some(Found {
            device: Box::new(Breaks(self.0.clone())),
            key: id.into(),
            name: id.into(),
        }))
    }
}

#[test]
fn a_camera_that_breaks_keeps_no_other_from_being_shown() {
    let asked = Arc::new(Asked::default());
    let up = Up::with(Broken(asked.clone()), None);
    let names = || -> Vec<String> {
        let state = up.get("/state").1;
        let hosts = state["hosts"].as_array().unwrap().iter();
        hosts
            .filter_map(|host| host["rname"].as_str().map(str::to_owned))
            .collect()
    };
    wait_for("both are known", || names().len() == 2);
    let names = names();
    for (round, name) in [&names[0], &names[0], &names[1]].into_iter().enumerate() {
        let said = told(&mut open(&up, name));
        assert_eq!(
            said,
            json!({ "type": "error", "value": "The camera broke off." })
        );
        assert_eq!(asked.starts.load(Ordering::SeqCst), round + 1);
        // The printer is told that nobody looks any more.
        assert_eq!(asked.stops.load(Ordering::SeqCst), round + 1);
    }
}
