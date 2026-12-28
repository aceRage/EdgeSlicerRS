//! Several printers of one model ("Devices"), against mocks on 127.0.0.1:
//! every call that reaches a printer reaches the one meant.

use super::*;
use crate::hosts::mock::{Got, Printer, U1Setup, U1State, u1};

const LEFT_KEY: &str = "left-key-7741";
const RIGHT_KEY: &str = "right-key-9962";

/// A sliced project on a U1, with two U1s in its list: "Left bay", which
/// holds PLA in every toolhead, and "Right bay", which prints; each wants a
/// key of its own.
struct Farm {
    session: Arc<Session>,
    left: (Printer, Arc<Mutex<U1State>>, String),
    right: (Printer, Arc<Mutex<U1State>>, String),
    answers: Mutex<Vec<String>>,
    dir: tempfile::TempDir,
}

fn id_of(host: &Value, name: &str) -> String {
    host["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|device| device["name"] == name)
        .unwrap_or_else(|| panic!("{name}: {host}"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

impl Farm {
    fn new() -> Self {
        let (left, left_state) = u1(U1Setup {
            key: Some(LEFT_KEY),
            ..U1Setup::default()
        });
        let (right, right_state) = u1(U1Setup {
            key: Some(RIGHT_KEY),
            toolheads: vec![
                ("TPU", "FF0000FF", true),
                ("TPU", "00FF00FF", true),
                ("TPU", "0000FFFF", true),
                ("TPU", "FFFFFFFF", true),
            ],
            ..U1Setup::default()
        });
        let dir = tempfile::tempdir().unwrap();
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 1);
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        let add = |name: &str, printer: &Printer, key: &str| {
            let host = ask(
                &session,
                "print_host_set",
                json!({ "add": true, "name": name, "host_type": "octoprint",
                    "print_host": printer.address(), "apikey": key }),
            );
            id_of(&host, name)
        };
        let left_id = add("Left bay", &left, LEFT_KEY);
        let right_id = add("Right bay", &right, RIGHT_KEY);
        Farm {
            session,
            left: (left, left_state, left_id),
            right: (right, right_state, right_id),
            answers: Mutex::new(Vec::new()),
            dir,
        }
    }

    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let answer = self.session.call(name, &args);
        self.answers.lock().unwrap().push(match &answer {
            Ok(value) => format!("{name}: {value}"),
            Err(error) => format!("{name}: {error}"),
        });
        answer
    }

    fn ask(&self, name: &str, args: Value) -> Value {
        self.call(name, args.clone())
            .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
    }

    /// How many requests each printer has had since it was last asked.
    fn requests(&self) -> (usize, usize) {
        let taken = |printer: &Printer| std::mem::take(&mut *printer.got.lock().unwrap()).len();
        (taken(&self.left.0), taken(&self.right.0))
    }

    fn only_right(&self, what: &str) {
        let (left, right) = self.requests();
        assert!(left == 0 && right > 0, "{what}: {left} left, {right} right");
    }

    fn only_left(&self, what: &str) {
        let (left, right) = self.requests();
        assert!(left > 0 && right == 0, "{what}: {left} left, {right} right");
    }
}

#[test]
fn every_call_reaches_the_device_meant() {
    let farm = Farm::new();
    let right = json!({ "device": farm.right.2 });
    let with = |more: Value| {
        let mut args = right.clone();
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    };
    farm.requests();

    // Named: that one, whichever is in force (the first, nothing sent yet).
    let host = farm.ask("print_host", json!({}));
    assert_eq!(host["target"], "Left bay");
    assert_eq!(host["devices"].as_array().unwrap().len(), 2);
    assert_eq!(farm.requests(), (0, 0), "nothing is asked of a printer");
    farm.ask("print_host_test", right.clone());
    farm.only_right("test");
    farm.ask("printer_files", right.clone());
    farm.only_right("files");
    farm.ask("printer_status", right.clone());
    farm.only_right("status");
    let read = farm.ask("device_read", right.clone());
    assert_eq!(read["printer"], "Right bay");
    farm.only_right("Device's state");
    let heads = farm.ask("printer_toolheads", right.clone());
    assert_eq!(heads["printer"], "Right bay");
    assert_eq!(heads["toolheads"][0]["type"], "TPU");
    farm.only_right("the toolheads");
    let sync = farm.ask("filament_sync", right.clone());
    assert_eq!(sync["toolheads"][0]["type"], "TPU");
    farm.only_right("Sync Filament Information");
    let left_heads = farm.ask("printer_toolheads", json!({ "device": farm.left.2 }));
    assert_eq!(left_heads["toolheads"][0]["type"], "PLA");
    farm.only_left("the toolheads");

    // A file on it, asked about and deleted; the plan of one printer does
    // not start the other.
    farm.right.1.lock().unwrap().files = vec![("a.gcode".into(), 10)];
    farm.left.1.lock().unwrap().files = vec![("a.gcode".into(), 10)];
    farm.ask("printer_file_check", with(json!({ "name": "a.gcode" })));
    farm.only_right("the check before a start");
    let said = farm
        .call(
            "printer_file_print",
            json!({ "device": farm.left.2, "name": "a.gcode" }),
        )
        .unwrap_err();
    assert_eq!(said, "Confirm the print first.");
    assert_eq!(farm.requests(), (0, 0));
    farm.ask("printer_file_print", with(json!({ "name": "a.gcode" })));
    farm.only_right("a start");
    assert!(farm.left.1.lock().unwrap().printing.is_none());
    assert_eq!(
        farm.right.1.lock().unwrap().printing.as_deref(),
        Some("a.gcode")
    );

    // A command: asked by the device's name, and sent to it alone.
    let asked = farm.ask("device_command", with(json!({ "action": "pause" })));
    assert!(asked["confirm"].is_object(), "{asked}");
    farm.ask(
        "device_command",
        with(json!({ "action": "pause", "confirmed": true })),
    );
    farm.only_right("a command");

    // Picked in Device: every call that names none goes there from then on,
    // also after a restart.
    farm.ask("print_host_pick", right.clone());
    assert_eq!(farm.ask("print_host", json!({}))["target"], "Right bay");
    assert_eq!(farm.requests(), (0, 0));
    farm.ask("printer_files", json!({}));
    farm.ask("filament_sync", json!({}));
    farm.only_right("the one picked");
    let kept = crate::hosts::kept::Kept::open(Some(farm.dir.path().to_owned()));
    assert_eq!(
        kept.last_used("Snapmaker U1").unwrap().id,
        farm.right.2,
        "kept between runs"
    );

    // One that is not in the list is refused, never another in its place.
    farm.ask("print_host_set", with(json!({ "forget": true })));
    for (name, args) in [
        ("print_send", json!({ "name": "x.gcode", "start": true })),
        ("printer_file_delete", json!({ "name": "a.gcode" })),
        (
            "device_command",
            json!({ "action": "stop", "confirmed": true }),
        ),
        ("print_host_pick", json!({})),
        ("filament_sync", json!({})),
    ] {
        let said = farm.call(name, with(args)).unwrap_err();
        assert!(said.contains("not in the list"), "{name}: {said}");
    }
    assert_eq!(farm.requests(), (0, 0));

    let answers = farm.answers.lock().unwrap();
    for answer in answers.iter() {
        assert!(
            !answer.contains(LEFT_KEY) && !answer.contains(RIGHT_KEY),
            "{answer}"
        );
    }
    // Nor does the plain list; the store has the one still there.
    let plain = std::fs::read_to_string(farm.dir.path().join("print_host_devices.json")).unwrap();
    assert!(!plain.contains(LEFT_KEY), "{plain}");
    let secrets = crate::secrets::read_file(&farm.dir.path().join(crate::secrets::FILE)).unwrap();
    assert_eq!(
        secrets.values().collect::<Vec<_>>(),
        [LEFT_KEY],
        "a removed device's key is forgotten"
    );
}

/// A job is made for one device: picking, editing or removing it after does
/// not send it anywhere else.
#[test]
fn a_queued_job_keeps_its_device() {
    // A slow first printer holds the queue up.
    let slow = Printer::start(
        Box::new(|got: &Got, _: &[Got]| match got.url.as_str() {
            "/server/info" => (200, json!({ "result": {} }).to_string()),
            "/access/info" => (
                200,
                json!({ "result": { "login_required": false } }).to_string(),
            ),
            _ => (201, json!({ "result": {} }).to_string()),
        }),
        Some(std::time::Duration::from_millis(250)),
    );
    let farm = Farm::new();
    let host = farm.ask(
        "print_host_set",
        json!({ "add": true, "name": "Slow", "print_host": slow.address() }),
    );
    let slow_id = id_of(&host, "Slow");
    farm.requests();
    farm.ask(
        "print_send",
        json!({ "device": slow_id, "name": "one.gcode" }),
    );
    let sent = farm.ask(
        "print_send",
        json!({ "device": farm.right.2, "name": "two.gcode" }),
    );
    let job = sent["queue"]["jobs"][1].clone();
    assert_eq!(job["said"], "Queued", "{job}");
    assert_eq!(job["device"], farm.right.2);
    assert_eq!(job["printer"], "Right bay");
    // The last sent to is the next one offered.
    assert_eq!(farm.ask("print_host", json!({}))["target"], "Right bay");

    // Now the other is picked, and the job's own pointed elsewhere, then
    // removed.
    farm.ask("print_host_pick", json!({ "device": farm.left.2 }));
    farm.ask(
        "print_host_set",
        json!({ "device": farm.right.2, "print_host": "127.0.0.1:9", "apikey": null }),
    );
    farm.ask(
        "print_host_set",
        json!({ "device": farm.right.2, "forget": true }),
    );
    let queue = queue_done(&farm.session);
    assert_eq!(queue["jobs"][1]["said"], "Completed", "{queue}");
    let files = |state: &Mutex<U1State>| -> Vec<String> {
        (state.lock().unwrap().files.iter())
            .map(|(name, _)| name.clone())
            .collect()
    };
    assert_eq!(files(&farm.right.1), ["two.gcode"]);
    assert!(files(&farm.left.1).is_empty());
    assert!(
        farm.right
            .0
            .got()
            .iter()
            .any(|got| got.header("X-Api-Key") == Some(RIGHT_KEY))
    );
}

/// What an older build kept is there without a word: its address, its key
/// (moved to the store when first needed), its preset's own printer.
#[test]
fn a_connection_kept_before_carries_over() {
    let (printer, _) = u1(U1Setup {
        key: Some(LEFT_KEY),
        ..U1Setup::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let old_secrets = dir.path().join("print_host_secrets.json");
    std::fs::write(
        dir.path().join("print_hosts.json"),
        json!({ "version": 1, "printers": [{ "printer": MACHINE, "host_type": "octoprint",
            "print_host": printer.address(), "print_host_webui": "", "printhost_cafile": "" }] })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        &old_secrets,
        json!({ MACHINE: { "printhost_apikey": LEFT_KEY } }).to_string(),
    )
    .unwrap();
    let start = || {
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 1);
        session
    };
    let session = start();
    let host = ask(&session, "print_host", json!({}));
    assert_eq!(host["from"], "kept");
    assert_eq!(host["target"], MACHINE);
    assert_eq!(host["connection"]["print_host"], printer.address());
    assert_eq!(host["connection"]["has_api_key"], true);
    assert_eq!(host["can_send"], true);
    // Looked at, not needed: the key is where it was.
    assert!(old_secrets.exists());
    assert_eq!(
        ask(&session, "print_host_test", json!({}))["ok"],
        true,
        "the printer takes the key"
    );
    assert!(!old_secrets.exists());
    let session = start();
    assert_eq!(ask(&session, "print_host_test", json!({}))["ok"], true);
    // Edited without a word of the key, it is kept; a list of one.
    let host = ask(&session, "print_host_set", json!({ "name": "Left bay" }));
    assert_eq!(host["target"], "Left bay");
    assert_eq!(host["devices"].as_array().unwrap().len(), 1);
    assert_eq!(ask(&session, "print_host_test", json!({}))["ok"], true);
    let host = ask(&session, "print_host_set", json!({ "apikey": null }));
    assert_eq!(host["connection"]["has_api_key"], false);
    assert_eq!(ask(&session, "print_host_test", json!({}))["ok"], false);
}

/// The reference's own form for a printer behind a proxy
/// (`https://username:password@your-octopi-address/`): the password goes to
/// the printer and is never answered.
#[test]
fn a_password_in_an_address_is_a_secret_too() {
    const PASSWORD: &str = "pass-word-55";
    let basic = format!(
        "Basic {}",
        crate::hosts::base64(format!("anna:{PASSWORD}").as_bytes())
    );
    let wanted = basic.clone();
    let printer = Printer::start(
        Box::new(move |got: &Got, _: &[Got]| {
            if got.header("Authorization") != Some(&wanted) {
                return (401, "{}".into());
            }
            (
                200,
                json!({ "result": { "login_required": false } }).to_string(),
            )
        }),
        None,
    );
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
    let id = open(&session, SMALL);
    choose_presets(&session, id, 1);
    let host = ask(
        &session,
        "print_host_set",
        json!({ "print_host": format!("http://anna:{PASSWORD}@{}", printer.address()) }),
    );
    let shown = format!("http://{}", printer.address());
    assert_eq!(host["connection"]["print_host"], shown);
    assert_eq!(host["connection"]["has_login"], true);
    assert!(!host.to_string().contains(PASSWORD), "{host}");
    let works = |args: Value| ask(&session, "print_host_test", args)["ok"] == true;
    assert!(works(json!({})));
    // The dialog gives back the address as shown: the same printer.
    assert!(works(json!({ "print_host": shown })));
    ask(
        &session,
        "print_host_set",
        json!({ "print_host": shown, "name": "Behind the proxy" }),
    );
    assert!(works(json!({})));
    // Another address does not get the password.
    let other = Printer::start(
        Box::new(|_: &Got, _: &[Got]| (200, json!({ "result": {} }).to_string())),
        None,
    );
    let host = ask(
        &session,
        "print_host_set",
        json!({ "print_host": other.address() }),
    );
    assert_eq!(host["connection"]["has_login"], false);
    ask(&session, "print_host_test", json!({}));
    assert!(
        other
            .got()
            .iter()
            .all(|got| got.header("Authorization").is_none())
    );
}
