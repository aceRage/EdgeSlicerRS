use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::{Session, file_name, natural};

const THREE_PLATES: &str = "../../reference/EdgeSlicer/tests/mcbrim_test.3mf";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn labels(list: &Value) -> Vec<&str> {
    (list.as_array().unwrap().iter())
        .map(|one| one["label"].as_str().unwrap())
        .collect()
}

#[test]
fn names_are_ordered_by_their_numbers_and_without_their_case() {
    let mut names = ["clip 10", "Clip 2", "box", "clip 02", "clip"];
    names.sort_by(|a, b| natural(a, b));
    assert_eq!(names, ["box", "clip", "Clip 2", "clip 02", "clip 10"]);
}

#[test]
fn a_typed_name_becomes_one_every_system_takes() {
    for (typed, kept) in [
        (" Lamp hook ", "Lamp hook.3mf"),
        ("Lamp.3MF", "Lamp.3mf"),
        ("a/b\\hook: v2?", "hook_ v2_.3mf"),
        ("nul", "_nul.3mf"),
        ("com1.old", "_com1.old.3mf"),
        ("Schlüssel", "Schlüssel.3mf"),
        ("end. .", "end.3mf"),
    ] {
        assert_eq!(file_name(typed).as_deref(), Some(kept), "{typed}");
    }
    for typed in ["", "  ", "...", ".3mf", "a/"] {
        assert_eq!(file_name(typed), None, "{typed}");
    }
    let long = file_name(&"ü".repeat(200)).unwrap();
    assert!(long.len() <= super::LONGEST && long.ends_with("ü.3mf"));
}

#[test]
fn an_object_is_saved_listed_and_added_with_what_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let session = Arc::new(Session::with_settings(None, Some(data.clone())));
    let empty = ask(&session, "custom_models", json!({}));
    assert_eq!(empty, json!({ "files": [], "folders": [], "more": false }));

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(THREE_PLATES);
    ask(&session, "project_open", json!({ "path": path }));
    let scene = ask(&session, "scene", json!({}));
    let copy = scene["placings"][0]["id"].clone();
    let object = &scene["objects"][scene["placings"][0]["object"].as_u64().unwrap() as usize];
    let parts = object["part_list"].as_array().unwrap().len();
    let save = |more: Value| {
        let mut args = json!({ "copies": [copy], "name": "Arm 2" });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        session.call("custom_model_save", &args)
    };
    assert_eq!(save(json!({})).unwrap(), json!({ "saved": "Arm 2.3mf" }));
    // One of that name is only replaced when that was asked for.
    let there = json!({ "exists": true, "name": "Arm 2.3mf" });
    assert_eq!(save(json!({ "name": "Arm 2.3mf" })).unwrap(), there);
    assert!(save(json!({ "replace": true })).is_ok());
    assert!(save(json!({ "name": "..." })).is_err());

    // Folders first, those with a model; the ending where two are alike.
    let library = data.join("custom_models");
    for file in [
        "hooks/deep/hook.stl",
        "Arm 10.stl",
        "arm 2.STL",
        "read me.txt",
        ".hidden.stl",
    ] {
        let file = library.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    std::fs::create_dir_all(library.join("empty")).unwrap();
    let held = ask(&session, "custom_models", json!({}));
    assert_eq!(
        labels(&held["files"]),
        ["Arm 2 (.3mf)", "arm 2 (.stl)", "Arm 10"]
    );
    assert_eq!(labels(&held["folders"]), ["hooks"]);
    let deep = &held["folders"][0]["folders"][0];
    assert_eq!(
        (deep["label"].as_str(), labels(&deep["files"])),
        (Some("deep"), vec!["hook"])
    );

    // Added again it has all its parts.
    let begun = ask(
        &session,
        "bring_begin",
        json!({ "files": [{ "path": held["files"][0]["path"] }], "settings": "keep" }),
    );
    let added = ask(
        &session,
        "scene_edit",
        json!({ "op": "add", "brought": begun["id"] }),
    );
    assert_eq!(added["selected"].as_array().map(Vec::len).unwrap_or(1), 1);
    let after = ask(&session, "scene", json!({}));
    let list = after["objects"].as_array().unwrap();
    assert_eq!(list.len(), scene["objects"].as_array().unwrap().len() + 1);
    assert_eq!(
        list.last().unwrap()["part_list"].as_array().unwrap().len(),
        parts
    );
}

#[test]
fn only_the_apps_own_folders_are_shown() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(dir.path().join("data"))));
    let shown = ask(&session, "folder", json!({ "name": "custom_models" }));
    assert!(Path::new(shown["path"].as_str().unwrap()).is_dir());
    assert!(session.call("folder", &json!({ "name": "/etc" })).is_err());
    let keeps_nothing = Arc::new(Session::new(None));
    assert!(
        keeps_nothing
            .call("folder", &json!({ "name": "data" }))
            .is_err()
    );
}
