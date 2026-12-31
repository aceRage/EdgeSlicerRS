//! The table of a filament's values for particular nozzles: what it says,
//! what it refuses, and the values on their way through the changes listed,
//! a preset saved, two compared and a project.

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use super::for_nozzles::TEXT;
use crate::api::Session;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    (session.call(name, &args)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Two parts on the U1, with a folder of its own.
fn on_u1(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer");
    let profiles = json!({ "dir": reference.join("resources/profiles") });
    ask(&session, "set_profiles", profiles);
    let u1 = json!({ "vendor": "Snapmaker", "model": "Snapmaker U1" });
    ask(&session, "printers_save", json!({ "models": [u1] }));
    let model = reference.join("tests/data/support_corpus/twopart_groups.3mf");
    ask(&session, "project_open", json!({ "path": model }));
    ask(&session, "printer_select", u1);
    session
}

fn table(session: &Arc<Session>, rows: Value) -> Value {
    let args = json!({ "filament": 1, "rows": rows });
    ask(session, "filament_nozzle_table", args)
}

fn set(session: &Arc<Session>, text: &Value) -> Value {
    let args = json!({ "kind": "filament", "filament": 1, "key": TEXT, "value": text });
    ask(session, "settings_set", args)
}

/// A line of the table.
fn row(tool: Value, size: Value, flow: Value, key: &str, value: &str) -> Value {
    json!({ "tool": tool, "size": size, "flow": flow, "key": key, "value": value })
}

const NONE: Value = Value::Null;

#[test]
fn it_says_what_a_line_can_be_for_and_what_is_wrong_with_one() {
    let dir = tempfile::tempdir().unwrap();
    let session = on_u1(dir.path());
    let empty = table(&session, NONE);
    assert_eq!((&empty["rows"], &empty["ok"]), (&json!([]), &json!(true)));
    let four = ["T1 0.4 mm", "T2 0.4 mm", "T3 0.4 mm", "T4 0.4 mm"];
    assert_eq!(empty["tools"], json!(four));
    let sizes = empty["sizes"].as_array().unwrap().iter();
    let sizes: Vec<&Value> = sizes.map(|size| &size["label"]).collect();
    assert_eq!(sizes, ["0.2 mm", "0.4 mm", "0.6 mm", "0.8 mm"]);
    let keys = |answer: &Value| -> Vec<String> {
        let keys = answer["keys"].as_array().unwrap().iter();
        keys.map(|key| key["key"].as_str().unwrap().to_owned())
            .collect()
    };
    let offered = keys(&empty);
    for key in [
        "nozzle_temperature",
        "filament_flow_ratio",
        "filament_z_hop_types",
    ] {
        assert!(offered.iter().any(|each| each == key), "{key}");
    }
    for key in [
        "filament_type",
        "filament_cost",
        "filament_start_gcode",
        TEXT,
    ] {
        assert!(!offered.iter().any(|each| each == key), "{key}");
    }

    // No two by the same name.
    let named = empty["keys"].as_array().unwrap().iter();
    let mut named: Vec<&str> = named.map(|key| key["label"].as_str().unwrap()).collect();
    let count = named.len();
    for name in [
        "Nozzle: Other layers",
        "Max fan speed threshold: Fan speed",
        "Speed: (10%, 25%)",
        "Flow ratio",
    ] {
        assert!(named.contains(&name), "{name}: {named:?}");
    }
    named.dedup();
    assert_eq!(named.len(), count, "{named:?}");

    let heat = "nozzle_temperature";
    let answer = table(
        &session,
        json!([
            row(json!(6), json!(0.5), NONE, heat, "230"),
            row(NONE, NONE, NONE, heat, "230"),
            row(NONE, json!(0.6), NONE, "", ""),
            row(NONE, json!(0.6), NONE, heat, ""),
            row(NONE, json!(0.6), NONE, heat, "2,3"),
            row(NONE, json!(0.6), NONE, "wall_loops", "2"),
            row(NONE, json!(0.6), NONE, "filament_flow_ratio", "9"),
            row(NONE, json!(0.6), NONE, heat, "231"),
            row(NONE, json!(0.6), NONE, heat, "232"),
            row(NONE, json!(0.6), json!("high_flow"), heat, "233"),
        ]),
    );
    assert_eq!(answer["ok"], false);
    let rows = answer["rows"].as_array().unwrap().iter();
    let wrong: Vec<&str> = rows
        .map(|row| row["error"].as_str().unwrap_or(""))
        .collect();
    let ratio = wrong[6];
    assert!(ratio.contains("out of range"), "{ratio}");
    assert_eq!(
        wrong,
        [
            "",
            "Choose a tool, a nozzle size or a flow type.",
            "Choose a setting.",
            "no value",
            "a value cannot contain , | or :",
            "\"wall_loops\" is not a filament value that can differ per nozzle",
            ratio,
            "",
            "Another row already sets this setting for the same nozzle.",
            "",
        ]
    );
    // What the lines name is offered, on this printer or not.
    assert_eq!(answer["tools"][5], "T6 (not on this printer)");
    assert!(
        (answer["sizes"].as_array().unwrap().iter()).any(|size| size["label"] == "0.5 mm"),
        "{answer}"
    );
    assert!(keys(&answer).iter().any(|key| key == "wall_loops"));
    // Nothing is set by asking.
    assert_eq!(table(&session, NONE)["rows"], json!([]));

    set(&session, &json!("x: a=1 | T2 0.6: filament_z_hop=0.3"));
    let kept = table(&session, NONE);
    let left_out = "\"x\": not a nozzle diameter, flow type or tool";
    assert_eq!(kept["dropped"], json!([left_out]));
    assert_eq!(kept["unused"], json!([left_out]));
    assert_eq!(kept["said"][0]["nozzles"], "T2 0.6 mm");
    assert_eq!(kept["text"], "T2 0.6: filament_z_hop=0.3");
}

#[test]
fn its_values_are_listed_saved_compared_and_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let session = on_u1(dir.path());
    let lines = json!([
        row(json!(2), NONE, NONE, "nozzle_temperature", "231"),
        row(
            NONE,
            json!(0.6),
            json!("high_flow"),
            "filament_flow_ratio",
            "0.97"
        ),
    ]);
    let text = table(&session, lines)["text"].clone();
    assert_eq!(
        text,
        "T2: nozzle_temperature=231 | 0.6 high_flow: filament_flow_ratio=0.97"
    );
    let now = || table(&session, NONE)["text"].clone();
    set(&session, &text);
    assert_eq!(now(), text);

    let filament = json!({ "kind": "filament", "filament": 1 });
    let changes = ask(&session, "preset_changes", filament.clone());
    let row = &changes["pages"][0]["groups"][0]["rows"][0];
    assert_eq!((&changes["count"], &row["key"]), (&json!(1), &json!(TEXT)));
    assert_eq!((&row["old"], &row["new"]), (&json!(""), &text));

    // In a project saved, and there again when it is opened.
    let path = dir.path().join("by nozzle.3mf");
    ask(&session, "project_save", json!({ "path": path }));
    let again = Arc::new(Session::with_settings(None, None));
    ask(&again, "project_open", json!({ "path": path }));
    assert_eq!(table(&again, NONE)["text"], text);

    let was = ask(&session, "settings", filament.clone())["name"].clone();
    let args = json!({ "kind": "filament", "filament": 1, "name": "By nozzle" });
    ask(&session, "preset_save", args);
    let shown = ask(&session, "settings", filament);
    assert_eq!(
        (&shown["name"], &shown["set"]),
        (&json!("By nozzle"), &json!({}))
    );
    assert_eq!(now(), text);
    let args = json!({ "kind": "filament", "left": was, "right": "By nozzle" });
    let compared = ask(&session, "preset_compare", args);
    let row = &compared["pages"][0]["groups"][0]["rows"][0];
    assert_eq!((&compared["count"], &row["key"]), (&json!(1), &json!(TEXT)));
    assert_eq!(row["new"], text);

    // Every line taken away, over a preset that has some.
    set(&session, &table(&session, json!([]))["text"]);
    assert_eq!(now(), "");
}
