//! multiACE's preflight: its answers understood or refused, and the one
//! request that starts a print, against a mock on 127.0.0.1.

use std::time::Duration;

use serde_json::json;

use super::super::super::mock::{Got, Printer};
use super::super::loadout::tests::{DEVICE_LIVE, DEVICE_STATE};
use super::super::loadout::{parse, reach};
use super::*;
use crate::hosts::Timeouts;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn full() -> Value {
    json!({
        "token": TOKEN, "head_mode": true, "topology": "multi",
        "slicer_colors": [{ "t": 0, "hex": "#ff8800" }, { "t": 5, "hex": "#000080" }],
        "targets": [
            { "id": "slot-0-0", "kind": "ace", "head": 0, "ace": 0, "slot": 0, "material": "pla" },
            { "id": "slot-1-3", "kind": "ace", "head": 3, "ace": 1, "slot": 3, "material": "PETG" },
            { "id": "feeder-2", "kind": "pin", "head": 2, "material": "TPU" },
        ],
        "plans": { "loadout": { "feasible": false, "mapping": [
            { "t": 0, "target_id": "slot-0-0", "tier": "exact_hex" },
            { "t": 5, "target_id": null, "tier": "no_slot" },
        ] } },
        "copies": { "0": ["slot-0-0"] },
    })
}

fn http(printer: &Printer) -> Http {
    let timeouts = Timeouts {
        start: Duration::from_millis(400),
        ask: Duration::from_millis(400),
        ..Timeouts::default()
    };
    reach(&printer.address(), "", timeouts).unwrap().1
}

fn answers(status: u16, body: &'static str) -> Printer {
    Printer::start(
        Box::new(move |_: &Got, _: &[Got]| (status, body.into())),
        None,
    )
}

#[test]
fn only_versions_with_the_targets_are_known() {
    for version in ["1.94", "1.94b", "v1.99.1", "2.00", "V2.01.1", "10.0"] {
        assert!(knows(version), "{version}");
    }
    for version in ["", "1.93", "1.27b", "0.99.8b", "1.90.2", "2", "new", "1.x"] {
        assert!(!knows(version), "{version}");
    }
}

#[test]
fn a_report_says_the_targets_and_what_each_filament_gets() {
    let report = report_of(&full()).unwrap();
    assert_eq!(report.token, TOKEN);
    assert_eq!(
        report.proposed,
        BTreeMap::from([(0, Some("slot-0-0".to_owned())), (5, None)])
    );
    let tools: Vec<_> = report
        .targets
        .iter()
        .map(|one| (one.head, one.tool, one.material.as_str()))
        .collect();
    assert_eq!(tools, [(0, 4, "PLA"), (3, 11, "PETG"), (2, 2, "TPU")]);
    assert!(report.copies);
}

#[test]
fn a_report_with_anything_odd_in_it_is_none() {
    let odd = [
        ("/token", json!("../../x")),
        ("/token", json!(null)),
        ("/head_mode", json!(false)),
        ("/targets/0/id", json!("slot-0-1")),
        ("/targets/0/slot", json!(7)),
        ("/targets/0/head", json!(4)),
        ("/targets/2/kind", json!("belt")),
        ("/targets", json!({})),
        ("/plans/loadout/mapping/0/target_id", json!("slot-3-3")),
        ("/plans/loadout/mapping/0/target_id", json!(4)),
        ("/plans/loadout/mapping/0/t", json!(9)),
        ("/plans", json!({})),
        ("/slicer_colors/0/t", json!(-1)),
    ];
    for (at, value) in odd {
        let mut report = full();
        *report.pointer_mut(at).unwrap() = value.clone();
        assert_eq!(report_of(&report), None, "{at}: {value}");
    }
}

#[test]
fn a_start_names_each_spool_and_lets_none_be_added() {
    let printer = answers(200, r#"{"job_id": "ab12", "filename": "a.gcode"}"#);
    let assignment = BTreeMap::from([(0, "slot-0-0".to_owned()), (5, "slot-1-3".to_owned())]);
    let started = start(&http(&printer), TOKEN, &assignment);
    assert_eq!(started, Start::Job("ab12".into()));
    assert_eq!(printer.asked(), ["POST /multiace/api/preflight/print"]);
    let sent: Value = serde_json::from_slice(&printer.got()[0].body).unwrap();
    assert_eq!(
        sent,
        json!({
            "token": TOKEN, "mode": "head", "head_plan": "loadout",
            "head_assignment": { "0": "slot-0-0", "5": "slot-1-3" },
            "head_copies": { "0": ["slot-0-0"], "5": ["slot-1-3"] },
        })
    );
}

#[test]
fn a_start_is_refused_or_not_known_but_never_sent_twice() {
    let refused = Start::Refused("preflight token expired or unknown".into());
    let cases: [(u16, &str, Option<Start>); 6] = [
        (
            404,
            r#"{"detail": "preflight token expired or unknown"}"#,
            Some(refused),
        ),
        (400, "", Some(Start::Refused("HTTP 400".into()))),
        // Something between broke off; the add-on may have the request.
        (502, "<html>Bad Gateway</html>", None),
        (200, "{}", None),
        (200, "not json", None),
        (200, r#"{"job_id": "../state"}"#, None),
    ];
    for (status, body, wanted) in cases {
        let printer = answers(status, body);
        let came = start(&http(&printer), TOKEN, &BTreeMap::new());
        match wanted {
            Some(wanted) => assert_eq!(came, wanted),
            None => assert!(matches!(came, Start::Unknown(_)), "{status} {body}"),
        }
        assert_eq!(printer.asked().len(), 1, "{status} {body}");
    }
}

#[test]
fn a_start_without_an_answer_is_not_known() {
    let printer = Printer::start(
        Box::new(|_: &Got, _: &[Got]| (200, r#"{"job_id": "ab12"}"#.into())),
        Some(Duration::from_millis(1500)),
    );
    let came = start(&http(&printer), TOKEN, &BTreeMap::new());
    assert!(matches!(came, Start::Unknown(_)), "{came:?}");
    std::thread::sleep(Duration::from_millis(1600));
    assert_eq!(printer.asked().len(), 1);
}

#[test]
fn a_job_is_told_by_what_the_printer_says_of_it() {
    let cases = [
        (
            r#"{"stage": "rewrite", "percent": 40, "done": false}"#,
            Job::Working(40.0, "rewrite".into()),
        ),
        (r#"{"stage": "done", "done": true}"#, Job::Done),
        (
            r#"{"stage": "apply_remap", "done": true, "error": "no slot"}"#,
            Job::Failed("no slot".into()),
        ),
        (
            r#"{"stage": "upload", "done": true, "error": "Expecting value"}"#,
            Job::Unsure("Expecting value".into()),
        ),
        (
            r#"{"done": true, "error": "moonraker: timed out"}"#,
            Job::Unsure("moonraker: timed out".into()),
        ),
    ];
    for (body, wanted) in cases {
        assert_eq!(job(&http(&answers(200, body)), "ab12"), wanted, "{body}");
    }
    assert_eq!(job(&http(&answers(404, "{}")), "ab12"), Job::Gone);
    for (status, body) in [(200, "[]"), (500, "{}")] {
        let came = job(&http(&answers(status, body)), "ab12");
        assert!(matches!(came, Job::Silent(_)), "{came:?}");
    }
}

#[test]
fn a_change_of_any_spool_feed_or_nozzle_is_seen() {
    let before = parse(DEVICE_LIVE, Some(DEVICE_STATE)).unwrap();
    let with = |live: (&str, &str), state: (&str, &str)| {
        assert!(DEVICE_LIVE.contains(live.0) && DEVICE_STATE.contains(state.0));
        let live = DEVICE_LIVE.replace(live.0, live.1);
        let now = parse(&live, Some(&DEVICE_STATE.replace(state.0, state.1))).unwrap();
        let changed = changed(&before, &now);
        (changed.tools, changed.otherwise)
    };
    let same = ("", "");
    assert_eq!(with(same, same), (vec![], false));
    // The dryer, and the printer's word for a slot, may come and go.
    assert_eq!(with(same, ("\"loading\"", "\"ready\"")), (vec![], false));
    assert_eq!(with(same, ("\"drying\"", "\"idle\"")), (vec![], false));
    assert_eq!(with(("#000080", "#00ff00"), ("#000080", "#00ff00")).0, [11]);
    assert!(with(("\"3\": 0.6", "\"3\": 0.4"), same).1);
    assert!(with(("\"multi\"", "\"head\""), same).1);
    assert!(with((r#"{"head": 2, "#, r#"{"head": 1, "#), same).1);
}

#[test]
fn only_an_idle_printer_is_idle() {
    let of = |state: &str| {
        let state = format!(r#"{{"aces": [], {state}}}"#);
        not_idle(&parse(DEVICE_LIVE, Some(&state)).unwrap())
    };
    for idle in ["idle", "ready", "Complete"] {
        assert_eq!(of(&format!(r#""printer_state": "{idle}""#)), None);
    }
    for busy in ["printing", "paused", "busy", "error", "whatever"] {
        let said = of(&format!(r#""printer_state": "{busy}""#)).unwrap();
        assert_eq!(said, format!("The printer is not idle: {busy}"));
    }
    assert!(of(r#""mode": "multi""#).is_some());
    assert!(of(r#""printer_state": "idle", "swap_in_progress": true"#).is_some());
    assert!(of(r#""printer_state": "idle", "unload_all_active": true"#).is_some());
    assert!(not_idle(&parse(DEVICE_LIVE, None).unwrap()).is_some());
}
