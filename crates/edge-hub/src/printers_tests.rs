//! The board against the device library's mock printers on 127.0.0.1.

use std::sync::atomic::AtomicUsize;

use edge_devices::{
    desk::Reach,
    hosts::{Connection, Timeouts, mock},
};

use super::*;

/// Mock printers as a list: id, model, address, key.
pub(crate) struct Mocks(pub Vec<(Listed, Connection)>);

pub(crate) fn listed(
    id: &str,
    name: &str,
    model: &str,
    printer: &mock::Printer,
) -> (Listed, Connection) {
    (
        Listed {
            id: id.into(),
            name: name.into(),
            model: model.into(),
            kind: if model.contains("U1") {
                "snapmaker"
            } else {
                "printhost"
            },
            ip: "127.0.0.1".into(),
            at: "127.0.0.1".into(),
            serial: String::new(),
        },
        Connection {
            host_type: "octoprint".into(),
            print_host: printer.address(),
            printer_model: model.into(),
            ..Connection::default()
        },
    )
}

impl Printers for Mocks {
    fn list(&self) -> Vec<Listed> {
        self.0.iter().map(|(listed, _)| listed.clone()).collect()
    }

    fn found(&self, desk: &Desk, id: &str) -> Result<Option<Found>, String> {
        let (listed, connection) =
            (self.0.iter().find(|(listed, _)| listed.id == id)).ok_or("no such printer")?;
        desk.page(Reach {
            key: id.into(),
            name: listed.name.clone(),
            connection: connection.clone(),
            timeouts: Timeouts {
                connect: Duration::from_secs(2),
                ask: Duration::from_secs(4),
                ..Timeouts::default()
            },
        })
    }
}

fn setup(state: &'static str) -> mock::U1Setup {
    mock::U1Setup {
        state,
        ..mock::U1Setup::default()
    }
}

fn row_of(board: &Board, id: &str) -> Value {
    board.look(Duration::from_secs(10));
    (board.rows("/r/t").into_iter())
        .find(|row| row["id"] == id)
        .unwrap()
}

fn tell(board: &Board, id: &str, form: &[(&str, &str)]) -> Result<Value, Refused> {
    let form: Vec<(String, String)> = form
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    board.control(id, &form)
}

/// Follows a command as an app does.
fn follow(board: &Board, answer: &Value) -> Value {
    let number = answer["job"].as_u64().unwrap();
    for _ in 0..500 {
        let job = board.job(number).unwrap();
        if job["state"] != "running" {
            return job;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the command never ended");
}

#[test]
fn a_printer_is_shown_as_the_apps_read_it() {
    let (printer, state) = mock::u1(setup("printing"));
    let list = Mocks(vec![listed("a/b", "Left", "Snapmaker U1", &printer)]);
    let board = Board::start(Arc::new(list), |_| {}).unwrap();
    let row = row_of(&board, "a/b");
    assert_eq!(
        (&row["online"], &row["stale"]),
        (&json!(true), &json!(false))
    );
    for key in ["state", "status", "print_status"] {
        assert_eq!(row[key], "printing", "{key}");
    }
    assert_eq!(
        (&row["name"], &row["kind"], &row["vendor"]),
        (&json!("Left"), &json!("snapmaker"), &json!("snapmaker"))
    );
    assert_eq!(
        (&row["can_pause"], &row["can_resume"], &row["can_stop"]),
        (&json!(true), &json!(false), &json!(true))
    );
    assert_eq!(row["instance"], std::process::id());
    // The fields the apps' stand-in has.
    for key in [
        "percent",
        "left_time_s",
        "layer",
        "total_layers",
        "task",
        "job",
        "bed_temp",
        "bed_target",
        "nozzles",
        "controls",
        "toolheads",
        "age_s",
        "print_error",
    ] {
        assert!(row.get(key).is_some(), "{key}");
    }
    let heaters = row["controls"]["heaters"].as_array().unwrap();
    let ids: Vec<&str> = heaters.iter().map(|h| h["id"].as_str().unwrap()).collect();
    for id in ["bed", "nozzle0", "nozzle1", "nozzle2", "nozzle3"] {
        assert!(ids.contains(&id), "{id} of {ids:?}");
    }
    assert_eq!(row["controls"]["speed"]["kind"], "factor");
    // Nothing a phone has no need of.
    let said = row.to_string();
    assert!(!said.contains(&printer.address()) && !said.contains("apikey"));
    drop(state);
}

#[test]
fn a_phone_pauses_resumes_and_stops_as_the_reference_allows() {
    let (printer, state) = mock::u1(setup("printing"));
    let list = Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)]);
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = events.clone();
    let board = Board::start(Arc::new(list), move |news| {
        if let News::Event(event) = news {
            lock(&kept).push(event);
        }
    })
    .unwrap();
    row_of(&board, "u1");
    let refused = |form: &[(&str, &str)]| tell(&board, "u1", form).unwrap_err();
    assert_eq!(refused(&[("action", "resume")]).0, 409);
    assert_eq!(
        refused(&[("action", "stop")]),
        (400, "stop needs confirm=1".into())
    );
    assert_eq!(refused(&[("action", "jump")]).0, 400);
    assert_eq!(
        tell(&board, "u2", &[("action", "pause")]).unwrap_err().0,
        404
    );
    // Only asked whether it could be: every rule holds, and nothing is told.
    let dry = |form: &[(&str, &str)]| tell(&board, "u1", &[form, &[("dry_run", "1")]].concat());
    assert_eq!(dry(&[("action", "resume")]).unwrap_err().0, 409);
    assert_eq!(dry(&[("action", "stop")]).unwrap_err().0, 400);
    for form in [
        &[("action", "pause")][..],
        &[("action", "stop"), ("confirm", "1")],
        &[("action", "set_temp"), ("heater", "bed"), ("target", "40")],
        &[("action", "set_light"), ("on", "1")],
    ] {
        let said = dry(form).unwrap();
        assert_eq!((&said["dry_run"], said.get("job")), (&json!(true), None));
    }
    let is_untold = |u1: &mock::U1State| u1.commands.is_empty() && u1.scripts.is_empty();
    assert!(is_untold(&lock(&state)), "nothing refused was sent");

    let job = follow(&board, &tell(&board, "u1", &[("action", "pause")]).unwrap());
    assert_eq!(
        (&job["state"], &job["text"], &job["error"]),
        (&json!("done"), &json!("Paused."), &json!(""))
    );
    assert_eq!(
        (&job["kind"], &job["action"], &job["printer"]),
        (&json!("control"), &json!("pause"), &json!("u1"))
    );
    assert_eq!(refused(&[("action", "pause")]).0, 409);
    follow(
        &board,
        &tell(&board, "u1", &[("action", "resume")]).unwrap(),
    );
    follow(
        &board,
        &tell(&board, "u1", &[("action", "stop"), ("confirm", "1")]).unwrap(),
    );
    assert_eq!(lock(&state).commands.len(), 3);
    // The last command's answer brings the state behind it.
    for _ in 0..200 {
        if lock(&events).len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let kinds: Vec<Value> = lock(&events)
        .iter()
        .map(|event| event["kind"].clone())
        .collect();
    assert_eq!(kinds, ["paused", "resumed", "cancelled"]);
}

#[test]
fn what_is_set_is_checked_as_the_reference_checks_it() {
    let (printer, state) = mock::u1(setup("standby"));
    let list = Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)]);
    let board = Board::start(Arc::new(list), |_| {}).unwrap();
    row_of(&board, "u1");
    for (form, status) in [
        (&[("action", "set_temp"), ("target", "40")][..], 400),
        (
            &[("action", "set_temp"), ("heater", "lid"), ("target", "40")],
            404,
        ),
        (
            &[("action", "set_temp"), ("heater", "bed"), ("target", "4.5")],
            400,
        ),
        (
            &[("action", "set_temp"), ("heater", "bed"), ("target", "999")],
            400,
        ),
        (
            &[("action", "set_temp"), ("heater", "bed"), ("target", "60")],
            400,
        ),
        (&[("action", "set_speed"), ("value", "5000")], 400),
        (&[("action", "set_light"), ("on", "yes")], 400),
        (&[("action", "set_fan"), ("percent", "50")], 400),
        (
            &[("action", "set_fan"), ("fan", "x"), ("percent", "50")],
            404,
        ),
    ] {
        assert_eq!(tell(&board, "u1", form).unwrap_err().0, status, "{form:?}");
    }
    assert!(lock(&state).targets.values().all(|target| *target == 0.0));
    let hot = [
        ("action", "set_temp"),
        ("heater", "bed"),
        ("target", "60"),
        ("confirm", "1"),
    ];
    let job = follow(&board, &tell(&board, "u1", &hot).unwrap());
    assert_eq!(
        (&job["state"], &job["text"]),
        (&json!("done"), &json!("Set."))
    );
    assert_eq!(lock(&state).targets.get("heater_bed"), Some(&60.0));
}

#[test]
fn a_printer_that_does_not_answer_holds_up_no_other() {
    let silent = mock::Silent::start();
    let (printer, _state) = mock::u1(setup("standby"));
    let mut away = listed("off", "Off", "Snapmaker U1", &printer);
    away.1.print_host = format!("http://127.0.0.1:{}", silent.port);
    let list = Mocks(vec![away, listed("on", "On", "Snapmaker U1", &printer)]);
    let board = Board::start(Arc::new(list), |_| {}).unwrap();
    let since = Instant::now();
    let row = loop {
        let row = board.rows("").into_iter().find(|row| row["id"] == "on");
        if let Some(row) = row.filter(|row| row["online"] == true) {
            break row;
        }
        assert!(since.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(row["state"], "standby");
    let off = board
        .rows("")
        .into_iter()
        .find(|row| row["id"] == "off")
        .unwrap();
    assert_eq!(
        (&off["online"], &off["can_stop"], &off["stale"]),
        (&json!(false), &json!(false), &json!(true))
    );
    let answer = tell(&board, "off", &[("action", "stop"), ("confirm", "1")]);
    assert_eq!(answer.unwrap_err().0, 409);
}

/// The owner's rule: nothing is polled faster than needed. Counted at the
/// printer, with nobody looking.
#[test]
fn nobody_looking_a_printer_is_left_alone() {
    assert_eq!(rest(true, false, false), Duration::from_secs(30));
    assert_eq!(rest(true, true, false), Duration::from_secs(10));
    assert_eq!(rest(false, true, false), Duration::from_secs(60));
    let (printer, _state) = mock::u1(setup("standby"));
    let list = Mocks(vec![listed("u1", "Left", "Snapmaker U1", &printer)]);
    let board = Board::start(Arc::new(list), |_| {}).unwrap();
    while !board.rows("").iter().any(|row| row["online"] == true) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let before = printer.asked().len();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(printer.asked().len(), before);
}

#[test]
fn a_closed_board_asks_nothing_and_leaves_no_thread_behind() {
    struct Counted(Arc<AtomicUsize>);
    impl Printers for Counted {
        fn list(&self) -> Vec<Listed> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Vec::new()
        }
        fn found(&self, _: &Desk, _: &str) -> Result<Option<Found>, String> {
            Ok(None)
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let board = Board::start(Arc::new(Counted(count.clone())), |_| {}).unwrap();
    let held = Arc::downgrade(&board.0);
    drop(board);
    let since = Instant::now();
    while held.strong_count() > 0 {
        assert!(since.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(count.load(Ordering::SeqCst) <= 2);
}

#[test]
fn a_serial_number_is_in_no_text_of_a_printer() {
    let listed = |name: &str| Listed {
        id: "bambu-1".into(),
        name: name.into(),
        model: "P1S".into(),
        kind: "bambu",
        ip: String::new(),
        at: String::new(),
        serial: "00M00A000000001".into(),
    };
    for (name, shown) in [
        ("00m00a000000001 ", "P1S"),
        ("Shed 00M00A000000001", "Shed ********"),
        ("Shed", "Shed"),
    ] {
        assert_eq!(listed(name).shown().name, shown);
    }
    let one = listed("Shed");
    let reading = one.told_reading(Reading {
        file: "00m00a000000001_\u{e9}t\u{e9}.3mf".into(),
        message: "no answer from 00M00A000000001".into(),
        ..Reading::default()
    });
    assert_eq!(reading.file, "********_\u{e9}t\u{e9}.3mf");
    assert_eq!(reading.message, "no answer from ********");
}

#[test]
fn an_endless_text_of_a_printer_is_cut() {
    let endless = "\u{e9}".repeat(4 << 20);
    let listed = Listed {
        id: "1".into(),
        name: endless.clone(),
        model: String::new(),
        kind: "printhost",
        ip: String::new(),
        at: String::new(),
        serial: String::new(),
    }
    .shown();
    let reading = listed.told_reading(Reading {
        file: endless.clone(),
        message: endless.clone(),
        ..Reading::default()
    });
    let heater = |id: &str| device::HeaterCap {
        id: id.into(),
        label: endless.clone(),
        max: 100.0,
        settable: true,
    };
    let fan = |id: &str| device::FanCap {
        id: id.into(),
        label: endless.clone(),
        settable: true,
    };
    let caps = listed.told_caps(Caps {
        heaters: vec![heater("heater_bed"), heater(&endless)],
        fans: (0..99).map(|n| fan(&format!("fan{n}"))).collect(),
        ..Caps::default()
    });
    assert_eq!((caps.heaters.len(), caps.fans.len()), (1, PARTS));
    let known = Known {
        listed,
        caps: Some(caps),
        reading: Some(reading),
        online: true,
        error: String::new(),
        seen: None,
        asked: None,
        next: Instant::now(),
        question: None,
    };
    assert!(row(&known, "/r/t").to_string().len() < 8000);
}

#[test]
fn the_id_of_a_hidden_printer_needs_the_hubs_key() {
    let (hide, other) = (Hide::new("one"), Hide::new("two"));
    let id = hide.id("bambu", "00M00A000000001");
    assert_eq!(id, Hide::new("one").id("bambu", "00M00A000000001"));
    assert_ne!(id, hide.id("bambu", "00M00A000000002"));
    assert_ne!(id, other.id("bambu", "00M00A000000001"));
}

#[test]
fn an_error_names_no_address_to_a_phone() {
    for (said, told) in [
        (
            "connect to 192.168.1.20:8883 failed",
            "connect to ******** failed",
        ),
        ("no answer from 10.0.0.7.", "no answer from ********."),
        (
            "rtsps://bblp@10.0.0.7:322/live",
            "rtsps://bblp@********/live",
        ),
        ("[fe80::1]:990: refused", "[********]:990: refused"),
        (
            "error -5 at 12:30, firmware 01.07.00.00",
            "error -5 at 12:30, firmware 01.07.00.00",
        ),
        ("Die Kamera läuft nicht: abc", "Die Kamera läuft nicht: abc"),
    ] {
        assert_eq!(without_addresses(said), told);
    }
}

/// A printer whose first answer takes until the test lets it go.
#[derive(Clone)]
struct Slow {
    questions: Arc<AtomicUsize>,
    go: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
}

impl device::Device for Slow {
    fn caps(&self) -> Result<Caps, String> {
        Ok(Caps::default())
    }

    fn read(&self, _: &Caps) -> Result<Reading, String> {
        let state = match self.questions.fetch_add(1, Ordering::SeqCst) {
            0 => {
                let _ = lock(&self.go).recv_timeout(Duration::from_secs(20));
                "printing"
            }
            _ => "paused",
        };
        Ok(Reading {
            state: state.into(),
            ..Reading::default()
        })
    }

    fn command(&self, _: &Caps, _: &Command) -> Result<(), String> {
        Ok(())
    }
}

impl Printers for Slow {
    fn list(&self) -> Vec<Listed> {
        vec![Listed {
            id: "p1".into(),
            name: "Left".into(),
            model: String::new(),
            kind: "printhost",
            ip: String::new(),
            at: String::new(),
            serial: String::new(),
        }]
    }

    fn found(&self, _: &Desk, id: &str) -> Result<Option<Found>, String> {
        Ok(Some(Found {
            device: Box::new(self.clone()),
            key: id.into(),
            name: id.into(),
        }))
    }
}

#[test]
fn no_question_overtakes_another() {
    let (go, wait) = std::sync::mpsc::channel();
    let slow = Slow {
        questions: Arc::default(),
        go: Arc::new(Mutex::new(wait)),
    };
    let count = slow.questions.clone();
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = events.clone();
    let board = Board::start(Arc::new(slow), move |news| {
        if let News::Event(event) = news {
            lock(&kept).push(event["kind"].clone());
        }
    })
    .unwrap();
    while count.load(Ordering::SeqCst) == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    // What a command asks, while the board's own question is under way.
    let inner = board.0.clone();
    let second = std::thread::spawn(move || ask(&inner, "p1"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(count.load(Ordering::SeqCst), 1, "it waits");
    go.send(()).unwrap();
    second.join().unwrap();
    assert_eq!(board.rows("")[0]["state"], "paused");
    assert_eq!(*lock(&events), ["paused"]);
}
