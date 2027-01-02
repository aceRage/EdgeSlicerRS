//! A multiACE print from the check to what became of it, through the session,
//! against a printer that is a mock on 127.0.0.1. What matters most is what is
//! *not* sent: `starts` counts the requests that would start a print.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::super::Session;
use crate::hosts::mock::{Got, Printer};

const MACHINE: &str = "Snapmaker U1 (0.4 nozzle) multiACE";

/// What the mock printer says, changeable while it runs.
struct Says {
    version: &'static str,
    live: Value,
    state: Value,
    report: (u16, Value),
    /// Null: no answer in time.
    start: (u16, Value),
    /// The last one stays.
    status: Vec<(u16, Value)>,
}

struct Bench {
    session: Arc<Session>,
    printer: Printer,
    says: Arc<Mutex<Says>>,
    _dir: tempfile::TempDir,
}

/// Two filaments of one kind, on T0 and T4; heads of 0.4 mm but the fourth.
fn says(material: &str) -> Says {
    let slot = |ace: u8, slot: u8, material: &str, color: &str| json!({ "ace": ace, "slot": slot, "material": material, "color": color });
    let target = |ace: u8, slot: u8, material: &str| json!({ "id": format!("slot-{ace}-{slot}"), "kind": "ace", "head": slot, "ace": ace, "slot": slot, "material": material });
    Says {
        version: "1.97",
        live: json!({
            "live_slots": [
                slot(0, 0, material, "#ff8800"), slot(1, 0, material, "#000080"),
                slot(0, 1, "TPU", "#00ff00"), slot(1, 3, material, "#ffffff"),
            ],
            "head_ctx": {
                "mode": "multi", "manual_heads": [], "ace_heads": [0, 1, 2, 3],
                "head_nozzles": { "0": 0.4, "1": 0.4, "2": 0.4, "3": 0.6 },
                "connected_aces": [0, 1],
            },
        }),
        state: json!({ "display_index_base": 1, "printer_state": "idle", "aces": [
            { "idx": 0, "connected": true, "slots": [] }, { "idx": 1, "connected": true, "slots": [] },
        ] }),
        report: (
            200,
            json!({
                "token": "0123456789abcdef0123456789abcdef", "head_mode": true,
                "slicer_colors": [{ "t": 0 }, { "t": 4 }],
                "targets": [target(0, 0, material), target(1, 0, material), target(0, 1, "TPU"), target(1, 3, material)],
                "plans": { "loadout": { "mapping": [
                    { "t": 0, "target_id": "slot-0-0" }, { "t": 4, "target_id": "slot-1-0" },
                ] } },
            }),
        ),
        start: (200, json!({ "job_id": "ab12" })),
        status: vec![
            (
                200,
                json!({ "stage": "rewrite", "percent": 40, "done": false }),
            ),
            (
                200,
                json!({ "stage": "done", "percent": 100, "done": true }),
            ),
        ],
    }
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::with_settings(None, Some(dir.path().to_owned()));
        session.hosts.timeouts = crate::hosts::Timeouts {
            connect: Duration::from_secs(2),
            ask: Duration::from_millis(400),
            start: Duration::from_millis(400),
            ..crate::hosts::Timeouts::default()
        };
        let session = Arc::new(session);
        let ask = |name: &str, args: Value| {
            (session.call(name, &args)).unwrap_or_else(|error| panic!("{name} {args}: {error}"))
        };
        let part = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data/support_corpus/twopart_groups.3mf");
        ask("project_open", json!({ "path": part }));
        let presets = ask(
            "presets",
            json!({ "vendor": "Snapmaker", "machine": MACHINE }),
        );
        ask(
            "project_set",
            json!({
                "source": "presets", "vendor": "Snapmaker", "machine": MACHINE,
                "process": presets["processes"][0],
                "filaments": vec![presets["filaments"][0].clone(); 5], "initial": true,
            }),
        );
        let object = ask("scene", json!({}))["objects"][0].clone();
        ask(
            "scene_edit",
            json!({ "op": "part_filament", "object": object["id"],
                "parts": [object["part_list"][0]["id"]], "filament": 5 }),
        );
        ask("slice", json!({}));
        while ask("status", json!({}))["state"] == "slicing" {
            std::thread::sleep(Duration::from_millis(5));
        }
        let kind = {
            let (done, _) = session.done(&json!({})).unwrap();
            super::file_filaments(&done.sliced)[0].filament_type.clone()
        };
        let says = Arc::new(Mutex::new(says(&kind)));
        let told = says.clone();
        let printer = Printer::start(
            Box::new(move |got: &Got, _: &[Got]| {
                let mut says = told.lock().unwrap();
                let path = got.url.strip_prefix("/multiace/api/").unwrap_or_default();
                let (status, body) = match (got.method.as_str(), path) {
                    ("GET", "version") => (200, json!({ "version": says.version })),
                    ("GET", "preflight/livedata") => (200, says.live.clone()),
                    ("GET", "state") => (200, says.state.clone()),
                    ("POST", "preflight") => says.report.clone(),
                    ("POST", "preflight/print") => {
                        let answer = says.start.clone();
                        drop(says);
                        if answer.1.is_null() {
                            std::thread::sleep(Duration::from_millis(900));
                        }
                        answer
                    }
                    ("GET", "preflight/print/status?job_id=ab12") => match says.status.len() {
                        1 => says.status[0].clone(),
                        _ => says.status.remove(0),
                    },
                    _ => (404, json!({})),
                };
                (status, body.to_string())
            }),
            None,
        );
        Self {
            session,
            printer,
            says,
            _dir: dir,
        }
    }

    fn says(&self, change: impl FnOnce(&mut Says)) {
        change(&mut self.says.lock().unwrap());
    }

    fn call(&self, name: &str, args: Value) -> Value {
        (self.session.call(name, &args)).unwrap_or_else(|error| panic!("{name} {args}: {error}"))
    }

    fn review(&self) -> Value {
        self.call(
            "multiace_review",
            json!({ "name": "part", "address": self.printer.address() }),
        )
    }

    /// Asked, then confirmed.
    fn start(&self, review: &Value, assignment: Value) -> Value {
        let mut args = json!({ "review": review["review"], "assignment": assignment });
        let asked = self.call("multiace_start", args.clone());
        assert!(asked["confirm"].is_object(), "{asked}");
        args["confirmed"] = json!(true);
        self.call("multiace_start", args)
    }

    fn became(&self, started: &Value) -> Value {
        for _ in 0..2000 {
            let now = self.call("multiace_became", json!({ "run": started["run"] }));
            if now["state"] != "working" {
                return now;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the start never ended");
    }

    fn starts(&self) -> usize {
        (self.printer.asked().iter())
            .filter(|asked| *asked == "POST /multiace/api/preflight/print")
            .count()
    }

    fn history(&self) -> Vec<Value> {
        let history = self.call("print_history", json!({}));
        history["entries"].as_array().unwrap().clone()
    }
}

fn proposed() -> Value {
    json!({ "0": "slot-0-0", "4": "slot-1-0" })
}

#[test]
fn a_print_is_checked_confirmed_and_started_once() {
    let bench = Bench::new();
    bench.session.keeps_copies();
    let review = bench.review();
    assert_eq!(review["file"], "part.gcode", "{review}");
    assert_eq!(review["notes"], json!([]));
    let filaments = review["filaments"].as_array().unwrap();
    let of = |key: &str| filaments.iter().map(|one| &one[key]).collect::<Vec<_>>();
    assert_eq!(of("number"), [1, 5]);
    assert_eq!(of("target"), ["slot-0-0", "slot-1-0"]);
    assert_eq!(of("why"), [&Value::Null, &Value::Null]);
    // The TPU, and the head with the other nozzle.
    let refused = filaments[0]["refused"].as_object().unwrap();
    assert_eq!(refused.keys().collect::<Vec<_>>(), ["slot-0-1", "slot-1-3"]);
    assert!(
        refused["slot-1-3"]
            .as_str()
            .unwrap()
            .starts_with("Head 4 has a 0.6 mm nozzle")
    );
    let form = bench.printer.got()[3].form();
    assert!(String::from_utf8_lossy(&form[0].2).contains("\nT4\n"));

    // The question names the printer, the file and every spool; it is no start.
    let args = json!({ "review": review["review"], "assignment": proposed() });
    let asked = bench.call("multiace_start", args);
    let lines = asked["confirm"]["lines"].as_array().unwrap();
    let said = |at: usize| lines[at].as_str().unwrap();
    assert!(said(0).contains(MACHINE) && said(0).contains("127.0.0.1"));
    assert_eq!(said(1), "File: part.gcode");
    assert!(
        said(2).starts_with("Filament 1 (") && said(2).contains("MMU 1, slot 1"),
        "{lines:?}"
    );
    assert!(
        said(3).starts_with("Filament 5 (") && said(3).contains("MMU 2, slot 1"),
        "{lines:?}"
    );
    assert_eq!((bench.starts(), bench.history().len()), (0, 0));

    bench.says(|says| says.status.insert(0, (500, json!({}))));
    let started = bench.start(&review, proposed());
    // The printer is printing by the time it is asked what became of it.
    bench.says(|says| says.state["printer_state"] = json!("printing"));
    let became = bench.became(&started);
    assert_eq!(
        (&became["state"], &became["said"]),
        (&json!("started"), &json!("The printer is printing."))
    );
    assert_eq!(bench.history()[0]["action"], "sent_started");
    let sends = bench.session.sends();
    assert_eq!(sends.len(), 1);
    let (entry, copy) = &sends[0];
    assert_eq!(
        (&*entry.connection, &*entry.printer),
        ("multiace", "multiACE")
    );
    assert_eq!(copy.as_ref(), Some(&form[0].2), "what multiACE was given");

    // The review is used up: the same words again start nothing.
    let args = json!({ "review": review["review"], "assignment": proposed(), "confirmed": true });
    let again = bench.call("multiace_start", args);
    assert_eq!(again["again"], true, "{again}");
    assert_eq!(bench.starts(), 1);
}

#[test]
fn only_what_was_asked_about_can_be_confirmed() {
    let bench = Bench::new();
    let review = bench.review();
    let args = |assignment: Value, confirmed: bool| json!({ "review": review["review"], "assignment": assignment, "confirmed": confirmed });
    let refused = |args: Value| bench.session.call("multiace_start", &args).unwrap_err();
    let other = json!({ "0": "slot-1-0", "4": "slot-0-0" });
    let not_asked = "This is not the assignment that was asked about.";
    assert_eq!(refused(args(proposed(), true)), not_asked);
    bench.call("multiace_start", args(proposed(), false));
    assert_eq!(refused(args(other.clone(), true)), not_asked);
    // That took the question back, too.
    assert_eq!(refused(args(proposed(), true)), not_asked);
    assert_eq!(bench.starts(), 0);

    let started = bench.start(&review, other);
    bench.became(&started);
    let sent = (bench.printer.got().into_iter())
        .find(|got| got.url.ends_with("/print"))
        .unwrap();
    let sent: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(
        sent["head_assignment"],
        json!({ "0": "slot-1-0", "4": "slot-0-0" })
    );
}

#[test]
fn an_assignment_that_does_not_fit_is_not_even_asked_about() {
    let bench = Bench::new();
    let review = bench.review();
    let said = |assignment: Value| {
        let args = json!({ "review": review["review"], "assignment": assignment });
        let answer = bench.call("multiace_start", args);
        assert_eq!(answer["confirm"], Value::Null);
        assert_eq!(answer["again"], false);
        answer["problem"].as_str().unwrap().to_owned()
    };
    assert_eq!(said(json!({ "0": "slot-0-0" })), "Filament 5 has no spool.");
    let unlike = said(json!({ "0": "slot-0-1", "4": "slot-1-0" }));
    assert!(unlike.starts_with("Filament 1: MMU 1, slot 2 holds TPU, not "));
    let nozzle = said(json!({ "0": "slot-0-0", "4": "slot-1-3" }));
    assert!(
        nozzle.starts_with(
            "Filament 5: Head 4 has a 0.6 mm nozzle; the plate was sliced for 0.4 mm."
        )
    );
    assert_eq!(bench.starts(), 0);
}

#[test]
fn what_changed_since_the_check_stops_the_start() {
    type Change = fn(&mut Says);
    // What it is, and whether the plate has to be checked again.
    let cases: [(Change, &str, bool); 7] = [
        (
            |says| says.live["live_slots"][1]["color"] = json!("#123456"),
            "Changed: MMU 2, slot 1",
            true,
        ),
        (
            |says| says.live["live_slots"][1]["material"] = json!("TPU"),
            "Changed: MMU 2, slot 1",
            true,
        ),
        (
            |says| says.live["head_ctx"]["head_nozzles"]["0"] = json!(0.6),
            "no longer as it was checked",
            true,
        ),
        (
            |says| says.state["aces"][1]["connected"] = json!(false),
            "no longer as it was checked",
            true,
        ),
        (
            |says| says.state["printer_state"] = json!("printing"),
            "The printer is not idle: printing",
            false,
        ),
        (
            |says| says.state["swap_in_progress"] = json!(true),
            "The printer is moving filament.",
            false,
        ),
        (
            |says| says.state = json!({ "aces": says.state["aces"] }),
            "does not say whether the printer is idle",
            false,
        ),
    ];
    let bench = Bench::new();
    for (change, why, again) in cases {
        let review = bench.review();
        let kind = bench.says.lock().unwrap().live["live_slots"][0]["material"].clone();
        bench.says(change);
        let stopped = bench.start(&review, proposed());
        let said = stopped["problem"].as_str().unwrap_or_default();
        assert!(said.contains(why), "{why}: {stopped}");
        assert!(said.contains("Nothing was started"), "{stopped}");
        assert_eq!(
            (&stopped["again"], &stopped["run"]),
            (&json!(again), &Value::Null)
        );
        *bench.says.lock().unwrap() = says(kind.as_str().unwrap());
    }
    assert_eq!((bench.starts(), bench.history().len()), (0, 0));
}

#[test]
fn a_lost_answer_is_not_known_and_never_tried_again() {
    let bench = Bench::new();
    bench.says(|says| says.start = (200, Value::Null));
    let review = bench.review();
    let started = bench.start(&review, proposed());
    let became = bench.became(&started);
    assert_eq!(became["state"], "unknown", "{became}");
    let said = became["said"].as_str().unwrap();
    assert!(said.starts_with("It is not known whether the print started."));
    // The plate went to the printer; that it printed is not claimed.
    assert_eq!(bench.history()[0]["action"], "uploaded");
    let args = json!({ "review": review["review"], "assignment": proposed(), "confirmed": true });
    assert_eq!(bench.call("multiace_start", args)["again"], true);
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(bench.starts(), 1);
}

#[test]
fn what_multiace_makes_of_a_start_is_told() {
    let bench = Bench::new();
    let done = |error: &str, stage: &str| {
        vec![(200, json!({ "stage": stage, "done": true, "error": error }))]
    };
    let gone = vec![(404, json!({}))];
    let cases = [
        (404, vec![], "failed", "token expired"),
        (200, done("no slot", "rewrite"), "failed", "no slot"),
        (
            200,
            done("moonraker: timed out", "upload"),
            "unknown",
            "timed out",
        ),
        (200, gone, "unknown", "no longer knows"),
        (200, vec![(500, json!({}))], "unknown", "HTTP 500"),
        // Handed over, and the printer still says "idle".
        (200, done("", "done"), "handed", "The printer says: idle"),
    ];
    for (at, (status, job, state, why)) in (1..).zip(cases) {
        bench.says(|says| {
            says.start = match status {
                200 => (200, json!({ "job_id": "ab12" })),
                _ => (status, json!({ "detail": "token expired" })),
            };
            says.status = job;
        });
        let started = bench.start(&bench.review(), proposed());
        let became = bench.became(&started);
        assert_eq!(became["state"], state, "{became}");
        assert!(became["said"].as_str().unwrap().contains(why), "{became}");
        assert_eq!(bench.starts(), at);
    }
}

#[test]
fn what_cannot_be_checked_says_so_and_sends_no_plate_to_the_old() {
    let bench = Bench::new();
    let problem = |change: fn(&mut Says)| {
        let kind = bench.says.lock().unwrap().live["live_slots"][0]["material"].clone();
        bench.says(change);
        let answer = bench.review();
        *bench.says.lock().unwrap() = says(kind.as_str().unwrap());
        assert_eq!(answer["review"], Value::Null);
        let said = answer["problem"].as_str().unwrap().to_owned();
        (said, answer["inbox"] == true)
    };
    let (said, inbox) = problem(|says| says.version = "1.27b");
    assert!(said.starts_with("multiACE 1.27b cannot be started from here") && inbox);
    let (said, inbox) = problem(|says| says.live["head_ctx"]["mode"] = json!("normal"));
    assert!(said.contains("does not feed the heads now") && !inbox);
    let uploads = |bench: &Bench| {
        let asked = bench.printer.asked();
        asked.iter().filter(|one| one.starts_with("POST")).count()
    };
    assert_eq!(uploads(&bench), 0);

    let (said, inbox) = problem(|says| {
        says.report = (
            409,
            json!({ "detail": "no slots are loaded on the printer" }),
        );
    });
    assert!(said.contains("no slots are loaded on the printer") && inbox);
    let (said, _) = problem(|says| says.report.1["head_mode"] = json!(false));
    assert!(said.contains("not one this app understands"));
    let (said, _) = problem(|says| says.report.1["slicer_colors"][1]["t"] = json!(6));
    assert!(said.contains("not one this app understands"));
    let (said, _) = problem(|says| {
        says.report.1["slicer_colors"] = json!([{ "t": 0 }]);
        says.report.1["plans"]["loadout"]["mapping"] = json!([]);
    });
    assert!(said.starts_with("multiACE read other filaments"));

    let args = json!({ "name": "part", "address": "https://x.iot.snapmaker.com" });
    let answer = bench.call("multiace_review", args);
    let said = answer["problem"].as_str().unwrap();
    assert!(said.starts_with("This is a cloud address"));
    assert_eq!(bench.starts(), 0);
}

#[test]
fn the_send_dialog_offers_the_addresses_known_and_no_cloud() {
    let bench = Bench::new();
    bench.call(
        "print_host_set",
        json!({ "host_type": "octoprint", "print_host": "http://127.0.0.1:7125" }),
    );
    let known = bench.call("print_host", json!({}));
    assert_eq!(known["multiace_addresses"], json!(["127.0.0.1"]));
    let args = json!({ "name": "part.gcode", "multiace": "x.iot.snapmaker.com" });
    let said = bench.session.call("print_send", &args).unwrap_err();
    assert!(said.starts_with("This is a cloud address"), "{said}");
    assert!(bench.printer.asked().is_empty());
}

#[test]
fn a_filament_nothing_fits_says_what_to_load() {
    let bench = Bench::new();
    bench.says(|says| {
        for at in [0, 1, 3] {
            says.live["live_slots"][at]["material"] = json!("TPU");
            says.report.1["targets"][at]["material"] = json!("TPU");
        }
        says.report.1["plans"]["loadout"]["mapping"][1]["target_id"] = Value::Null;
    });
    let review = bench.review();
    let filaments = review["filaments"].as_array().unwrap();
    assert_eq!(filaments[0]["target"], Value::Null);
    assert!(filaments[0]["why"].as_str().unwrap().contains("holds TPU"));
    assert_eq!(filaments[1]["why"], "multiACE found no spool for it.");
    let missing = filaments[1]["missing"].as_str().unwrap();
    assert!(missing.starts_with("No loaded spool fits filament 5: load "));
}
