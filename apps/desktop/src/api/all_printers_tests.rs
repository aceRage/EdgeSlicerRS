//! "Printers" against mocks on 127.0.0.1.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::hosts::kept::{Device, model_key};
use crate::hosts::mock::{Printer, Silent, U1Setup, U1State, octoprint, u1};

const U1: &str = "Snapmaker U1";
const RIGHT_KEY: &str = "right-key-5518";
const OCTO_KEY: &str = "octo-key-9034";

struct Shop {
    session: Arc<Session>,
    answers: Mutex<Vec<String>>,
    _dir: tempfile::TempDir,
}

impl Shop {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::with_settings(None, Some(dir.path().to_owned()));
        // One that hangs is given up long after the others have answered.
        session.hosts.timeouts = crate::hosts::Timeouts {
            connect: Duration::from_secs(8),
            ask: Duration::from_secs(8),
            ..crate::hosts::Timeouts::default()
        };
        Shop {
            session: Arc::new(session),
            answers: Mutex::new(Vec::new()),
            _dir: dir,
        }
    }

    /// A device of `model`, as "Devices" keeps it.
    fn add(&self, model: &str, name: &str, address: &str, key: Option<&str>) -> String {
        let id = lock(&self.session.hosts.kept).new_id();
        if let Some(key) = key {
            lock(&self.session.bambu.kept)
                .set_host_secret(&crate::hosts::kept::key_id(&id), Some(key))
                .unwrap();
        }
        let device = Device {
            id: id.clone(),
            name: name.into(),
            host_type: "octoprint".into(),
            print_host: address.into(),
            printer_model: model.into(),
            has_key: key.is_some(),
            ..Device::default()
        };
        lock(&self.session.hosts.kept)
            .put(&model_key(model, ""), device)
            .unwrap();
        id
    }

    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let answer = self.session.call(name, &args);
        self.answers.lock().unwrap().push(match &answer {
            Ok(value) => value.to_string(),
            Err(error) => error.clone(),
        });
        answer
    }

    fn rows(&self) -> Vec<Value> {
        self.call("all_printers", json!({})).unwrap()["printers"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn row(&self, id: &str) -> Value {
        self.rows()
            .into_iter()
            .find(|row| row["row"] == id)
            .unwrap()
    }

    fn until(&self, id: &str, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let row = self.row(id);
            if ready(&row) {
                return row;
            }
            assert!(
                Instant::now() < deadline,
                "waited too long for {what}: {row}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn never_said(&self, secret: &str) {
        let answers = self.answers.lock().unwrap();
        assert!(!answers.is_empty());
        for answer in answers.iter() {
            assert!(!answer.contains(secret), "{answer}");
        }
    }
}

fn print(state: &Mutex<U1State>, file: &str) {
    let mut u1 = state.lock().unwrap();
    u1.files = vec![(file.into(), 1000)];
    u1.printing = Some(file.into());
    u1.state = "printing".into();
    u1.polls = 0;
}

/// A U1 that prints for as long as it is asked.
fn printing(file: &str, key: Option<&'static str>) -> (Printer, Arc<Mutex<U1State>>) {
    let (printer, state) = u1(U1Setup {
        key,
        steps: 100_000,
        ..U1Setup::default()
    });
    print(&state, file);
    (printer, state)
}

fn answered(row: &Value) -> bool {
    row["answer"].is_object()
}

#[test]
fn one_that_does_not_answer_holds_up_none_of_the_others() {
    let shop = Shop::new();
    assert!(shop.rows().is_empty());
    let silent: Vec<Silent> = (0..6).map(|_| Silent::start()).collect();
    let dead: Vec<String> = silent
        .iter()
        .enumerate()
        .map(|(n, s)| {
            shop.add(
                U1,
                &format!("Dead {n}"),
                &format!("127.0.0.1:{}", s.port),
                None,
            )
        })
        .collect();
    let (left, _left) = printing("left.gcode", None);
    let left = (shop.add(U1, "Left bay", &left.address(), None), left);
    let (octo, _octo) = octoprint(OCTO_KEY);
    let octo = (
        shop.add("MyKlipper", "Octo", &octo.address(), Some(OCTO_KEY)),
        octo,
    );

    let start = Instant::now();
    let first = shop.rows();
    assert_eq!(first.len(), 8, "every model's");
    assert!(first.iter().all(|row| row["answer"].is_null()));
    let row = shop.until(&left.0, "the U1", answered);
    assert_eq!(row["name"], "Left bay");
    assert_eq!(row["model"], U1);
    assert_eq!(row["answer"]["reading"]["state"], "printing");
    assert_eq!(row["answer"]["reading"]["file"], "left.gcode");
    assert!(
        row["answer"]["reading"]["heaters"]
            .as_array()
            .unwrap()
            .len()
            >= 5
    );
    let row = shop.until(&octo.0, "the OctoPrint", answered);
    assert!(row["answer"]["reading"].is_object(), "{row}");
    assert!(
        start.elapsed() < Duration::from_secs(6),
        "held up for {:?}",
        start.elapsed()
    );
    assert!(dead.iter().all(|id| shop.row(id)["answer"].is_null()));
    shop.never_said(OCTO_KEY);
}

#[test]
fn a_printer_is_asked_only_while_it_is_looked_at_and_left_alone_when_it_is_off() {
    let shop = Shop::new();
    let (left, state) = printing("left.gcode", None);
    let id = shop.add(U1, "Left bay", &left.address(), None);
    shop.until(&id, "the U1", answered);
    // The page is left: nothing more is asked.
    let asked = left.asked().len();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(left.asked().len(), asked);
    // Looked at again and again, an answer still fresh is not asked for.
    for _ in 0..20 {
        shop.rows();
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(left.asked().len(), asked);
    // Once it is old, it is.
    print(&state, "next.gcode");
    shop.until(&id, "the next file", |row| {
        row["answer"]["reading"]["file"] == "next.gcode"
    });

    // One that refuses is offline, with why, and not asked at every look.
    let gone = {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        taken.local_addr().unwrap().port()
    };
    let off = shop.add(U1, "Garage", &format!("127.0.0.1:{gone}"), None);
    let row = shop.until(&off, "the refusal", answered);
    assert_eq!(row["answer"]["online"], false);
    assert_ne!(row["answer"]["error"], "");
    shop.rows();
    assert!(
        lock(&shop.session.devices.board)[&off].asked.is_none(),
        "left alone for a while"
    );

    // Taken out of the list: gone, and forgotten.
    lock(&shop.session.hosts.kept).remove(&off).unwrap();
    assert_eq!(shop.rows().len(), 1);
    assert!(!lock(&shop.session.devices.board).contains_key(&off));
}

#[test]
fn pause_resume_and_stop_reach_the_printer_meant_whatever_the_project() {
    let shop = Shop::new();
    let (left, left_state) = printing("left.gcode", None);
    let (right, _right_state) = printing("right.gcode", Some(RIGHT_KEY));
    let _left_id = shop.add(U1, "Left bay", &left.address(), None);
    let right_id = shop.add(U1, "Right bay", &right.address(), Some(RIGHT_KEY));
    let posts = |printer: &Printer| -> Vec<String> {
        printer
            .asked()
            .into_iter()
            .filter(|asked| asked.starts_with("POST"))
            .collect()
    };

    // Asked first; nothing is sent until the person agrees.
    let asked = shop
        .call(
            "device_command",
            json!({ "row": right_id, "action": "pause" }),
        )
        .unwrap();
    assert_eq!(asked["confirm"]["title"], "Pause");
    assert!(asked["confirm"].to_string().contains("Right bay"));
    assert!(posts(&right).is_empty());
    for action in ["pause", "resume", "stop"] {
        let before = posts(&right).len();
        shop.call(
            "device_command",
            json!({ "row": right_id, "action": action, "confirmed": true }),
        )
        .unwrap_or_else(|error| panic!("{action}: {error}"));
        assert_eq!(posts(&right).len(), before + 1, "{action}");
    }
    // Shown at once: what it said before the command is not taken for new.
    let row = shop.row(&right_id);
    assert_eq!(row["waiting"], true);
    shop.until(&right_id, "the stop shown", |row| {
        row["waiting"] == false && row["answer"]["reading"]["state"] == "cancelled"
    });
    assert!(posts(&left).is_empty());
    assert_eq!(
        left_state.lock().unwrap().printing.as_deref(),
        Some("left.gcode")
    );
    // One no longer there is refused, never another in its place.
    let said = shop
        .call(
            "device_command",
            json!({ "row": "d000", "action": "stop", "confirmed": true }),
        )
        .unwrap_err();
    assert!(said.contains("not in the list"), "{said}");
    let said = shop
        .call(
            "device_command",
            json!({ "row": "bambu:01P00A000000000", "action": "stop", "confirmed": true }),
        )
        .unwrap_err();
    assert!(said.contains("no such printer"), "{said}");
    assert!(posts(&left).is_empty());
    shop.never_said(RIGHT_KEY);
}
