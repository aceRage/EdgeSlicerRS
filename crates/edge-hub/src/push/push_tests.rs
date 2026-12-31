//! Phones that register, and what they are told: through a service of the
//! test's own on this computer, over HTTP as the real one is over HTTPS.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc::{Receiver, channel},
    time::Instant,
};

use ring::{
    agreement::{ECDH_P256, EphemeralPrivateKey},
    rand::SystemRandom,
};

use super::*;
use crate::known::b64url;

/// A phone with a key pair of its own; it opens one message.
pub(crate) struct Phone {
    own: EphemeralPrivateKey,
    point: Vec<u8>,
    pub said: Value,
}

impl Phone {
    /// What it reads of one message.
    pub fn opens(self, sent: &Value) -> Value {
        let body = sent["e"].as_str().unwrap();
        let read = seal::tests::opened(self.own, &self.point, &AUTH, body);
        serde_json::from_str(&read.unwrap()).unwrap()
    }
}

const AUTH: [u8; 16] = [9; 16];

pub(crate) fn phone(platform: &str, token: &str) -> Phone {
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
    let point = own.compute_public_key().unwrap().as_ref().to_vec();
    let said = json!({
        "platform": platform, "token": token, "bundle": "org.example.app",
        "p256dh": b64url(&point), "auth": b64url(&AUTH), "label": "A phone",
        "app": "1.0", "os": "1", "priority_kinds": ["finished", "of a newer app"],
        "level_hint": true,
    });
    Phone { own, point, said }
}

/// A push service on this computer: it answers with what `answer` says and
/// hands on what it was sent.
pub(crate) fn service(
    answer: impl Fn(usize) -> (u16, Value) + Send + 'static,
) -> (String, Receiver<Value>) {
    let door = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}", door.local_addr().unwrap());
    let (send, got) = channel();
    std::thread::spawn(move || {
        for (at, stream) in door.incoming().enumerate() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(size) = low.strip_prefix("content-length:") {
                    length = size.trim().parse().unwrap();
                }
                assert!(!low.starts_with("user-agent"));
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let (status, said) = answer(at);
            let said = said.to_string();
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                said.len()
            );
            (stream.get_mut())
                .write_all(format!("{head}{said}").as_bytes())
                .unwrap();
            if send.send(serde_json::from_slice(&body).unwrap()).is_err() {
                return;
            }
        }
    });
    (address, got)
}

pub(crate) fn taken(_: usize) -> (u16, Value) {
    let said = json!({ "ok": true, "status": 200, "source": "fcm", "host": "fcm.example.test" });
    (200, said)
}

fn identity(folder: &std::path::Path) -> Identity {
    let settings = crate::settings::Settings::open(folder).unwrap();
    Identity {
        hubid: settings.hubid.clone(),
        public_key: settings.public_key.clone(),
        pair: settings.pair().unwrap(),
    }
}

fn open(folder: &std::path::Path, address: &str) -> Push {
    let file = folder.join("push.json");
    let own = Some(identity(folder));
    Push::open(file, folder.join("claims"), Some(address), own).unwrap()
}

fn event(kind: &str, severity: &str) -> Value {
    json!({
        "id": 7, "time": now(), "uid": "me-7", "instance": 1, "kind": kind,
        "severity": severity, "title": "Left finished", "job": "cube.gcode",
        "text": "Left finished the print \u{2022} cube.gcode.",
        "printer": { "id": "p1", "name": "Left", "kind": "printhost" },
    })
}

pub(crate) const SOON: Duration = Duration::from_secs(20);

fn until(push: &Push, is_so: impl Fn(&Value) -> bool) {
    let end = Instant::now() + SOON;
    while !is_so(&push.state()) {
        assert!(Instant::now() < end, "{}", push.state());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_phone_reads_what_happened_and_the_service_does_not() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    let (apple, google) = (phone("apns", "apple-token"), phone("fcm", "google-token"));
    for phone in [&apple, &google] {
        assert_eq!(push.register(&phone.said).0, 200);
    }
    let happened = event("finished", "info");
    push.event(&happened, || "one.lock".into());
    let one = got.recv_timeout(SOON).unwrap();
    let two = got.recv_timeout(SOON).unwrap();
    assert_eq!(
        (&one["token"], &two["token"]),
        (&json!("apple-token"), &json!("google-token"))
    );
    // Urgent since the phone listed the kind; the hint is Apple's alone.
    assert_eq!(
        (&one["priority"], &one["ttl"], &one["level"], &one["wake"]),
        (
            &json!(10),
            &json!(1800),
            &json!("time-sensitive"),
            &json!(true)
        )
    );
    assert!(two.get("level").is_none() && two.get("wake").is_none());
    assert_eq!(one["collapse"], two["collapse"]);
    for told in [&one, &two] {
        // Without what is random, and could hold any two letters.
        let mut told = told.clone();
        for random in ["e", "nonce", "thread", "collapse"] {
            assert!(!told[random].take().is_null(), "{random}");
        }
        let told = told.to_string();
        for hidden in ["Left", "cube", "p1", "finished"] {
            assert!(!told.contains(hidden), "{hidden}");
        }
    }
    assert_eq!(
        google.opens(&two),
        json!({
            "title": "Left finished", "body": "Left finished the print \u{2022} cube.gcode.",
            "kind": "finished", "severity": "info", "printer": "Left", "printer_id": "p1",
            "tag": "p1:finished", "id": 7, "time": happened["time"], "uid": "me-7",
        })
    );
    until(&push, |state| {
        let phones = state["phones"].as_array().unwrap();
        phones.iter().all(|p| p["sent"] != 0 && p["error"] == "")
    });
    // The thread has nothing to do and is gone.
    let end = Instant::now() + SOON;
    while push.0.lock().working {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
    let state = push.state().to_string();
    assert!(!state.contains("-token") && !state.contains(&b64url(&AUTH)));
}

#[test]
fn a_phone_is_one_row_however_often_it_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let push = open(folder.path(), ADDRESS);
    let mut one = phone("apns", "first");
    let (status, answer, registered) = push.register(&one.said);
    assert_eq!((status, &answer["count"]), (200, &json!(1)));
    assert_eq!(answer["features"], json!(FEATURES));
    assert!(registered.unwrap().before.is_none());
    let file = folder.path().join("push.json");
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let again = push.register(&one.said).1;
    assert_eq!((&again["id"], &again["count"]), (&answer["id"], &json!(1)));
    let still = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(still, written, "nothing new, nothing written");
    // Another token of the same phone, then another key with that token.
    one.said["token"] = json!("second");
    assert_eq!(push.register(&one.said).1["count"], 1);
    let mut other = phone("apns", "second");
    other.said["level_hint"] = json!(false);
    let (_, answer, registered) = push.register(&other.said);
    assert_eq!(answer["count"], 1);
    assert_eq!(registered.unwrap().before, Some(b64url(&one.point)));

    let again = open(folder.path(), ADDRESS);
    assert!(again.0.lock().devices == push.0.lock().devices);
    assert_eq!(again.0.lock().key, push.0.lock().key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    for at in 1..MOST {
        let new = phone("fcm", &format!("token-{at}"));
        assert_eq!(push.register(&new.said).0, 200);
    }
    assert_eq!(push.register(&phone("fcm", "one-more").said).0, 429);
    assert!(push.unregister(&json!({ "token": "nobody" })).0.is_none());
    let gone = push.unregister(&json!({ "platform": "apns", "token": "second" }));
    assert_eq!(gone, (Some(b64url(&other.point)), Ok(())));
    push.forget(None).unwrap();
    assert_eq!(push.state()["phones"], json!([]));
}

#[test]
fn a_registration_that_cannot_be_used_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let push = open(folder.path(), ADDRESS);
    for (field, bad) in [
        ("platform", json!("web")),
        ("platform", json!(5)),
        ("token", json!("")),
        ("token", json!("a/b")),
        ("token", json!("a b")),
        ("token", json!("x".repeat(1025))),
        ("p256dh", json!("AAAA")),
        // Of the right length, and no point of the curve.
        ("p256dh", json!(b64url(&[4; 65]))),
        ("auth", json!("AAAA")),
    ] {
        let mut said = phone("fcm", "token").said;
        said[field] = bad.clone();
        let (status, answer, registered) = push.register(&said);
        assert_eq!((status, registered.is_none()), (400, true), "{field} {bad}");
        assert!(!answer.to_string().contains("xxx"));
    }
    assert!(!folder.path().join("push.json").exists());
    let mut said = phone("fcm", "token").said;
    said["label"] = json!(format!("A\r\nphone{}", "x".repeat(99)));
    push.register(&said);
    let label = push.state()["phones"][0]["label"].as_str().unwrap().len();
    assert_eq!(label, 60);
}

#[test]
fn a_phone_the_platform_says_is_gone_is_told_nothing_more() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(|_| {
        let said = json!({
            "ok": false, "status": 410, "source": "apns", "error": "Unregistered", "gone": true,
        });
        (410, said)
    });
    let push = open(folder.path(), &address);
    push.register(&phone("apns", "a-token").said);
    push.event(&event("failed", "error"), String::new);
    assert_eq!(got.recv_timeout(SOON).unwrap()["ttl"], 14400);
    until(&push, |state| state["phones"] == json!([]));
    assert!(open(folder.path(), &address).0.lock().devices.is_empty());
}

#[test]
fn what_waits_goes_with_the_phone_and_with_the_switch() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(|_| (503, json!({})));
    let push = open(folder.path(), &address);
    let one = phone("fcm", "a-token");
    push.register(&one.said);
    push.event(&event("paused", "warning"), String::new);
    got.recv_timeout(SOON).unwrap();
    until(&push, |state| state["waiting"] == 1);
    assert_ne!(push.state()["phones"][0]["error"], "");
    assert_ne!(push.state()["trouble"], "");
    push.forget(Some(&b64url(&one.point))).unwrap();
    assert_eq!(push.state()["waiting"], 0);

    push.register(&one.said);
    push.event(&event("paused", "warning"), String::new);
    got.recv_timeout(SOON).unwrap();
    until(&push, |state| state["waiting"] == 1);
    push.turn(false).unwrap();
    assert_eq!(push.state()["waiting"], 0);
    assert!(!push.works());
    push.event(&event("paused", "warning"), || unreachable!());
    assert!(!open(folder.path(), &address).works(), "it stays off");
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
}

/// The phone goes while its notification is under way.
#[test]
fn one_under_way_is_not_kept_for_a_phone_that_went() {
    let folder = tempfile::tempdir().unwrap();
    let push = open(folder.path(), ADDRESS);
    push.register(&phone("fcm", "a-token").said);
    let id = push.0.lock().devices[0].id.clone();
    push.forget(None).unwrap();
    (push.0).settle(&id, "a-token", &Answer::default(), || unreachable!());
    assert_eq!(push.state()["waiting"], 0);
    // It is there with another token: the old one's end is not its own.
    let mut one = phone("fcm", "old");
    push.register(&one.said);
    one.said["token"] = json!("new");
    push.register(&one.said);
    let id = push.0.lock().devices[0].id.clone();
    let gone = Answer {
        status: 410,
        gone: true,
        ..Answer::default()
    };
    push.0.settle(&id, "old", &gone, || unreachable!());
    assert_eq!(push.0.lock().devices.len(), 1);
    push.0.settle(&id, "new", &gone, || unreachable!());
    assert!(push.0.lock().devices.is_empty());
}

#[test]
fn a_test_goes_to_the_phone_that_asks_and_no_other() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    let one = phone("apns", "first");
    push.register(&one.said);
    push.register(&phone("fcm", "second").said);
    let ask = |token: &str, kind: &str| {
        push.test(&json!({ "platform": "apns", "token": token, "kind": kind }))
    };
    assert_eq!(ask("", "").0, 400);
    assert_eq!(ask("first", "party").0, 400);
    assert_eq!(ask("nobody", "").0, 404);
    let (status, answer) = ask("first", "");
    assert_eq!(
        (status, answer),
        (
            200,
            json!({
                "ok": true, "status": 200, "host": "fcm.example.test", "error": "",
                "kind": "failed", "severity": "error", "priority": 10, "ttl": 14400,
                "interruption_level": "", "content_available": true, "mode": "hosted",
            })
        )
    );
    let sent = got.recv_timeout(SOON).unwrap();
    let read = one.opens(&sent);
    assert_eq!(
        (&read["id"], &read["printer_id"]),
        (&json!(0), &json!("test"))
    );
    assert_eq!(ask("first", "").0, 429);
    assert!(got.try_recv().is_err());
    push.turn(false).unwrap();
    push.0.lock().tested = 0;
    assert_eq!(ask("first", "").1["ok"], false);
}

#[test]
fn a_list_that_cannot_be_read_tells_nobody_and_says_so() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("push.json"), "half a li").unwrap();
    let push = open(folder.path(), ADDRESS);
    assert!(!push.works());
    assert!(push.state()["trouble"].as_str().unwrap().contains("read"));
}

#[test]
fn a_long_text_is_cut_and_a_code_is_named_once() {
    let mut long = event("error", "error");
    long["text"] = json!("\u{2022}".repeat(2000));
    long["code"] = json!("0300_0100");
    let whole = text_of(&long);
    assert!(whole.len() <= seal::MOST);
    let read: Value = serde_json::from_str(&whole).unwrap();
    assert!(read["body"].as_str().unwrap().starts_with("Left: \u{2022}"));
    assert_eq!(read["code"], "0300_0100");
    long["text"] = json!("Left: jammed");
    assert!(text_of(&long).contains("Left: jammed (0300_0100)"));
    long["text"] = json!("Left: 0300_0100");
    assert!(!text_of(&long).contains("(0300_0100)"));
}

/// Record locks are a program's, not a thread's: another one holds it.
#[cfg(unix)]
#[test]
fn one_hub_of_a_computer_tells_of_a_printer() {
    use std::process::{Command, Stdio};
    let folder = tempfile::tempdir().unwrap();
    if let Ok(claims) = std::env::var("EDGE_TEST_CLAIMS") {
        // Until the test that started this one lets go.
        let mut owner = Owner::new(claims.into());
        assert!(owner.claim("one.lock"));
        println!("held");
        let _ = std::io::stdin().read(&mut [0]);
        return;
    }
    let mut other = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("push::tests::one_hub_of_a_computer_tells_of_a_printer")
        .env("EDGE_TEST_CLAIMS", folder.path().join("claims"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(other.stdout.take().unwrap());
    let held = |line: Result<String, _>| line.is_ok_and(|line: String| line.contains("held"));
    assert!(said.by_ref().lines().any(held));
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    push.register(&follower("fcm", "a-token").said);
    push.event(&event("finished", "info"), || "one.lock".into());
    assert_eq!(push.state()["other_hub"], true);
    // Nor the progress of its prints.
    push.0.lock().other = false;
    push.progress(&printing(12), "one.lock");
    assert_eq!(push.state()["other_hub"], true);
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
    drop(other.stdin.take());
    other.wait().unwrap();
    push.progress(&printing(13), "one.lock");
    assert_eq!(got.recv_timeout(SOON).unwrap()["push_type"], "progress");
    drop(push);
    let mut owner = Owner::new(folder.path().join("claims"));
    assert!(owner.claim("one.lock") && owner.claim("one.lock"));
}

/// Worked out with Python from `HubPushOwner::file_name`, whose sum
/// starts at a number of its own.
#[test]
fn a_claims_name_is_the_references() {
    assert_eq!(shared("a"), "printer-a-44bd8ad473cd9906.lock");
    assert_eq!(shared("sm:A").split('-').nth(1), Some("sm_A"));
    assert_ne!(shared("sm:A"), shared("sm_A"));
    let hidden = by_address("192.0.2.7:7125");
    assert!(!hidden.contains("192") && hidden != by_address("192.0.2.7:7126"));
}

/// `/push/device` with Lock Screen updates on.
fn follower(platform: &str, token: &str) -> Phone {
    let mut phone = phone(platform, token);
    phone.said["live_activity"] =
        json!({ "enabled": true, "start_token": "5a".repeat(40), "frequent": false });
    phone
}

fn printing(percent: i64) -> Value {
    json!({
        "id": "p1", "name": "Left", "state": "printing", "status": "printing",
        "print_status": "printing", "online": true, "printing": true, "percent": percent,
        "left_time_s": 3000, "job": "cube.gcode", "stale": false, "age_s": 0,
    })
}

#[test]
fn a_print_is_followed_on_the_phones_that_want_it() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    let google = follower("fcm", "google-token");
    push.register(&follower("apns", "apple-token").said);
    push.register(&google.said);
    push.register(&phone("fcm", "another").said);
    push.printers(vec!["p1".into()]);
    let hex = "ab".repeat(40);
    let asked = |printer: &str| {
        json!({ "platform": "apns", "token": "apple-token", "printer": printer, "job": "j",
            "activity_token": hex, "started_at": now() / 1000 })
    };
    // By the id that tells nothing, too.
    let (status, said) = push.activity(&asked(&push.id("p1")));
    assert_eq!(
        (status, said),
        (200, json!({ "ok": true, "printer": "p1" }))
    );

    push.progress(&printing(12), "one.lock");
    let (one, two) = (
        got.recv_timeout(SOON).unwrap(),
        got.recv_timeout(SOON).unwrap(),
    );
    assert_eq!(
        (
            &one["push_type"],
            &one["token"],
            &one["priority"],
            &one["ttl"]
        ),
        (&json!("liveactivity"), &json!(hex), &json!(5), &json!(60))
    );
    assert_eq!(one["la"]["content-state"]["percent"], 12);
    for left_out in ["e", "collapse", "thread", "level", "wake"] {
        assert!(one.get(left_out).is_none(), "{left_out}");
    }
    assert_eq!(
        (&two["push_type"], &two["token"], &two["thread"]),
        (&json!("progress"), &json!("google-token"), &json!(""))
    );
    assert!(two.get("la").is_none() && two.get("env").is_none());
    let read = google.opens(&two);
    assert_eq!(
        (&read["kind"], &read["row"]["percent"]),
        (&json!("progress"), &json!(12))
    );

    // Kept over a restart; over with the printer.
    until(&push, |_| {
        push.0.lock().tracks.iter().all(|t| !t.track.busy)
    });
    drop(push);
    let push = open(folder.path(), &address);
    push.printers(vec![]);
    let end = got.recv_timeout(SOON).unwrap();
    assert_eq!(
        (&end["la"]["event"], &end["token"]),
        (&json!("end"), &json!(hex))
    );
    until(&push, |_| push.0.lock().tracks.is_empty());

    push.printers(vec!["p1".into()]);
    // Off again on the phone: nothing is followed for it.
    push.activity(&asked("p1"));
    push.register(&phone("apns", "apple-token").said);
    assert!(push.0.lock().tracks.is_empty());
    assert_eq!(push.activity(&asked("p1")).0, 409);
}

#[test]
fn an_activity_its_person_took_away_does_not_come_back() {
    let folder = tempfile::tempdir().unwrap();
    let gone = |_| {
        (
            200,
            json!({ "ok": false, "status": 410, "source": "apns", "gone": true }),
        )
    };
    let (address, got) = service(gone);
    let push = open(folder.path(), &address);
    push.register(&follower("apns", "apple-token").said);
    push.printers(vec!["p1".into()]);
    let hex = "ab".repeat(40);
    let said = json!({ "platform": "apns", "token": "apple-token", "printer": "p1",
        "activity_token": hex, "job": live::job_key(&printing(0)) });
    assert_eq!(push.activity(&said).0, 200);
    push.progress(&printing(12), "one.lock");
    got.recv_timeout(SOON).unwrap();
    until(&push, |_| {
        push.0.lock().tracks.iter().all(|t| !t.track.busy)
    });
    let state = push.0.lock();
    // The phone stays, and so does its leave to start others.
    assert_eq!((state.devices.len(), state.devices[0].start.len()), (1, 80));
    let track = &state.tracks[0].track;
    assert_eq!(
        (track.token.as_str(), &track.dismissed),
        ("", &live::job_key(&printing(0)))
    );
}

#[test]
fn an_activity_that_cannot_be_used_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let push = open(folder.path(), ADDRESS);
    push.register(&follower("apns", "apple-token").said);
    let many = (0..FOLLOWED).map(|at| format!("n{at}"));
    push.printers(many.chain(["p1".to_owned()]).collect());
    let good = json!({ "platform": "apns", "token": "apple-token", "printer": "p1",
        "activity_token": "ab".repeat(40) });
    for (key, value, status) in [
        ("platform", json!("fcm"), 400),
        ("printer", json!(""), 400),
        ("activity_token", json!("../x"), 400),
        ("job", json!("x".repeat(65)), 400),
        ("token", json!("another"), 404),
        // One that is not there, or not any more.
        ("printer", json!("p2"), 404),
    ] {
        let mut said = good.clone();
        said[key] = value;
        assert_eq!(push.activity(&said).0, status, "{key}");
    }
    for at in 0..FOLLOWED {
        let mut said = good.clone();
        said["printer"] = json!(format!("n{at}"));
        assert_eq!(push.activity(&said).0, 200);
    }
    assert_eq!(push.activity(&good).0, 429);
}

#[test]
fn phones_that_went_are_told_nothing_more_also_when_it_cannot_be_written() {
    let folder = tempfile::tempdir().unwrap();
    let push = open(folder.path(), ADDRESS);
    push.register(&phone("fcm", "a-token").said);
    // Nothing can be put in the place of a folder that is not empty.
    let (file, aside) = (folder.path().join("push.json"), folder.path().join("aside"));
    std::fs::rename(&file, &aside).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    assert!(push.forget(None).is_err());
    assert_eq!(push.state()["phones"], json!([]));
    assert!(push.forget(None).is_err(), "it still has them");
    std::fs::remove_dir_all(&file).unwrap();
    std::fs::rename(&aside, &file).unwrap();
    push.forget(None).unwrap();
    drop(push);
    let again = open(folder.path(), ADDRESS);
    assert_eq!(again.state()["phones"], json!([]));
}

/// A printer may answer after the hub's door was closed.
#[test]
fn a_hub_that_is_closed_tells_nothing_and_claims_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    push.register(&phone("fcm", "a-token").said);
    push.hush();
    push.event(&event("finished", "info"), || unreachable!());
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
    push.wake();
    push.event(&event("finished", "info"), String::new);
    got.recv_timeout(SOON).unwrap();
}

#[test]
fn what_is_too_old_is_not_told() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    push.register(&phone("fcm", "a-token").said);
    let mut old = event("started", "info");
    old["time"] = json!(now() - lasts("started") * 1000);
    push.event(&old, String::new);
    until(&push, |state| state["phones"][0]["error"] != "");
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
}

/// The service of this test breaks once.
#[test]
fn a_thread_that_breaks_is_followed_by_another() {
    let folder = tempfile::tempdir().unwrap();
    let mut push = open(folder.path(), ADDRESS);
    let (send, got) = channel();
    let send = Mutex::new(send);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let post = move |_: &str, _: &[(&str, &str)], _: &str| {
        let call = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(call % 2 == 1, "on purpose");
        send.lock().unwrap().send(()).unwrap();
        service::Reply {
            status: 200,
            body: taken(0).1.to_string(),
            retry_after: None,
        }
    };
    Arc::get_mut(&mut push.0).unwrap().service = Service::through(
        "https://push.example.test/",
        identity(folder.path()),
        Box::new(post),
    );
    push.register(&phone("fcm", "a-token").said);
    push.event(&event("finished", "info"), String::new);
    until(&push, |_| !push.0.lock().working);
    push.event(&event("finished", "info"), String::new);
    got.recv_timeout(SOON).unwrap();
    // A test that breaks does not stand in the way of the next one.
    until(&push, |_| !push.0.lock().working);
    let ask = json!({ "token": "a-token" });
    let broke = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| push.test(&ask)));
    assert!(broke.is_err());
    push.0.lock().tested = 0;
    assert_eq!(push.test(&ask).0, 200);
}

/// A phone goes, or the switch is turned, while its progress waits.
#[test]
fn progress_that_waits_goes_with_the_phone_and_with_the_switch() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(taken);
    let push = open(folder.path(), &address);
    // As if the thread had its hands full.
    push.0.lock().working = true;
    let queue = |token: &str| {
        push.register(&follower("fcm", token).said);
        push.progress(&printing(12), "");
        push.0.lock().telling.len()
    };
    assert_eq!((queue("one"), queue("two")), (1, 2));
    push.unregister(&json!({ "token": "one" })).1.unwrap();
    assert_eq!(push.0.lock().telling.len(), 1);
    // Taken out of the queue already.
    let of = push.0.lock().telling.pop_front().unwrap();
    push.turn(false).unwrap();
    push.0.show(&of, &Ids::new(&[0; 32]));
    push.turn(true).unwrap();
    push.forget(None).unwrap();
    push.0.show(&of, &Ids::new(&[0; 32]));
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
}

#[test]
fn a_start_without_an_answer_waits_for_the_phone() {
    let folder = tempfile::tempdir().unwrap();
    let (address, got) = service(|_| (502, json!({})));
    let push = open(folder.path(), &address);
    push.register(&follower("apns", "a-token").said);
    push.printers(vec!["p1".into()]);
    push.progress(&printing(12), "");
    push.0.lock().tracks[0].track.under_way_since(1);
    push.progress(&printing(12), "");
    let start = got.recv_timeout(SOON).unwrap();
    assert_eq!(start["la"]["event"], "start");
    until(&push, |_| !push.0.lock().tracks[0].track.busy);
    push.0.lock().tracks[0].track.held = 0;
    push.progress(&printing(13), "");
    assert!(!push.0.lock().tracks[0].track.busy);
    assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
}
