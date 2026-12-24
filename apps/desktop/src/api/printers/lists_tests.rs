//! The filament colours and flushing volumes kept with each printer
//! (`orca_presets`: PresetBundle.cpp `export_selections`, `load_selections`).

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use crate::api::Session;

fn reference(path: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
        .to_string_lossy()
        .into_owned()
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn session(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    ask(
        &session,
        "set_profiles",
        json!({ "dir": reference("resources/profiles") }),
    );
    session
}

fn add_printers(session: &Arc<Session>) {
    ask(
        session,
        "printers_save",
        json!({ "models": [
            { "vendor": "Snapmaker", "model": "Snapmaker U1" },
            { "vendor": "Snapmaker", "model": "Snapmaker J1" },
        ] }),
    );
}

/// The project's colours and flushing matrix.
fn lists(session: &Arc<Session>, id: u64) -> (Value, Value) {
    let flush = ask(session, "flush_volumes", json!({ "project": id }));
    (flush["colours"].clone(), flush["matrix"].clone())
}

fn count(session: &Arc<Session>, id: u64) -> usize {
    let project = ask(session, "project", json!({ "project": id }));
    let colours = lists(session, id).0.as_array().unwrap().len();
    let presets = project["choices"]["filaments"].as_array().unwrap().len();
    assert_eq!(colours, presets, "each with its preset: {project}");
    colours
}

/// A project on the U1 with two filaments, coloured and flushed as asked.
fn coloured(session: &Arc<Session>, colours: [&str; 2], volume: f64) -> u64 {
    let id = ask(session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    ask(
        session,
        "printer_select",
        json!({ "project": id, "vendor": "Snapmaker", "model": "Snapmaker U1" }),
    );
    // One for each of its nozzles; taken down to one here.
    while count(session, id) > 1 {
        ask(
            session,
            "filament_edit",
            json!({ "project": id, "op": "remove_last" }),
        );
    }
    ask(
        session,
        "filament_edit",
        json!({ "project": id, "op": "add", "colour": colours[1] }),
    );
    ask(
        session,
        "filament_edit",
        json!({ "project": id, "op": "colour", "filament": 1, "colour": colours[0] }),
    );
    ask(
        session,
        "filament_edit",
        json!({ "project": id, "op": "flush", "matrix": [0.0, volume, volume, 0.0], "multiplier": 1.0 }),
    );
    id
}

fn kept(dir: &Path, machine: &str) -> Value {
    let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&text).unwrap();
    settings["printers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["machine"] == machine)
        .cloned()
        .unwrap_or(Value::Null)
}

const U1: &str = "Snapmaker U1 (0.4 nozzle)";

#[test]
fn colours_and_flushing_volumes_are_kept_with_the_printer_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let session = session(dir.path());
        add_printers(&session);
        coloured(&session, ["#123456", "#ABCDEF"], 321.0);
    }
    // As the reference writes them.
    let entry = kept(dir.path(), U1);
    assert_eq!(entry["filament_colors"], "#123456,#ABCDEF", "{entry}");
    assert_eq!(entry["filament_multi_colors"], "#123456,#ABCDEF");
    assert_eq!(entry["filament_colour_mode"], "0,0");
    assert_eq!(
        entry["flush_volumes_matrix"],
        "0.000000|321.000000|321.000000|0.000000"
    );
    // Another run: a new project that gets the U1 takes them.
    let session = session(dir.path());
    let id = ask(&session, "project", Value::Null)["id"]
        .as_u64()
        .unwrap();
    ask(
        &session,
        "printer_select",
        json!({ "project": id, "vendor": "Snapmaker", "model": "Snapmaker U1", "initial": true }),
    );
    let (colours, matrix) = lists(&session, id);
    assert_eq!(colours, json!(["#123456", "#ABCDEF"]));
    assert_eq!(matrix, json!([0.0, 321.0, 321.0, 0.0]));
    assert_eq!(count(&session, id), 2);
    // Nothing of it is counted as a change, and the project is still the
    // empty one a file opened takes the place of.
    let project = ask(&session, "projects", Value::Null);
    let tile = &project["projects"][0];
    assert_eq!(tile["dirty"], false, "{project}");
    assert_eq!(tile["empty"], true, "{project}");
    assert_eq!(tile["plates_with_objects"], 0, "{project}");
    // The bed is there with nothing on it, and nothing to slice.
    let view = ask(&session, "plate_view", json!({ "project": id }));
    assert!(view["bed"].is_array(), "{view}");
    assert_eq!(view["objects"], json!([]));
    let refused = session.call("slice", &json!({ "project": id }));
    assert!(refused.unwrap_err().contains("empty"));
    let opened = ask(
        &session,
        "project_open",
        json!({ "path": reference("resources/handy_models/OrcaToleranceTest.stl") }),
    );
    assert_eq!(opened["id"].as_u64().unwrap(), id);
    let (colours, matrix) = lists(&session, id);
    assert_eq!(colours, json!(["#123456", "#ABCDEF"]));
    assert_eq!(matrix, json!([0.0, 321.0, 321.0, 0.0]));
    assert_eq!(count(&session, id), 2);
}

#[test]
fn a_new_project_on_a_printer_takes_its_lists_and_two_printers_keep_theirs_apart() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    add_printers(&session);
    let first = coloured(&session, ["#111111", "#222222"], 111.0);
    // The J1 gets other ones.
    let other = ask(&session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    ask(
        &session,
        "printer_select",
        json!({ "project": other, "vendor": "Snapmaker", "model": "Snapmaker J1" }),
    );
    ask(
        &session,
        "filament_edit",
        json!({ "project": other, "op": "colour", "filament": 1, "colour": "#333333" }),
    );
    let j1 = ask(&session, "project", json!({ "project": other }))["choices"]["machine"]
        .as_str()
        .unwrap()
        .to_owned();
    // Its two nozzles' filaments: the second as the project came with it.
    assert_eq!(kept(dir.path(), &j1)["filament_colors"], "#333333,#222222");
    assert_eq!(kept(dir.path(), U1)["filament_colors"], "#111111,#222222");
    // A new project started from the U1 one takes the U1's.
    ask(&session, "project_select", json!({ "id": first }));
    let fresh = ask(&session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    let (colours, matrix) = lists(&session, fresh);
    assert_eq!(colours, json!(["#111111", "#222222"]));
    assert_eq!(matrix, json!([0.0, 111.0, 111.0, 0.0]));
}

#[test]
fn a_printer_switch_keeps_the_projects_own_and_writes_them_for_the_new_printer() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    add_printers(&session);
    // The J1 has its own kept.
    let other = ask(&session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    ask(
        &session,
        "printer_select",
        json!({ "project": other, "vendor": "Snapmaker", "model": "Snapmaker J1" }),
    );
    ask(
        &session,
        "filament_edit",
        json!({ "project": other, "op": "colour", "filament": 1, "colour": "#333333" }),
    );
    let id = coloured(&session, ["#444444", "#555555"], 222.0);
    let before = lists(&session, id);
    ask(
        &session,
        "printer_select",
        json!({ "project": id, "vendor": "Snapmaker", "model": "Snapmaker J1" }),
    );
    // Its own, not the J1's.
    assert_eq!(lists(&session, id), before);
    let j1 = ask(&session, "project", json!({ "project": id }))["choices"]["machine"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(kept(dir.path(), &j1)["filament_colors"], "#444444,#555555");
}

/// Tab.cpp `extruders_count_changed`: a printer with another number of
/// nozzles gives each its filament and never takes one away; one never used
/// before does so for the project that starts on it.
#[test]
fn another_printer_gives_each_nozzle_its_filament_and_takes_none_away() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    ask(
        &session,
        "printers_save",
        json!({ "models": [
            { "vendor": "Snapmaker", "model": "Snapmaker U1" },
            { "vendor": "Snapmaker", "model": "Snapmaker J1" },
            { "vendor": "Elegoo", "model": "Elegoo Centauri Carbon" },
        ] }),
    );
    let select = |id: u64, vendor: &str, model: &str, variant: Option<&str>| {
        let mut args = json!({ "project": id, "vendor": vendor, "model": model });
        if let Some(variant) = variant {
            args["variant"] = json!(variant);
        }
        ask(&session, "printer_select", args);
    };
    let id = ask(&session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    select(id, "Elegoo", "Elegoo Centauri Carbon", None);
    let edit = |op: Value| {
        let mut args = op;
        args["project"] = json!(id);
        ask(&session, "filament_edit", args)
    };
    while count(&session, id) > 1 {
        edit(json!({ "op": "remove_last" }));
    }
    edit(json!({ "op": "colour", "filament": 1, "colour": "#102030" }));
    // The U1's three others are the last one's preset in the next colours,
    // with what they flush worked out from those.
    select(id, "Snapmaker", "Snapmaker U1", None);
    assert_eq!(count(&session, id), 4);
    let (colours, matrix) = lists(&session, id);
    assert_eq!(colours[0], "#102030");
    assert_ne!(colours[1], colours[2]);
    let worked = ask(
        &session,
        "flush_calc",
        json!({ "project": id, "colours": colours }),
    );
    assert_eq!(matrix, worked["matrix"], "{worked}");
    let project = ask(&session, "project", json!({ "project": id }));
    let presets = project["choices"]["filaments"].as_array().unwrap();
    assert!(
        presets.iter().all(|name| *name == presets[0]),
        "{presets:?}"
    );
    // One step back, and forward again.
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(count(&session, id), 1);
    ask(&session, "redo", json!({ "project": id }));
    assert_eq!(count(&session, id), 4);
    // Another nozzle size of the same printer leaves the list alone.
    edit(json!({ "op": "remove_last" }));
    select(id, "Snapmaker", "Snapmaker U1", Some("0.6"));
    assert_eq!(count(&session, id), 3);
    // Fewer nozzles take none away, more come back to theirs.
    select(id, "Elegoo", "Elegoo Centauri Carbon", None);
    assert_eq!(count(&session, id), 3);
    select(id, "Snapmaker", "Snapmaker U1", Some("0.6"));
    assert_eq!(count(&session, id), 4);
}

/// Preferences' "Auto-calculate": a filament's own row and column are
/// worked out again when its colour or its preset changes, or left.
#[test]
fn flushing_volumes_follow_a_colour_and_a_filament_as_the_preferences_say() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    add_printers(&session);
    let id = coloured(&session, ["#000000", "#FFFFFF"], 500.0);
    let matrix = || lists(&session, id).1;
    let by_hand = json!([0.0, 500.0, 500.0, 0.0]);
    assert_eq!(matrix(), by_hand);
    let prefer = |key: &str, on: bool| {
        ask(
            &session,
            "preference_set",
            json!({ "key": key, "value": on.to_string() }),
        );
    };
    let automatic =
        || ask(&session, "flush_volumes", json!({ "project": id }))["automatic"].clone();
    let colour = |colour: &str| {
        ask(
            &session,
            "filament_edit",
            json!({ "project": id, "op": "colour", "filament": 2, "colour": colour }),
        );
    };
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": U1 }),
    );
    let offered: Vec<String> = (presets["filaments"].as_array().unwrap().iter())
        .map(|name| name.as_str().unwrap().to_owned())
        .collect();
    let named = |part: &str| {
        (offered.iter().find(|name| name.contains(part)))
            .unwrap_or_else(|| panic!("no {part} in {offered:?}"))
            .clone()
    };
    let now = ask(&session, "project", json!({ "project": id }))["choices"]["filaments"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let choose = |second: &str| {
        ask(
            &session,
            "project_set",
            json!({ "project": id, "filaments": [now, second] }),
        );
    };
    // Both off: neither changes them, but a support filament does.
    prefer("auto_calculate", false);
    prefer("auto_calculate_when_filament_change", false);
    assert_eq!(automatic(), false);
    colour("#FF0000");
    choose(&named("PETG"));
    assert_eq!(matrix(), by_hand);
    choose(&named("Support"));
    assert_ne!(matrix(), by_hand);
    // On, as they are at first.
    ask(
        &session,
        "filament_edit",
        json!({ "project": id, "op": "flush", "matrix": by_hand, "multiplier": 1.0 }),
    );
    prefer("auto_calculate", true);
    assert_eq!(automatic(), true);
    colour("#00FF00");
    let after = matrix();
    assert_ne!(after, by_hand);
    ask(
        &session,
        "filament_edit",
        json!({ "project": id, "op": "flush", "matrix": by_hand, "multiplier": 1.0 }),
    );
    prefer("auto_calculate_when_filament_change", true);
    choose(&now);
    assert_ne!(matrix(), by_hand);
}
