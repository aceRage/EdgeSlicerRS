use std::path::Path;

use super::*;

const TABLE: &str = "filament_adaptive_flow_table";

/// A session that keeps its settings and presets in `dir`, with the
/// Snapmaker U1 chosen.
pub(super) fn session(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    ask(
        &session,
        "set_profiles",
        json!({ "dir": profiles.to_string_lossy() }),
    );
    ask(
        &session,
        "printers_save",
        json!({ "models": [{ "vendor": "Snapmaker", "model": "Snapmaker U1" }] }),
    );
    ask(&session, "printer_select", json!({ "initial": true }));
    session
}

pub(super) fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

pub(super) fn refused(session: &Arc<Session>, name: &str, args: Value) -> String {
    session
        .call(name, &args)
        .expect_err(&format!("{name} {args} was not refused"))
}

/// The dialog's four values.
fn typed(start: f64, end: f64, layer_height: Value) -> Value {
    json!({ "test": "max_flowrate", "start": start, "end": end, "step": 0.5, "layer_height": layer_height })
}

/// The shown project's first filament, and what is set over it.
pub(super) fn filament(session: &Arc<Session>) -> (String, Value) {
    let choices = &ask(session, "project", json!({}))["choices"];
    (
        choices["filaments"][0].as_str().unwrap().to_owned(),
        choices["filament_over"][0].clone(),
    )
}

/// A value of the person's filament preset, as its file has it.
pub(super) fn kept(dir: &Path, name: &str, key: &str) -> Value {
    let file = dir.join(format!("user/default/filament/{name}.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file:?}: {e}"));
    serde_json::from_str::<Value>(&text).unwrap()[key].clone()
}

#[test]
fn the_start_dialog_says_what_the_printer_reaches_and_checks_the_layer_height() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let plan = |args: Value| ask(&session, "max_flow_plan", args);
    let first = plan(json!({}));
    assert_eq!(first, json!({ "layer_height": "0.32", "reach": "" }));
    // The U1: 500 mm/s of a 0.7 mm line 0.08 mm high, at its PLA's flow
    // ratio.
    assert_eq!(
        plan(typed(5.0, 40.0, json!(0.08)))["reach"],
        "At 0.08 mm layers this printer reaches about 27 mm³/s. The test stops there."
    );
    let low = "At 0.08 mm layers this printer reaches about 27 mm³/s. Choose a lower start.";
    assert_eq!(plan(typed(30.0, 40.0, json!(0.08)))["reach"], low);
    let said = plan(typed(5.0, 20.0, json!(0.32)))["reach"].clone();
    assert!(said.as_str().unwrap().ends_with(" mm³/s."), "{said}");
    // Nothing for what cannot be read, or not be printed.
    for height in [json!(null), json!(0.07), json!(0.33)] {
        assert_eq!(plan(typed(5.0, 20.0, height))["reach"], "");
    }

    // As `on_start` refuses them.
    for height in [json!(null), json!(0), json!(0.07), json!(0.33)] {
        assert_eq!(
            refused(&session, "calibrate", typed(5.0, 20.0, height)),
            "The layer height must be between 0.08 and 0.32 mm."
        );
    }
    let args = typed(30.0, 40.0, json!(0.08));
    assert_eq!(refused(&session, "calibrate", args), low);
    // No test was made, so there is none to save.
    let none = ask(&session, "max_flow_tests", json!({}));
    assert_eq!(none["tests"], json!([]));
    assert!(none["none"].as_str().unwrap().starts_with("There is no"));
}

#[test]
fn a_test_that_was_made_is_kept_and_its_result_saved() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let (stock, _) = filament(&session);
    ask(&session, "calibrate", typed(5.0, 20.0, json!(0.2)));
    ask(&session, "calibrate", typed(5.0, 40.0, json!(0.08)));
    let (_, over) = filament(&session);
    let list = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    let list: Value = serde_json::from_str(&list).unwrap();
    assert_eq!(list["version"], 1);
    let newest = &list["tests"][0];
    assert_eq!(newest["filament"], stock.as_str());
    assert_eq!(newest["printer"], "Snapmaker U1 (0.4 nozzle)");
    assert_eq!(
        (
            &newest["layer_height"],
            &newest["flow_type"],
            &newest["capped"]
        ),
        (&json!(0.08), &json!("standard"), &json!(true))
    );

    let tests = ask(&session, "max_flow_tests", json!({ "slot": 1 }));
    assert_eq!(tests["tests"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&tests["test"], &tests["margin"]),
        (&json!(0), &json!("10"))
    );
    assert_eq!(tests["tests"][1]["layer_height"], "0.2");
    assert_eq!(tests["tests"][1]["goes_to"], stock.as_str());

    // The test at 0.2 mm, bad from 10 mm on.
    let wall = json!({ "test": 1, "filament": stock, "height": 10, "margin": 10 });
    let said = ask(&session, "max_flow_result", wall.clone());
    let text = said["text"].as_str().unwrap();
    assert!(
        text.starts_with("Fails at 10 mm³/s, saves 9 mm³/s (")
            || text.starts_with("Fails at 10.1 mm³/s, saves 9 mm³/s ("),
        "{text}"
    );
    assert!(text.ends_with(" mm line)"), "{text}");
    assert_eq!((&said["ok"], &said["stock"]), (&json!(true), &json!(true)));
    let name = said["name"].as_str().unwrap().to_owned();
    assert!(name.contains(" Max Flow"), "{name}");
    assert!(
        said["note"]
            .as_str()
            .unwrap()
            .starts_with("As the only row")
    );
    assert!(said.get("replaces").is_none());
    // Not read yet: how high the wall is.
    let unread = json!({ "test": 1, "filament": stock, "height": null, "margin": 10 });
    let unread = ask(&session, "max_flow_result", unread);
    assert_eq!(unread["text"], "This wall is 32 mm high.");
    assert_eq!(unread["ok"], false);

    // A vendor's preset is not written: one of the person's is made.
    let mut save = wall.clone();
    save["name"] = json!(stock);
    let taken = refused(&session, "max_flow_save", save.clone());
    assert_eq!(taken, "Overwriting a system profile is not allowed.");
    save["name"] = json!(name);
    let saved = ask(&session, "max_flow_save", save);
    assert_eq!(
        saved["text"],
        format!("Saved to {name}: 9 mm³/s at 0.2 mm layers")
    );
    assert_eq!(
        (&saved["filament"], &saved["undo"]),
        (&json!(name), &json!(false))
    );
    assert_eq!(kept(dir.path(), &name, TABLE), json!(["0.2=9"]));
    assert_eq!(
        kept(dir.path(), &name, "filament_adaptive_volumetric_speed"),
        json!(["1"])
    );
    assert_eq!(kept(dir.path(), &name, "inherits"), stock.as_str());
    // The test's own project goes on it and still prints the test: what the
    // new preset limits is left out of it.
    let (own, now) = filament(&session);
    assert_eq!(own, name);
    let mut kept_out = over.clone();
    assert!(over.get("filament_adaptive_volumetric_speed").is_none());
    kept_out["filament_adaptive_volumetric_speed"] = json!("0");
    assert_eq!(now, kept_out);

    // The next height of that filament goes there too, beside the first.
    let tests = ask(&session, "max_flow_tests", json!({}));
    assert_eq!(tests["tests"][0]["goes_to"], name.as_str());
    let thin = json!({ "test": 0, "filament": name, "top": true });
    let said = ask(&session, "max_flow_result", thin.clone());
    assert_eq!(said["stock"], false);
    assert_eq!(
        said["note"],
        "The printer was the limit here, not the filament, so the filament may take more."
    );
    let saved = ask(&session, "max_flow_save", thin.clone());
    let text = saved["text"].as_str().unwrap();
    assert!(text.contains(": at least 26."), "{text}");
    let both = kept(dir.path(), &name, TABLE);
    let both = both[0].as_str().unwrap();
    assert!(
        both.starts_with("0.08=26.") && both.ends_with(" 0.2=9"),
        "{both}"
    );
    // Saved over, it asks.
    let said = ask(&session, "max_flow_result", thin);
    let asked = said["replaces"].as_str().unwrap();
    assert!(
        asked.contains(" already has a row for 0.08 mm layers: 26."),
        "{asked}"
    );
    // And is taken back.
    assert_eq!(saved["undo"], true);
    ask(&session, "max_flow_undo", json!({}));
    assert_eq!(kept(dir.path(), &name, TABLE), json!(["0.2=9"]));
    refused(&session, "max_flow_undo", json!({}));
}

#[test]
fn what_a_project_has_set_over_the_filament_takes_the_row_too() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let args = json!({ "kind": "filament", "filament": 1, "name": "Mine" });
    ask(&session, "preset_save", args);
    let set = |key: &str, value: &str| {
        let args = json!({ "kind": "filament", "filament": 1, "key": key, "value": value });
        ask(&session, "settings_set", args);
    };
    set("filament_adaptive_volumetric_speed", "1");
    set(TABLE, "0.12=5");
    set("filament_cost", "77");
    let project = ask(&session, "projects", json!({}))["active"].clone();
    ask(&session, "calibrate", typed(5.0, 20.0, json!(0.2)));
    let test = ask(&session, "projects", json!({}))["active"].clone();
    assert_ne!(project, test);
    let (own, of_test) = filament(&session);
    assert_eq!(own, "Mine");

    ask(&session, "project_select", json!({ "id": project }));
    let (_, before) = filament(&session);
    let wall = json!({ "test": 0, "filament": "Mine", "height": 10, "margin": 10, "most": true });
    ask(&session, "max_flow_save", wall);
    // The preset: only the row, and the limit, as asked.
    assert_eq!(kept(dir.path(), "Mine", TABLE), json!(["0.2=9"]));
    assert_eq!(
        kept(dir.path(), "Mine", "filament_max_volumetric_speed"),
        json!(["9"])
    );
    assert_eq!(kept(dir.path(), "Mine", "filament_cost"), Value::Null);
    // What is not saved yet stays so, with the row in it.
    let (_, now) = filament(&session);
    assert_eq!(
        (&now[TABLE], &now["filament_cost"]),
        (&json!("0.12=5 0.2=9"), &json!("77"))
    );
    // The test's project keeps the test's settings, the limit left out as
    // it was when the test was made.
    ask(&session, "project_select", json!({ "id": test }));
    assert_eq!(of_test["filament_adaptive_volumetric_speed"], "0");
    assert_eq!(filament(&session).1, of_test);
    ask(&session, "project_select", json!({ "id": project }));
    ask(&session, "max_flow_undo", json!({}));
    assert_eq!(filament(&session).1, before);
    assert_eq!(kept(dir.path(), "Mine", TABLE), Value::Null);
}

#[test]
fn the_list_keeps_the_newest_and_passes_over_what_is_no_test() {
    let dir = tempfile::tempdir().unwrap();
    let test = MaxFlowTest {
        nozzle_diameter: 0.4,
        layer_height: 0.2,
        line_width: 0.7,
        mm3_per_mm: 0.13,
        start: 5.0,
        end: 20.0,
        step: 0.5,
        reachable: 64.0,
        height: 32.0,
        capped: false,
    };
    let record = |time: i64| Record {
        time,
        filament: "My \"TPU\" é".into(),
        printer: "X1C".into(),
        flow: Flow::HighFlow,
        test,
    };
    for time in 0..2 * KEPT as i64 {
        remember(dir.path(), record(time)).unwrap();
    }
    let kept = records(dir.path());
    assert_eq!(kept.len(), KEPT);
    assert_eq!(kept[0], record(2 * KEPT as i64 - 1));
    for bad in [
        "",
        "nonsense",
        "[]",
        r#"{"tests":[{}, {"time":"x"}, 3]}"#,
        r#"{"tests":{}}"#,
    ] {
        std::fs::write(dir.path().join(FILE), bad).unwrap();
        assert!(records(dir.path()).is_empty(), "{bad}");
    }
}

#[test]
fn a_stock_filaments_own_preset_is_named_after_it() {
    assert_eq!(
        calibrated_name("Generic PLA @U1"),
        "Generic PLA Max Flow @U1"
    );
    assert_eq!(calibrated_name("Generic PLA"), "Generic PLA Max Flow");
}
