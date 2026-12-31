//! The hub asked as a phone asks it: over HTTP on 127.0.0.1, and, where a
//! device on the network is meant, by a request that says it came from one.
//! What is expected is what the apps' own stand-in answers
//! (EdgeSlicerApp tools/mock_hub.py) and the C++ hub's source.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
};

use super::*;
use crate::{
    http,
    known::tests::Phone,
    printers::tests::{Mocks, listed},
};
use edge_devices::hosts::mock;

pub(crate) const SECRET: &str = crate::known::tests::SECRET;
/// A phone at home (an address for documents would be refused as foreign).
const PHONE: &str = "192.168.77.9";

pub(crate) struct Up {
    pub hub: Hub,
    pub port: u16,
    pub token: String,
    _folder: tempfile::TempDir,
}

pub(crate) fn config(folder: &std::path::Path) -> Config {
    Config {
        folder: folder.to_owned(),
        version: "9.8.7".into(),
        ports: Ports::Any,
        reach: Reach::Here,
        announce: false,
        printers: Arc::new(Mocks(Vec::new())),
        control: None,
        tailscale: None,
        push: None,
    }
}

impl Up {
    pub(crate) fn new() -> Self {
        Self::with(Mocks(Vec::new()), None)
    }

    pub(crate) fn with(printers: impl Printers, control: Option<String>) -> Self {
        Self::of(|config| {
            config.printers = Arc::new(printers);
            config.control = control;
        })
    }

    pub(crate) fn of(change: impl FnOnce(&mut Config)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut config = config(folder.path());
        change(&mut config);
        let hub = Hub::open(config).unwrap();
        hub.turn(true).unwrap();
        let port = hub.0.port().unwrap();
        let token = lock(&hub.0.settings).token.clone();
        Self {
            hub,
            port,
            token,
            _folder: folder,
        }
    }

    /// Status, head and body of the answer.
    pub(crate) fn ask(
        &self,
        method: &str,
        path: &str,
        headers: &str,
        body: &str,
    ) -> (u16, String, String) {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        let length = body.len();
        let port = self.port;
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {length}\r\n{headers}\r\n{body}"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head.to_owned(), body.to_owned())
    }

    pub(crate) fn get(&self, rest: &str) -> (u16, Value) {
        let (status, _, body) = self.ask("GET", &format!("/r/{}{rest}", self.token), "", "");
        (status, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    /// A pairing request of a device on the network.
    fn discover(&self, route: &str, from: &str, extra: &str, body: &Value) -> (u16, Value) {
        let head = format!(
            "POST /discover/v1/{route} HTTP/1.1\r\nHost: 192.168.77.1:4000\r\nContent-Type: application/json{extra}"
        );
        let request = http::request(&head, from);
        let Reply::Answer(answer) = self.hub.0.answer(&request, body.to_string().as_bytes()) else {
            panic!("no answer");
        };
        (answer.status, serde_json::from_slice(&answer.body).unwrap())
    }
}

#[test]
fn a_hub_is_closed_until_it_is_turned_on() {
    let folder = tempfile::tempdir().unwrap();
    let hub = Hub::open(config(folder.path())).unwrap();
    let state = hub.state();
    assert_eq!(
        (&state["on"], &state["open"]),
        (&json!(false), &json!(false))
    );
    assert_eq!((hub.link(), hub.0.port()), (None, None));
    hub.turn(true).unwrap();
    let port = hub.0.port().unwrap();
    assert!(
        hub.link()
            .unwrap()
            .starts_with(&format!("http://127.0.0.1:{port}/r/"))
    );
    drop(hub);
    // Left on, it is on again.
    let hub = Hub::open(config(folder.path())).unwrap();
    assert_eq!(hub.state()["open"], true);
    let port = hub.0.port().unwrap();
    hub.turn(false).unwrap();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    assert!(!lock(&Hub::open(config(folder.path())).unwrap().0.settings).phone);
}

#[test]
fn only_the_link_lets_anybody_in() {
    let up = Up::new();
    let wrong = format!("/r/{}/pair", "a".repeat(up.token.len()));
    for path in [
        "/",
        "/pair",
        "/summary",
        "/state",
        "/events",
        "/hub/info",
        "/hub/state",
        "/api/ws",
        "/api/instances",
        "/settings.json",
        "/r",
        "/r/",
        "/r//pair",
        "/r/x/pair",
        "/r/%2e%2e/settings.json",
        wrong.as_str(),
    ] {
        let (status, head, body) = up.ask("GET", path, "", "");
        assert_eq!((status, body.as_str()), (404, "not found"), "{path}");
        assert!(!head.contains(&up.token) && !head.contains("Set-Cookie"));
    }
    let token = up.token.as_str();
    // Nor does the cookie stand for the link.
    let (status, ..) = up.ask("GET", "/pair", &format!("Cookie: rt={token}\r\n"), "");
    assert_eq!(status, 404);
    let (status, head, _) = up.ask("GET", &format!("/r/{token}"), "", "");
    assert_eq!(status, 302);
    assert!(head.contains(&format!("Location: /r/{token}/\r\n")));
    let (status, head, body) = up.ask("GET", &format!("/r/{token}/"), "", "");
    assert_eq!(status, 200);
    assert!(
        !head.contains("Set-Cookie"),
        "it would go to every port here"
    );
    assert!(head.contains("X-Frame-Options: DENY") && head.contains("Cache-Control: no-store"));
    assert!(head.contains("Referrer-Policy: no-referrer"));
    assert!(!body.contains(token), "the page does not show it");
    for rest in [
        "/../settings.json",
        "/%2e%2e/settings.json",
        "/push/device",
        "/api/archive",
        "/nothing",
    ] {
        let (status, answer) = up.get(rest);
        assert_eq!(
            (status, &answer["error"]),
            (404, &json!("no such route; see /api")),
            "{rest}"
        );
    }
}

#[test]
fn an_address_that_keeps_guessing_has_to_wait_but_not_with_the_right_link() {
    let up = Up::new();
    let guess = |from: &str, token: &str| {
        let request = http::request(&format!("GET /r/{token}/pair HTTP/1.1\r\nHost: h"), from);
        let Reply::Answer(answer) = up.hub.0.answer(&request, b"") else {
            panic!("no answer");
        };
        answer.status
    };
    for _ in 0..20 {
        assert_eq!(guess(PHONE, "abcdefghijkmnp"), 404);
    }
    assert_eq!(guess(PHONE, "abcdefghijkmnp"), 429);
    assert_eq!(guess(PHONE, &up.token), 200, "the link itself always works");
    assert_eq!(guess(PHONE, "abcdefghijkmnp"), 429);
    assert_eq!(guess("192.168.77.10", &up.token), 200);
}

/// The fields of the apps' stand-in, and those the C++ hub adds.
#[test]
fn the_pairing_document_and_the_summary_have_what_the_apps_read() {
    let up = Up::new();
    let (status, pair) = up.get("/pair");
    let link = format!("http://127.0.0.1:{}/r/{}/", up.port, up.token);
    assert_eq!(status, 200);
    assert_eq!(
        pair["urls"],
        json!({ "lan": link, "remote": "", "relay": "" })
    );
    assert_eq!(
        pair["hub"],
        format!("EdgeSlicer on {}", pair["name"].as_str().unwrap())
    );
    assert_eq!(
        (&pair["host"], &pair["version"]),
        (&pair["name"], &json!("9.8.7"))
    );
    assert_eq!(pair["hub_instance"].as_str().unwrap().len(), 32);
    assert_eq!(pair["hubid"].as_str().unwrap().len(), 16);
    assert_eq!(pair["public_key"].as_str().unwrap().len(), 64);
    assert_eq!(
        (&pair["ips"], &pair["token_version"]),
        (&json!(["127.0.0.1"]), &json!(1))
    );
    assert_eq!(
        pair["push"],
        json!({ "webpush": false, "apns": false, "fcm": false, "unified": false })
    );
    assert_eq!(pair["features"], pair["capabilities"]);
    let whole = pair.to_string();
    let key = lock(&up.hub.0.settings).public_key.clone();
    assert!(
        whole.contains(&key) && !whole.contains("\"key\""),
        "the public half alone"
    );

    let (status, summary) = up.get("/summary/");
    assert_eq!(status, 200);
    for key in ["name", "hub", "host", "version", "hub_instance", "urls"] {
        assert_eq!(summary[key], pair[key], "{key}");
    }
    assert_eq!(
        (&summary["lan_url"], &summary["remote_url"]),
        (&json!(link), &json!(""))
    );
    assert!(summary["last_id"].is_i64() || summary["last_id"].is_u64());
    assert!(summary["printers"].is_array());

    let (status, state) = up.get("/state");
    assert_eq!(status, 200);
    for key in ["hosts", "active", "quality", "printers", "ips"] {
        assert!(state[key].is_array(), "{key}");
    }
    assert_eq!(
        (&state["lan_url"], &state["hub_instance"]),
        (&json!(link), &pair["hub_instance"])
    );
    assert_eq!(state["video_note"], "");

    let (status, events) = up.get("/events?since=0");
    assert_eq!(
        (status, &events["hub_instance"]),
        (200, &pair["hub_instance"])
    );
}

#[test]
fn a_new_link_shuts_the_old_one_out_and_says_so() {
    let up = Up::new();
    up.hub.new_link(false).unwrap();
    let (status, head, body) = up.ask("GET", &format!("/r/{}/summary", up.token), "", "");
    assert_eq!(status, 404);
    assert!(body.contains("This link was replaced") && head.contains("text/html"));
    let new = lock(&up.hub.0.settings).token.clone();
    assert!(!body.contains(&new) && !head.contains(&new));
    let (status, _, body) = up.ask("GET", &format!("/r/{new}/pair"), "", "");
    let pair: Value = serde_json::from_str(&body).unwrap();
    assert_eq!((status, &pair["token_version"]), (200, &json!(2)));
}

#[test]
fn a_page_of_another_site_changes_nothing() {
    let up = Up::new();
    let path = format!("/r/{}/known-device", up.token);
    let json = "Content-Type: application/json\r\n";
    for header in [
        "Origin: http://evil.example\r\n",
        "Sec-Fetch-Site: cross-site\r\n",
        "Origin: null\r\n",
    ] {
        let (status, ..) = up.ask("POST", &path, &format!("{json}{header}"), "{}");
        assert_eq!(status, 403, "{header}");
    }
    let own = format!("{json}Origin: http://127.0.0.1:{}\r\n", up.port);
    assert_eq!(
        up.ask("POST", &path, &own, "{}").0,
        400,
        "of its own it is read"
    );
    assert_eq!(up.ask("POST", &path, "", "{}").0, 415);
}

#[test]
fn the_hub_says_who_it_is_to_a_name_of_its_own() {
    let up = Up::new();
    let ask = |host: &str| {
        let head = format!("GET /discover/v1/id HTTP/1.1\r\nHost: {host}");
        let Reply::Answer(answer) = up.hub.0.answer(&http::request(&head, PHONE), b"") else {
            panic!("no answer");
        };
        (
            answer.status,
            serde_json::from_slice::<Value>(&answer.body).unwrap(),
        )
    };
    let (status, id) = ask("192.168.77.1:4000");
    assert_eq!(status, 200);
    let settings = lock(&up.hub.0.settings);
    assert_eq!(
        id,
        json!({
            "service": "edgeslicer-hub", "proto": 1, "hubid": settings.hubid,
            "hub_instance": settings.instance, "name": settings.shown_name(&up.hub.0.host),
            "version": "9.8.7", "pairing": true, "reconnect": true,
        })
    );
    drop(settings);
    for host in ["shed.local:4000", "shed", "[fe80::1]:4000"] {
        assert_eq!(ask(host).0, 200, "{host}");
    }
    for host in ["evil.example", "192.168.77.1.evil.example:4000", ""] {
        assert_eq!(ask(host).0, 421, "{host}");
    }
}

#[test]
fn a_phone_on_the_network_is_paired_when_the_person_allows_it() {
    let up = Up::new();
    let ask = json!({ "device": "Pixel 8", "secret": SECRET });
    // Not through this computer, a proxy, or another site.
    assert_eq!(
        up.discover("pair", "127.0.0.1", "", &ask),
        (403, json!({ "error": "not_lan" }))
    );
    assert_eq!(up.discover("pair", "203.0.113.5", "", &ask).0, 403);
    assert_eq!(
        up.discover("pair", PHONE, "\r\nX-Forwarded-For: 1.2.3.4", &ask)
            .0,
        403
    );
    assert_eq!(
        up.discover("pair", PHONE, "\r\nOrigin: http://evil.example", &ask)
            .1["error"],
        "cross_site"
    );
    assert_eq!(
        up.discover("pair", PHONE, "", &json!({ "secret": "short" }))
            .1["error"],
        "bad_secret"
    );

    let (status, asked) = up.discover("pair", PHONE, "", &ask);
    assert_eq!(
        (status, &asked["auto"], &asked["poll_after"]),
        (202, &json!(false), &json!(2))
    );
    let shown = up.hub.state()["asking"].clone();
    assert_eq!(
        (&shown["device"], &shown["code"], &shown["ip"]),
        (&json!("Pixel 8"), &asked["code"], &json!(PHONE))
    );
    let poll = json!({ "id": asked["id"], "secret": SECRET });
    let (_, waits) = up.discover("pair/status", PHONE, "", &poll);
    assert_eq!(waits["state"], "pending");
    let (status, busy) = up.discover("pair", "192.168.77.10", "", &ask);
    assert_eq!((status, &busy["error"]), (409, &json!("busy")));

    assert!(up.hub.decide(asked["id"].as_str().unwrap(), true));
    let (_, done) = up.discover("pair/status", PHONE, "", &poll);
    assert_eq!(
        (&done["state"], &done["token"]),
        (&json!("approved"), &json!(up.token))
    );
    assert_eq!(
        done["url"],
        format!("http://192.168.77.1:4000/r/{}/", up.token)
    );
    assert_eq!(done["pair"], up.get("/pair").1);
    assert_eq!(
        up.discover("pair/status", PHONE, "", &poll),
        (404, json!({ "error": "unknown" }))
    );

    up.hub.set(Some(false), None, None).unwrap();
    assert_eq!(
        up.discover("pair", PHONE, "", &ask).1["error"],
        "pairing_off"
    );
}

#[test]
fn a_phone_paired_before_comes_back_by_its_key() {
    let up = Up::new();
    let hubid = lock(&up.hub.0.settings).hubid.clone();
    let phone = Phone::new();
    let key = phone.key.clone();
    let path = format!("/r/{}/known-device", up.token);
    let json = "Content-Type: application/json\r\n";
    let body = json!({ "key": key, "label": "Ace's  phone" }).to_string();
    let (status, _, said) = up.ask("POST", &path, json, &body);
    assert_eq!(status, 200);
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        said,
        json!({ "ok": true, "known": true, "label": "Ace's phone" })
    );
    assert_eq!(up.ask("POST", &path, json, "{\"key\":\"abc\"}").0, 400);

    // The link is another; the phone has the old one.
    up.hub.new_link(false).unwrap();
    let (_, question) = up.discover("pair/challenge", PHONE, "", &json!({}));
    let (nonce, hub_key) = (
        question["nonce"].as_str().unwrap(),
        question["hub_key"].as_str().unwrap(),
    );
    let proof = phone.proof(nonce, hub_key, SECRET, &hubid);
    let ask = json!({
        "device": "somebody else", "secret": SECRET,
        "known": { "key": key, "nonce": nonce, "proof": proof },
    });
    let (status, asked) = up.discover("pair", PHONE, "", &ask);
    assert_eq!((status, &asked["auto"]), (202, &json!(true)));
    let poll = json!({ "id": asked["id"], "secret": SECRET });
    let (_, done) = up.discover("pair/status", PHONE, "", &poll);
    assert_eq!(done["token"], json!(lock(&up.hub.0.settings).token));

    // The same proof again is a request like any other.
    let (_, asked) = up.discover("pair", PHONE, "", &ask);
    assert_eq!(asked["auto"], false);
    up.hub.new_link(true).unwrap();
    assert_eq!(up.hub.state()["known"], json!([]));
    up.hub.set(None, Some(false), None).unwrap();
    assert_eq!(
        up.discover("pair/challenge", PHONE, "", &json!({})).1["error"],
        "reconnect_off"
    );
}

/// What the apps do on their Devices screens, as they do it.
#[test]
fn a_phone_sees_its_printers_and_pauses_one() {
    let (printer, state) = mock::u1(mock::U1Setup {
        state: "printing",
        // The U1's own camera, picture by picture.
        webcam: None,
        ..mock::U1Setup::default()
    });
    let up = Up::with(
        Mocks(vec![listed("a/b", "Left", "Snapmaker U1", &printer)]),
        None,
    );
    let mut summary = Value::Null;
    for _ in 0..200 {
        summary = up.get("/summary").1;
        if summary["printers"][0]["online"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let row = &summary["printers"][0];
    assert_eq!(
        (&row["name"], &row["state"]),
        (&json!("Left"), &json!("printing"))
    );
    assert_eq!(
        (&row["camera"], up.get("/state").1["hosts"][0]["id"].clone()),
        (&json!("a/b"), json!("a/b"))
    );

    let (_, windows) = up.get("/api/instances");
    let pid = &windows["instances"][0]["pid"];
    assert_eq!(pid, &row["instance"]);
    let (status, list) = up.get(&format!("/i/{pid}/api/printers"));
    assert_eq!((status, &list["printers"][0]["id"]), (200, &json!("a/b")));
    assert_eq!(
        up.get("/i/1/api/printers"),
        (404, json!({ "error": "no such slicer instance" }))
    );
    assert_eq!(up.get(&format!("/i/{pid}/api/plates")).0, 404);

    let control = format!("/r/{}/i/{pid}/api/printers/a%2Fb/control", up.token);
    let kind = "Content-Type: application/x-www-form-urlencoded\r\n";
    let tell = |form: &str, more: &str| {
        let (status, _, body) = up.ask("POST", &control, &format!("{kind}{more}"), form);
        (status, serde_json::from_str::<Value>(&body).unwrap())
    };
    assert_eq!(
        tell("action=stop", ""),
        (400, json!({ "error": "stop needs confirm=1" }))
    );
    assert_eq!(tell("action=resume", "").0, 409);
    assert_eq!(
        tell("action=pause", "Origin: http://evil.example\r\n").0,
        403
    );
    assert_eq!(
        up.ask("GET", &format!("{control}?action=pause"), "", "").0,
        404
    );
    assert!(state.lock().unwrap().commands.is_empty());
    let (status, job) = tell("action=pause", "");
    assert_eq!(
        (status, &job["printer"], &job["mode"]),
        (200, &json!("a/b"), &json!("pause"))
    );
    let mut done = Value::Null;
    for _ in 0..200 {
        done = up.get(&format!("/i/{pid}/api/jobs/{}", job["job"])).1;
        if done["state"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        (&done["state"], &done["text"]),
        (&json!("done"), &json!("Paused."))
    );
    assert_eq!(up.get(&format!("/i/{pid}/api/jobs/99")).0, 404);

    let mut events = Value::Null;
    for _ in 0..200 {
        events = up.get("/events?since=0").1;
        if events["last_id"] != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let event = &events["events"][0];
    assert_eq!(
        (&event["kind"], &event["severity"]),
        (&json!("paused"), &json!("warning"))
    );
    assert_eq!(
        event["printer"],
        json!({ "id": "a/b", "name": "Left", "kind": "snapmaker" })
    );
    assert_eq!(up.get("/events?since=1").1["events"], json!([]));

    // Its camera, until the phone hangs up.
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap();
    write!(
        stream,
        "GET /r/{}/bambu?id=a%2Fb&fps=5 HTTP/1.1\r\nHost: h\r\n\r\n",
        up.token
    )
    .unwrap();
    let mut start = [0; 400];
    stream.read_exact(&mut start).unwrap();
    let start = String::from_utf8_lossy(&start).into_owned();
    assert!(
        start.starts_with("HTTP/1.1 200 OK") && start.contains("--frame"),
        "{start}"
    );
    assert_eq!(up.get("/bambu?id=x").0, 404);
    // Nothing the phones are told holds a printer's address with its port.
    for text in [&summary, &list, &events] {
        assert!(!text.to_string().contains(&printer.address()));
    }
}

#[test]
fn the_commands_of_the_same_person_need_the_secret() {
    let secret = "ab".repeat(32);
    let up = Up::with(Mocks(Vec::new()), Some(secret.clone()));
    let ask = |headers: &str| up.ask("POST", "/hub/state", headers, "{}").0;
    assert_eq!(ask(""), 404);
    assert_eq!(ask("X-Hub-Secret: no\r\n"), 404);
    let own = format!("X-Hub-Secret: {secret}\r\n");
    assert_eq!(ask(&own), 200);
    assert_eq!(
        ask(&format!("{own}Origin: http://127.0.0.1:{}\r\n", up.port)),
        404
    );
    assert_eq!(ask(&format!("{own}X-Forwarded-For: 1.1.1.1\r\n")), 403);
    let head = format!("POST /hub/state HTTP/1.1\r\nHost: h\r\nX-Hub-Secret: {secret}");
    let Reply::Answer(answer) = up.hub.0.answer(&http::request(&head, PHONE), b"{}") else {
        panic!("no answer");
    };
    assert_eq!(answer.status, 404, "not from the network");
    // Without one there is no such door.
    assert_eq!(Up::new().ask("POST", "/hub/state", &own, "{}").0, 404);
}

/// Agent test mode: whatever the hub was told, it stays on this computer.
#[test]
fn a_copy_an_agent_drives_opens_no_door_to_the_network() {
    use edge_devices::test_mode;
    let folder = tempfile::tempdir().unwrap();
    test_mode::during(|| {
        let hub = Hub::open(Config {
            ports: Ports::Usual,
            reach: Reach::Network,
            announce: true,
            ..config(folder.path())
        })
        .unwrap();
        hub.turn(true).unwrap();
        let state = hub.state();
        let link = state["link"].as_str().unwrap();
        assert!(link.starts_with("http://127.0.0.1:"));
        assert!(!(13640..=13659).contains(&state["port"].as_u64().unwrap()));
        assert_eq!(state["announced"], false);
    });
}

/// What the dialog says of "Forget" and "New link": all phones have one
/// link, and a phone on the list may fetch the next.
#[test]
fn a_phone_is_shut_out_by_a_new_link_that_forgets() {
    let up = Up::new();
    let hubid = lock(&up.hub.0.settings).hubid.clone();
    let paired = || {
        let phone = Phone::new();
        let mut settings = lock(&up.hub.0.settings);
        settings.known.remember(&phone.key, Some("guest"), now());
        phone
    };
    // Whether it gets the link of today without being asked about.
    let comes_back = |phone: Phone| {
        let (_, q) = up.discover("pair/challenge", PHONE, "", &json!({}));
        let (nonce, hub_key) = (q["nonce"].as_str().unwrap(), q["hub_key"].as_str().unwrap());
        let key = phone.key.clone();
        let proof = phone.proof(nonce, hub_key, SECRET, &hubid);
        let ask = json!({
            "device": "x", "secret": SECRET,
            "known": { "key": key, "nonce": nonce, "proof": proof },
        });
        up.discover("pair", PHONE, "", &ask).1["auto"] == true
    };
    let phone = paired();
    up.hub.new_link(false).unwrap();
    assert!(comes_back(phone), "it is still on the list");

    let link = lock(&up.hub.0.settings).token.clone();
    let summary = || up.ask("GET", &format!("/r/{link}/summary"), "", "").0;
    let phone = paired();
    up.hub.forget(Some(&phone.key)).unwrap();
    assert_eq!(summary(), 200, "forgotten, it still has the link");
    assert!(!comes_back(phone));

    let phone = paired();
    up.hub.new_link(true).unwrap();
    assert_eq!(summary(), 404);
    assert!(!comes_back(phone));
}

#[test]
fn strangers_do_not_stop_a_paired_phone_from_coming_back() {
    let up = Up::new();
    let hubid = lock(&up.hub.0.settings).hubid.clone();
    let phone = Phone::new();
    let key = phone.key.clone();
    lock(&up.hub.0.settings)
        .known
        .remember(&key, Some("mine"), now());
    let (_, q) = up.discover("pair/challenge", PHONE, "", &json!({}));
    for n in 0..40 {
        let stranger = format!("192.168.77.{}", 60 + n % 4);
        up.discover("pair/challenge", &stranger, "", &json!({}));
        let ask = json!({ "device": "s", "secret": SECRET });
        up.discover("pair", &stranger, "", &ask);
    }
    let (nonce, hub_key) = (q["nonce"].as_str().unwrap(), q["hub_key"].as_str().unwrap());
    let proof = phone.proof(nonce, hub_key, SECRET, &hubid);
    let ask = json!({
        "device": "x", "secret": SECRET,
        "known": { "key": key, "nonce": nonce, "proof": proof },
    });
    let (status, asked) = up.discover("pair", PHONE, "", &ask);
    assert_eq!((status, &asked["auto"]), (202, &json!(true)));
}

#[test]
fn a_hub_that_is_only_looked_at_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let hub = Hub::open(config(folder.path())).unwrap();
    let file = folder.path().join("settings.json");
    assert_eq!(hub.state()["open"], false);
    assert!(!file.exists());
    hub.turn(true).unwrap();
    assert!(file.exists());
}

/// The slicer's preview of the file a Klipper printer is on: fetched once,
/// when a phone shows it.
#[test]
fn a_phone_sees_the_picture_of_the_file_a_klipper_printer_is_on() {
    let (printer, state) = mock::u1(mock::U1Setup {
        state: "printing",
        ..mock::U1Setup::default()
    });
    {
        // The file it is on is on it.
        let mut state = state.lock().unwrap();
        state.files.push(("cube.gcode".into(), 1000));
        state.printing = Some("cube.gcode".into());
    }
    let up = Up::with(
        Mocks(vec![listed("a/b", "Left", "Snapmaker U1", &printer)]),
        None,
    );
    let mut address = String::new();
    for _ in 0..200 {
        let summary = up.get("/summary").1;
        if let Some(picture) = summary["printers"][0]["thumbnail"].as_str() {
            address = picture.to_owned();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        address.contains("/printers/a%2Fb/thumbnail.png?job="),
        "{address}"
    );
    let asked = |what: &str| {
        (printer.asked().iter())
            .filter(|path| path.contains(what))
            .count()
    };
    assert_eq!(asked("/.thumbs/"), 0, "not before somebody looks");
    for _ in 0..3 {
        // Bytes: read as they are.
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, up.port)).unwrap();
        write!(stream, "GET {address} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let text = String::from_utf8_lossy(&answer);
        assert!(text.starts_with("HTTP/1.1 200 "), "{text}");
        assert!(text.contains("Content-Type: image/png\r\n"), "{text}");
        up.get("/summary");
    }
    assert_eq!(asked("/.thumbs/"), 1);
}

/// Skip objects v1, as the apps ask for it: the list, the form with each id
/// percent-encoded, and refusals in the shape they show the words of.
#[test]
fn a_phone_skips_an_object_through_the_link() {
    let (printer, state) = mock::u1(mock::U1Setup {
        state: "printing",
        ..mock::U1Setup::default()
    });
    state.lock().unwrap().parts = Some(json!({
        "objects": [{ "name": "W\u{dc}RFEL_ID_0_COPY_0" }, { "name": "W\u{dc}RFEL_ID_0_COPY_1" }],
        "excluded_objects": [], "current_object": null,
    }));
    let up = Up::with(
        Mocks(vec![listed("a/b", "Left", "Snapmaker U1", &printer)]),
        None,
    );
    let (_, pair) = up.get("/pair");
    let features = pair["features"].as_array().unwrap();
    assert!(features.contains(&json!("printer_skip_objects")));
    let window = format!("/i/{}/api/printers", std::process::id());
    let rows = up.get(&window).1;
    assert_eq!(
        rows["printers"][0]["skip_objects"],
        json!({ "available": true, "total": 2, "skipped": 0 })
    );
    let path = format!("/r/{}{window}/a%2Fb/control", up.token);
    let tell = |form: &str, more: &str| {
        let kind = "Content-Type: application/x-www-form-urlencoded\r\n";
        let (status, _, body) = up.ask("POST", &path, &format!("{kind}{more}"), form);
        (
            status,
            serde_json::from_str::<Value>(&body).unwrap_or(Value::Null),
        )
    };
    let form = "action=skip_objects&ids=W%C3%9CRFEL_ID_0_COPY_1&confirm=1";
    // Not before this phone was shown what there is.
    let (status, said) = tell(form, "");
    assert_eq!(
        (status, &said["error"], &said["code"]),
        (409, &json!("stale_list"), &json!(409))
    );
    assert!(said["message"].as_str().is_some_and(|m| !m.is_empty()));
    let (status, list) = up.get(&format!("{window}/a%2Fb/objects"));
    assert_eq!(status, 200);
    assert_eq!(list["printer"]["id"], "a/b");
    assert_eq!(tell(form, "Origin: http://evil.example\r\n").0, 403);
    assert_eq!(
        tell(&form.replace("&confirm=1", ""), "").1["error"],
        "confirm"
    );
    // Longer than a pairing's body may be, and still read.
    let many = format!("{form}&ids_more={}", "A".repeat(3 * SMALL));
    assert_eq!(
        tell(&many.replace("_1&", "_1,NONE&"), "").1["error"],
        "unknown_object"
    );
    assert!(state.lock().unwrap().scripts.is_empty());
    let (status, job) = tell(form, "");
    assert_eq!((status, &job["action"]), (200, &json!("skip_objects")));
    let mut done = Value::Null;
    for _ in 0..500 {
        done = up
            .get(&format!(
                "/i/{}/api/jobs/{}",
                std::process::id(),
                job["job"]
            ))
            .1;
        if done["state"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        (&done["state"], &done["text"]),
        (&json!("done"), &json!("Skipped."))
    );
    assert_eq!(
        state.lock().unwrap().scripts,
        ["EXCLUDE_OBJECT NAME=W\u{dc}RFEL_ID_0_COPY_1"]
    );
    // Without the link there is neither list nor room for a long form.
    let wrong = path.replace(&up.token, "aaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(up.ask("POST", &wrong, "", &"A".repeat(2 * SMALL)).0, 413);
    assert_eq!(
        up.ask("GET", &wrong.replace("control", "objects"), "", "")
            .0,
        404
    );
}

/// From the printer to what the phone reads, and no further once the link
/// is another one.
#[test]
fn a_registered_phone_is_told_of_a_pause_until_the_link_is_replaced() {
    use crate::push::tests::{SOON, phone, service, taken};
    let (printer, _) = mock::u1(mock::U1Setup {
        state: "printing",
        ..mock::U1Setup::default()
    });
    let (address, got) = service(taken);
    let folder = tempfile::tempdir().unwrap();
    let hub = Hub::open(Config {
        printers: Arc::new(Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)])),
        push: Some(address),
        ..config(folder.path())
    })
    .unwrap();
    hub.turn(true).unwrap();
    let token = lock(&hub.0.settings).token.clone();
    let up = Up {
        port: hub.0.port().unwrap(),
        token,
        hub,
        _folder: folder,
    };
    let pair = up.get("/pair").1;
    assert_eq!(
        pair["push"],
        json!({ "webpush": false, "apns": true, "fcm": true, "unified": false })
    );
    let one = phone("fcm", "a-token");
    let link = format!("/r/{}/push/device", up.token);
    let json = "Content-Type: application/json\r\n";
    let body = one.said.to_string();
    assert_eq!(up.ask("POST", &link, "", &body).0, 415);
    let from = format!("{json}Origin: http://example.test\r\n");
    assert_eq!(up.ask("POST", &link, &from, &body).0, 403);
    assert_eq!(
        up.ask("POST", "/r/wrongwrongwrong/push/device", json, &body)
            .0,
        404
    );
    assert_eq!(up.ask("POST", &link, json, "[]").0, 400);
    assert_eq!(up.ask("POST", &link, json, &" ".repeat(16_385)).0, 413);
    assert_eq!(up.ask("POST", &link, json, &body).0, 200);
    let state = up.hub.state();
    assert_eq!(state["push"]["phones"][0]["key"], state["known"][0]["key"]);

    // Once the printer has been seen printing.
    let end = std::time::Instant::now() + SOON;
    while up.get("/summary").1["printers"][0]["state"] != "printing" {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(20));
    }
    let control = format!(
        "/r/{}/i/{}/api/printers/u1/control",
        up.token,
        std::process::id()
    );
    let form = "Content-Type: application/x-www-form-urlencoded\r\n";
    let (status, _, said) = up.ask("POST", &control, form, "action=pause");
    assert_eq!(status, 200, "{said}");
    let read = one.opens(&got.recv_timeout(SOON).unwrap());
    let event = up.get("/events?since=0").1["events"][0].clone();
    assert_eq!(event["kind"], "paused");
    for (pushed, listed) in [
        ("id", "id"),
        ("uid", "uid"),
        ("time", "time"),
        ("body", "text"),
    ] {
        assert_eq!(read[pushed], event[listed], "{pushed}");
    }

    up.hub.new_link(false).unwrap();
    assert_eq!(up.hub.state()["push"]["phones"], json!([]));
    assert_eq!(up.hub.state()["known"].as_array().unwrap().len(), 1);
}

#[test]
fn an_iphone_has_its_live_activity_kept_up_to_date() {
    use crate::push::tests::{SOON, phone, service, taken};
    let (printer, _) = mock::u1(mock::U1Setup {
        state: "printing",
        ..mock::U1Setup::default()
    });
    let (address, got) = service(taken);
    let folder = tempfile::tempdir().unwrap();
    let hub = Hub::open(Config {
        printers: Arc::new(Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)])),
        push: Some(address),
        ..config(folder.path())
    })
    .unwrap();
    hub.turn(true).unwrap();
    let token = lock(&hub.0.settings).token.clone();
    let up = Up {
        port: hub.0.port().unwrap(),
        token,
        hub,
        _folder: folder,
    };
    let features = up.get("/pair").1["features"].clone();
    assert!(
        features
            .as_array()
            .unwrap()
            .contains(&json!("live_activity"))
    );
    let json = "Content-Type: application/json\r\n";
    let mut one = phone("apns", "a-token");
    one.said["live_activity"] = json!({ "enabled": true });
    let device = format!("/r/{}/push/device", up.token);
    assert_eq!(up.ask("POST", &device, json, &one.said.to_string()).0, 200);

    let id = up.get("/summary").1["printers"][0]["push_id"].clone();
    let link = format!("/r/{}/push/activity", up.token);
    let hex = "ab".repeat(40);
    let body = json!({ "platform": "apns", "token": "a-token", "printer": id,
        "activity_token": hex })
    .to_string();
    assert_eq!(up.ask("POST", &link, "", &body).0, 415);
    let wrong = up.ask("POST", "/r/wrongwrongwrong/push/activity", json, &body);
    assert_eq!(wrong.0, 404);
    assert_eq!(up.ask("POST", &link, json, "[]").0, 400);
    let (status, _, said) = up.ask("POST", &link, json, &body);
    assert_eq!(status, 200, "{said}");
    assert!(said.contains("\"u1\""), "{said}");
    // Each look at the printers asks them again.
    let end = std::time::Instant::now() + SOON;
    let sent = loop {
        up.get("/summary");
        if let Ok(sent) = got.recv_timeout(Duration::from_millis(100)) {
            break sent;
        }
        assert!(std::time::Instant::now() < end);
    };
    assert_eq!(
        (&sent["push_type"], &sent["token"]),
        (&json!("liveactivity"), &json!(hex))
    );
    assert_eq!(sent["la"]["content-state"]["state"], "printing");
    assert_eq!(up.ask("DELETE", &link, json, &body).0, 200);
}

/// A request is let in, and the link is replaced before it writes.
#[test]
fn a_new_link_counts_for_requests_under_way() {
    let folder = tempfile::tempdir().unwrap();
    let hub = Hub::open(Config {
        push: Some(crate::PUSH_SERVICE.into()),
        ..config(folder.path())
    })
    .unwrap();
    let inner = &hub.0;
    let phone = crate::push::tests::phone("fcm", "a-token");
    let key = phone.said["p256dh"].clone();
    let known = json!({ "key": key, "label": "x" });
    let ask = |method: &str, route: &str, body: &Value, link: u64| {
        let head = format!(
            "{method} /r/x{route} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json"
        );
        let request = http::request(&head, "127.0.0.1");
        match inner.phone(&request, route, body.to_string().as_bytes(), link) {
            Reply::Answer(answer) => answer.status,
            Reply::Stream(_) => panic!("no answer"),
        }
    };
    let lists = || {
        let state = hub.state();
        let count = |of: &Value| of.as_array().unwrap().len();
        (count(&state["known"]), count(&state["push"]["phones"]))
    };
    let routes = [("/push/device", &phone.said), ("/known-device", &known)];
    let number = || lock(&inner.settings).token_version;
    for (route, body) in routes {
        let link = number();
        hub.new_link(true).unwrap();
        assert_eq!(ask("POST", route, body, link), 404, "{route}");
        assert_eq!(lists(), (0, 0), "{route}");
        assert_eq!(ask("POST", route, body, number()), 200, "{route}");
        // Nor does the old link take anybody out.
        assert_eq!(ask("DELETE", route, body, link), 404, "{route}");
        assert_ne!(lists(), (0, 0), "{route}");
    }
    // An activity is looked at only while the link holds.
    let activity = json!({ "platform": "fcm" });
    assert_eq!(ask("POST", "/push/activity", &activity, number()), 400);
    assert_eq!(ask("DELETE", "/push/activity", &activity, number()), 200);
    let link = number();
    hub.new_link(true).unwrap();
    assert_eq!(ask("POST", "/push/activity", &activity, link), 404);
    assert_eq!(ask("DELETE", "/push/activity", &activity, link), 404);
    hub.new_link(true).unwrap();
    assert_eq!(lists(), (0, 0));
}

/// The new link holds from then on also when it cannot be written, and the
/// person is told that it could not.
#[test]
fn a_new_link_that_cannot_be_written_shuts_the_old_one_out_and_says_so() {
    let up = Up::new();
    let phone = Phone::new();
    let settings = || lock(&up.hub.0.settings);
    settings().known.remember(&phone.key, None, now());
    let file = up._folder.path().join("settings.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    assert!(up.hub.new_link(true).is_err());
    assert_eq!(up.get("/pair").0, 404);
    assert!(settings().known.all().is_empty());
    settings().known.remember(&phone.key, None, now());
    assert!(up.hub.forget(Some(&phone.key)).is_err());
    assert!(settings().known.all().is_empty());
    assert!(up.hub.turn(false).is_err());
    assert_eq!(up.hub.0.port(), None);
}
