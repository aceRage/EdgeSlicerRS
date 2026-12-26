use std::path::Path;
use std::sync::Arc;

use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A block 30 by 24 mm whose top rises 1.8 mm from one side to the other.
fn sloped(dir: &Path) -> String {
    let corner = |i: usize| -> [f32; 3] {
        let x = if i & 1 == 1 { 30.0 } else { 0.0 };
        let y = if i & 2 == 2 { 24.0 } else { 0.0 };
        [x, y, if i & 4 == 0 { 0.0 } else { 5.0 + x * 0.06 }]
    };
    let faces = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&(faces.len() as u32).to_le_bytes());
    for face in faces {
        bytes.extend_from_slice(&[0u8; 12]);
        for value in face.map(corner).as_flattened() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[0u8; 2]);
    }
    let path = dir.join("sloped.stl");
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into_owned()
}

const U1: [&str; 4] = [
    "Snapmaker",
    "Snapmaker U1 (0.4 nozzle)",
    "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
    "Snapmaker PLA @U1",
];
const X1C: [&str; 4] = [
    "BBL",
    "Bambu Lab X1 Carbon 0.4 nozzle",
    "0.20mm Standard @BBL X1C",
    "Bambu PLA Basic @BBL X1C",
];

/// That block on a printer, by its vendor, preset, process and filament,
/// with curved tops on.
fn project(session: &Arc<Session>, dir: &Path, on: [&str; 4]) -> u64 {
    let project = ask(session, "project_open", json!({ "path": sloped(dir) }))["id"]
        .as_u64()
        .unwrap();
    let [vendor, machine, process, filament] = on;
    ask(
        session,
        "project_set",
        json!({
            "project": project, "source": "presets", "vendor": vendor,
            "machine": machine, "process": process,
            "filaments": [filament], "initial": true,
        }),
    );
    set(
        session,
        project,
        "process",
        "curved_tops_enabled",
        true.into(),
    );
    project
}

fn set(session: &Arc<Session>, project: u64, kind: &str, key: &str, value: Value) {
    let args = json!({ "project": project, "kind": kind, "key": key, "value": value });
    ask(session, "settings_set", args);
}

/// What the finished slice says of the curved tops.
fn sliced(session: &Arc<Session>, project: u64) -> String {
    ask(session, "slice", json!({ "project": project }));
    loop {
        let status = ask(session, "status", json!({ "project": project }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let summary = ask(session, "summary", json!({ "project": project }));
    let gaps = summary["gaps"].to_string();
    assert!(!gaps.contains("Curved tops"), "{gaps}");
    let remarks = summary["remarks"].to_string();
    assert!(!remarks.contains(".."), "{remarks}");
    remarks
}

/// The U1's head is an estimate: nothing is sliced with curved tops until
/// that is accepted, once, for these values; the answer is there again the
/// next time the app runs.
#[test]
fn a_head_no_curved_print_has_checked_is_accepted_once() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings");
    let run = || Arc::new(Session::with_settings(None, Some(settings.clone())));
    let session = run();
    let id = project(&session, dir.path(), U1);
    let this = json!({ "project": id });
    let risk = ask(&session, "curved_tops_risk", this.clone());
    let text = risk["text"].as_str().unwrap();
    assert!(
        text.contains(
            "The print head clearance for Snapmaker U1 (0.4 nozzle) is an EdgeSlicer estimate \
             and has not been checked on a real print."
        ),
        "{text}"
    );
    assert!(!text.contains('%'), "{text}");
    assert_eq!(session.call("slice", &this).unwrap_err(), text);
    // Only what was asked about is accepted.
    let other = json!({ "project": id, "key": "another head" });
    assert!(session.call("curved_tops_accept", &other).is_err());

    let answer = json!({ "project": id, "key": risk["key"] });
    ask(&session, "curved_tops_accept", answer);
    assert_eq!(ask(&session, "curved_tops_risk", this.clone()), Value::Null);
    assert!(sliced(&session, id).contains("(risk accepted)"));

    // Values of one's own are asked about for themselves.
    set(
        &session,
        id,
        "printer",
        "head_nozzle_protrusion",
        "3".into(),
    );
    let own = ask(&session, "curved_tops_risk", this);
    let text = own["text"].as_str().unwrap();
    assert!(text.contains("your own values from the printer settings"));
    assert_ne!(own["key"], risk["key"]);

    let session = run();
    let id = project(&session, dir.path(), U1);
    let risk = ask(&session, "curved_tops_risk", json!({ "project": id }));
    assert_eq!(risk, Value::Null);
}

/// Nothing is asked for a head a curved print has checked, nor without
/// curved tops.
#[test]
fn nothing_is_asked_where_nothing_is_risked() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let x1c = project(&session, dir.path(), X1C);
    let risk = ask(&session, "curved_tops_risk", json!({ "project": x1c }));
    assert_eq!(risk, Value::Null);
    assert!(sliced(&session, x1c).contains("3 curved layers"));

    let u1 = project(&session, dir.path(), U1);
    set(&session, u1, "process", "curved_tops_enabled", false.into());
    let risk = ask(&session, "curved_tops_risk", json!({ "project": u1 }));
    assert_eq!(risk, Value::Null);
}
