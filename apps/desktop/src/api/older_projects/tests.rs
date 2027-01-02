use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use super::super::Session;

const MACHINE: &str = "Snapmaker U1 (0.4 nozzle)";
/// Saved with the U1's profiles as they were in January 2026.
const OLDER: &str = "tests/data/support_corpus/twopart_groups.3mf";

fn reference(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// Opens it as the page does, telling whatever there is to tell; what was
/// told, and the strip's tile.
fn open(session: &Arc<Session>, path: &Path) -> (Vec<String>, Value) {
    let mut told = Vec::new();
    let mut answer = ask(
        session,
        "project_open",
        json!({ "path": path, "questions": true }),
    );
    if !answer["bring"].is_null() {
        let mut bring = answer["bring"].clone();
        while !bring["ask"].is_null() {
            told.push(bring["ask"]["text"].as_str().unwrap().to_owned());
            bring = ask(
                session,
                "bring_answer",
                json!({ "id": bring["id"], "yes": true }),
            );
        }
        answer = ask(
            session,
            "project_open",
            json!({ "path": path, "brought": bring["id"] }),
        );
    }
    let tile = tile_of(&answer);
    (told, tile)
}

fn tile_of(listing: &Value) -> Value {
    (listing["projects"].as_array().unwrap().iter())
        .find(|tile| tile["id"] == listing["active"])
        .cloned()
        .unwrap()
}

/// What the project's file says of a setting now.
fn held(session: &Arc<Session>, key: &str) -> Option<edge_config::Value> {
    let state = super::lock(&session.state);
    let file = state.projects[state.active_index()].file.clone().unwrap();
    file.settings.as_ref().unwrap().get(key).cloned()
}

fn first(value: Option<edge_config::Value>) -> String {
    match value.expect("held") {
        edge_config::Value::One(text) => text,
        edge_config::Value::Many(texts) => texts[0].clone(),
    }
}

#[test]
fn an_older_projects_values_follow_the_installed_presets_until_they_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("older.3mf");
    std::fs::copy(reference(OLDER), &copy).unwrap();
    let session = Arc::new(Session::new(None));
    let (told, tile) = open(&session, &copy);
    assert_eq!(told, Vec::<String>::new());
    let said = &tile["put_back"];
    assert_eq!(
        said["text"],
        "6 project value(s) were replaced by the system presets' values on open."
    );
    let line = said["lines"][0].as_str().unwrap();
    assert!(
        line.starts_with(MACHINE) && line.ends_with("and 2 more"),
        "{line}"
    );
    assert_eq!(said["keep"], "Keep project values");
    // It is as it was saved, as far as the person is concerned.
    assert_eq!(tile["dirty"], false);
    assert_eq!(first(held(&session, "retraction_length")), "0.8");

    let kept = ask(&session, "project_keep_values", json!({}));
    assert!(
        kept["said"]
            .as_str()
            .unwrap()
            .contains("own values are kept")
    );
    assert_eq!(tile_of(&kept)["put_back"], Value::Null);
    assert_eq!(tile_of(&kept)["dirty"], true);
    assert_eq!(first(held(&session, "retraction_length")), "1.5");

    // A step that can be taken back.
    ask(&session, "undo", json!({}));
    assert_eq!(first(held(&session, "retraction_length")), "0.8");
    ask(&session, "redo", json!({}));

    // Saved, they are the project's own, and nothing is said again.
    ask(&session, "project_save", json!({ "accept": true }));
    let again = Arc::new(Session::new(None));
    let (told, tile) = open(&again, &copy);
    assert_eq!(tile["put_back"], Value::Null);
    assert_eq!(first(held(&again, "retraction_length")), "1.5");
    // But its G-code is not the installed profiles' now, which the notice
    // says; nothing is asked.
    assert_eq!(told, Vec::<String>::new());
    let code = &tile["own_code"];
    assert!(
        (code["text"].as_str().unwrap()).starts_with("The 3mf has the following modified G-code"),
        "{code}"
    );
    let lines = code["lines"].as_array().unwrap();
    assert!(lines.contains(&json!("Start G-code")), "{code}");
}

#[test]
fn the_notice_is_put_aside_and_another_printer_leaves_nothing_to_keep() {
    let session = Arc::new(Session::new(None));
    open(&session, &reference(OLDER));
    let shut = ask(&session, "project_keep_values", json!({ "keep": false }));
    assert_eq!(tile_of(&shut)["put_back"], Value::Null);
    assert_eq!(first(held(&session, "retraction_length")), "0.8");

    let session = Arc::new(Session::new(None));
    open(&session, &reference(OLDER));
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MACHINE }),
    );
    ask(
        &session,
        "project_set",
        json!({
            "source": "presets", "vendor": "Snapmaker", "machine": MACHINE,
            "process": presets["processes"][0], "filaments": [presets["filaments"][0]],
        }),
    );
    let late = ask(&session, "project_keep_values", json!({}));
    assert!(
        late["said"]
            .as_str()
            .unwrap()
            .contains("can no longer be kept here")
    );
}

/// "Keep my printer when opening project files" is not a change of the
/// person's: keeping the values brings the project's own printer back.
#[test]
fn keeping_the_values_brings_back_the_printer_a_project_was_moved_from() {
    let session = Arc::new(Session::new(None));
    let (vendor, model) = ("Elegoo", "Elegoo Centauri Carbon");
    let models = json!({ "models": [{ "vendor": vendor, "model": model }] });
    ask(&session, "printers_save", models);
    let first_one = json!({ "vendor": vendor, "model": model });
    ask(&session, "printer_select", first_one);
    open(&session, &reference(OLDER));
    let moved = ask(&session, "kept_printer", json!({}));
    assert_ne!(tile_of(&moved)["put_back"], Value::Null, "still said");
    let choices = |of: &str| ask(&session, "project", json!({}))["choices"][of].clone();
    assert_eq!(choices("machine"), "Elegoo Centauri Carbon 0.4 nozzle");
    let kept = ask(&session, "project_keep_values", json!({}));
    let said = kept["said"].as_str().unwrap();
    assert!(said.contains("on its own printer"), "{said}");
    assert_eq!(choices("source"), "project");
    assert_eq!(first(held(&session, "retraction_length")), "1.5");
}

#[test]
fn a_call_that_asks_nothing_opens_the_file_as_it_is() {
    let session = Arc::new(Session::new(None));
    let opened = ask(
        &session,
        "project_open",
        json!({ "path": reference(OLDER) }),
    );
    assert_eq!(tile_of(&opened)["put_back"], Value::Null);
    assert_eq!(first(held(&session, "retraction_length")), "1.5");
}

#[test]
fn a_presets_own_values_are_named_in_the_project_and_stay() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(dir.path().to_owned())));
    let id = ask(
        &session,
        "project_open",
        json!({ "path": reference("resources/handy_models/OrcaToleranceTest.stl") }),
    )["id"]
        .clone();
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MACHINE }),
    );
    ask(
        &session,
        "project_set",
        json!({
            "project": id, "source": "presets", "vendor": "Snapmaker", "machine": MACHINE,
            "process": "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
            "filaments": [presets["filaments"][0]], "initial": true,
        }),
    );
    ask(
        &session,
        "process_set",
        json!({ "project": id, "key": "wall_loops", "value": 7 }),
    );
    ask(
        &session,
        "preset_save",
        json!({ "project": id, "kind": "process", "name": "Seven walls" }),
    );
    let path = dir.path().join("own.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );

    let model = edge_engine::Model::open(&path).unwrap();
    let settings = model.settings().unwrap();
    assert_eq!(settings.text("print_settings_id"), Some("Seven walls"));
    let groups = settings.texts("different_settings_to_system").unwrap();
    assert_eq!(groups[0], "wall_loops");
    let versions = settings.texts("profile_vendor_versions").unwrap();
    assert!(
        versions.iter().any(|one| one.starts_with("Snapmaker=")),
        "{versions:?}"
    );

    // Where the preset is not known, its values are the project's.
    let other = Arc::new(Session::new(None));
    let (told, tile) = open(&other, &path);
    assert_eq!((told, &tile["put_back"]), (Vec::new(), &Value::Null));
    assert_eq!(first(held(&other, "wall_loops")), "7");
}

#[test]
fn code_that_is_not_the_vendors_is_told_of_unless_preferences_say_not_to() {
    let dir = tempfile::tempdir().unwrap();
    let path = reference("tests/mcbrim_test.3mf");
    let session = Arc::new(Session::new(None));
    let model = edge_engine::Model::open(&path).unwrap();
    let mut settings = (**model.settings().unwrap()).clone();
    settings.insert("inherits_group", edge_config::Value::Many(Vec::new()));
    settings.insert(
        "printer_settings_id",
        edge_config::Value::One("Home made".into()),
    );
    let own = dir.path().join("own.3mf");
    (model.save(
        &own,
        &edge_engine::Saving::Settings {
            settings,
            presets: false,
        },
        None,
    ))
    .unwrap();
    let (told, tile) = open(&session, &own);
    assert_eq!(told, Vec::<String>::new());
    let code = &tile["own_code"];
    assert_eq!(
        code["text"],
        "The 3mf has the following customized filament or printer presets:"
    );
    let lines = code["lines"].as_array().unwrap();
    assert!(lines.contains(&json!("Home made")), "{code}");
    assert_eq!(tile["dirty"], false);
    let shut = ask(&session, "project_own_code_seen", json!({}));
    assert_eq!(tile_of(&shut)["own_code"], Value::Null);

    ask(
        &session,
        "preference_set",
        json!({ "key": "no_warn_when_modified_gcodes", "value": true }),
    );
    let again = dir.path().join("again.3mf");
    std::fs::copy(&own, &again).unwrap();
    assert_eq!(open(&session, &again).1["own_code"], Value::Null);
}

/// Said on opening, wherever in the project it is asked for, until it is
/// put aside; not for a pause of no time, nor for a call that asks nothing.
#[test]
fn a_project_that_asks_for_the_removed_pause_is_told_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let with = |name: &str, seconds: &str, part: bool| {
        let mut model = edge_engine::Model::open(&reference(OLDER)).unwrap();
        let object = model.objects()[0].id();
        let own = [("min_layer_time_pause".to_owned(), Some(seconds.to_owned()))];
        if part {
            let part = model.objects()[0].shape().part_ids()[0];
            model.set_part_settings(None, object, part, &own).unwrap();
        } else {
            model.set_object_settings(None, object, &own).unwrap();
        }
        let path = dir.path().join(name);
        model.save(&path, &edge_engine::Saving::None, None).unwrap();
        path
    };
    let asks = with("asks.3mf", "12", false);
    let session = Arc::new(Session::new(None));
    let (_, tile) = open(&session, &asks);
    let said = &tile["removed_pause"];
    assert!(
        (said["text"].as_str().unwrap())
            .starts_with("This project uses \"Minimum layer time (pause)\"."),
        "{said}"
    );
    assert_eq!(said["key"], "consistent_layer_time");
    assert_eq!(tile["dirty"], false);
    let shut = ask(&session, "project_removed_pause_seen", json!({}));
    assert_eq!(tile_of(&shut)["removed_pause"], Value::Null);

    let (_, tile) = open(&session, &with("part.3mf", "0.5", true));
    assert_ne!(tile["removed_pause"], Value::Null);
    let (_, tile) = open(&session, &with("none.3mf", "0", false));
    assert_eq!(tile["removed_pause"], Value::Null);
    let quiet = ask(&session, "project_open", json!({ "path": asks }));
    assert_eq!(tile_of(&quiet)["removed_pause"], Value::Null);
}
