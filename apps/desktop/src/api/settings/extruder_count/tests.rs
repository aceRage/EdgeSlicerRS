use std::path::Path;

use serde_json::{Value, json};

use super::super::{kept, overrides};
use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";
const GENERIC: &str = "Generic Klipper Printer";
const KLIPPER: &str = "MyKlipper 0.4 nozzle";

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

fn set(session: &Arc<Session>, key: &str, value: Value) -> Value {
    ask(
        session,
        "settings_set",
        json!({ "kind": "printer", "key": key, "value": value }),
    )
}

/// A project of one filament on a printer of one extruder.
fn on(dir: &Path, vendor: &str, model: &str) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    let profiles = reference("resources/profiles");
    ask(&session, "set_profiles", json!({ "dir": profiles }));
    let model_of = json!({ "models": [{ "vendor": vendor, "model": model }] });
    ask(&session, "printers_save", model_of);
    ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    );
    ask(
        &session,
        "printer_select",
        json!({ "vendor": vendor, "model": model }),
    );
    session
}

/// The settings the project would be sliced with now.
fn settled(session: &Arc<Session>) -> Settings {
    let (choices, file) = {
        let state = lock(&session.state);
        let project = &state.projects[state.target(&Value::Null).unwrap()];
        (project.choices.clone(), project.file.clone())
    };
    let basis = session.basis(&choices, file.as_deref()).unwrap();
    let over = overrides(&choices, &basis);
    edge_engine::settled(&basis.chosen, &over, basis.project.as_deref()).unwrap()
}

fn list(settings: &Settings, key: &str) -> Vec<String> {
    settings.texts(key).unwrap_or_default().to_vec()
}

/// A value as the page shows it: what is set, else the preset's.
fn shown<'a>(answer: &'a Value, key: &str) -> &'a Value {
    (answer["set"].get(key)).unwrap_or(&answer["values"][key])
}

fn extruder_pages(answer: &Value) -> usize {
    let pages = answer["pages"].as_array().unwrap().iter();
    pages
        .filter(|title| title.as_str().unwrap().starts_with("Extruder "))
        .count()
}

fn over(session: &Arc<Session>) -> Value {
    ask(session, "project", Value::Null)["choices"]["printer_over"].clone()
}

fn filaments(session: &Arc<Session>) -> usize {
    let state = lock(&session.state);
    state.projects[state.target(&Value::Null).unwrap()].filament_count()
}

#[test]
fn the_number_brings_the_pages_the_lists_and_a_filament_for_each_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    let printer = ask(&session, "settings", json!({ "kind": "printer" }));
    assert_eq!(shown(&printer, "extruders_count"), "1");
    assert!(printer["fixed"].get(COUNT).is_none());
    // All filaments through one nozzle: greyed, and refused.
    let off = printer["off"].as_array().unwrap();
    assert!(off.contains(&json!(COUNT)));
    let args = json!({ "kind": "printer", "key": COUNT, "value": 3 });
    assert!(session.call("settings_set", &args).is_err());

    set(&session, ONE_NOZZLE, json!(false));
    set(&session, "retraction_length#0", json!(1.7));
    let had = filaments(&session);
    let printer = set(&session, COUNT, json!(3));
    assert_eq!(shown(&printer, COUNT), "3");
    assert_eq!(extruder_pages(&printer), 3);
    // A new one has what the first has, as it is now.
    assert_eq!(shown(&printer, "retraction_length#2"), "1.7");
    assert!(printer["set"].get(COUNT).is_some());
    let now = settled(&session);
    for key in edge_config::extruders::EXTRUDER_KEYS {
        assert_eq!(list(&now, key).len(), 3, "{key}");
    }
    assert_eq!(list(&now, "retraction_length"), ["1.7", "1.7", "1.7"]);
    assert!(now.get(COUNT).is_none(), "no setting of a preset's");
    assert_eq!(filaments(&session), 3.max(had));

    // A value of the third's goes with it; the filaments stay.
    // It is asked first whether the others get it too.
    let mut third = json!({ "kind": "printer", "key": "nozzle_diameter#2", "value": 0.6 });
    let asked = ask(&session, "settings_set", third.clone());
    assert_eq!(
        asked["question"]["yes"], "Apply 0.6 mm to all extruders",
        "{asked}"
    );
    let sizes = || list(&settled(&session), "nozzle_diameter");
    assert_eq!(sizes(), ["0.4", "0.4", "0.4"]);
    third["answers"] = json!(["no"]);
    ask(&session, "settings_set", third);
    assert_eq!(sizes(), ["0.4", "0.4", "0.6"]);
    let printer = set(&session, COUNT, json!(2));
    assert_eq!(extruder_pages(&printer), 2);
    assert!(over(&session).get("nozzle_diameter#2").is_none());
    assert_eq!(filaments(&session), 3.max(had));
    let printer = set(&session, COUNT, json!(3));
    assert_eq!(shown(&printer, "nozzle_diameter#2"), "0.4");

    // One nozzle for all is one extruder.
    let printer = set(&session, ONE_NOZZLE, json!(true));
    assert_eq!(shown(&printer, COUNT), "1");
    assert_eq!(extruder_pages(&printer), 1);
    // And within its limits.
    set(&session, ONE_NOZZLE, json!(false));
    for wrong in [0, 65] {
        let args = json!({ "kind": "printer", "key": COUNT, "value": wrong });
        assert!(session.call("settings_set", &args).is_err(), "{wrong}");
    }
}

#[test]
fn a_change_of_the_number_is_one_step_of_the_history() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    let had = filaments(&session);
    set(&session, ONE_NOZZLE, json!(false));
    let before = over(&session);
    set(&session, COUNT, json!(5));
    set(&session, "retraction_length#4", json!(2.5));
    let after = over(&session);
    assert_eq!(filaments(&session), 5);
    // What was set since of something else stays.
    set(&session, "printable_height", json!(222));
    assert_eq!(ask(&session, "undo", json!({}))["done"], STEP);
    assert_eq!(filaments(&session), had);
    let mut undone = over(&session);
    assert_eq!(undone["printable_height"], "222");
    undone.as_object_mut().unwrap().remove("printable_height");
    assert_eq!(undone, before);
    ask(&session, "redo", json!({}));
    assert_eq!(filaments(&session), 5);
    let mut redone = over(&session);
    redone.as_object_mut().unwrap().remove("printable_height");
    assert_eq!(redone, after);
    assert_eq!(list(&settled(&session), "retraction_length")[4], "2.5");

    // Given back to the preset, all of it goes, as another step.
    ask(
        &session,
        "settings_set",
        json!({ "kind": "printer", "reset": true }),
    );
    assert_eq!(list(&settled(&session), "nozzle_diameter"), ["0.4"]);
    ask(&session, "undo", json!({}));
    assert_eq!(list(&settled(&session), "nozzle_diameter").len(), 5);
}

#[test]
fn it_is_kept_with_a_preset_saved_and_told_among_the_changes() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    set(&session, ONE_NOZZLE, json!(false));
    set(&session, COUNT, json!(3));
    set(&session, "extruder_offset#1", json!("25x0"));
    let changes = ask(&session, "preset_changes", json!({ "kind": "printer" }));
    let first = &changes["pages"][0];
    assert_eq!(first["title"], "General");
    assert_eq!(first["groups"][0]["title"], "Capabilities");
    let row = &first["groups"][0]["rows"][0];
    assert_eq!(row["label"], "Extruders count");
    assert_eq!((&row["old"], &row["new"]), (&json!("1"), &json!("3")));

    let args = json!({ "kind": "printer", "name": "My three" });
    let saved = ask(&session, "preset_save", args);
    assert_eq!(saved["choices"]["machine"], "My three");
    assert_eq!(over(&session), json!({}));
    let file = (dir.path().join("user").join("default"))
        .join("machine")
        .join("My three.json");
    let text = std::fs::read_to_string(file).unwrap();
    let kept: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(kept["nozzle_diameter"], json!(["0.4", "0.4", "0.4"]));
    assert_eq!(kept["extruder_offset"], json!(["0x0", "25x0", "0x0"]));
    assert_eq!(kept[ONE_NOZZLE], "0");
    assert!(kept.get(COUNT).is_none(), "{text}");
    for key in edge_config::extruders::EXTRUDER_KEYS {
        assert_eq!(kept[key].as_array().map(Vec::len), Some(3), "{key}");
    }
    let printer = ask(&session, "settings", json!({ "kind": "printer" }));
    assert_eq!(shown(&printer, COUNT), "3");
    assert_eq!(printer["set"], json!({}));

    // Compared with the preset it was made of.
    let args = json!({ "kind": "printer", "left": KLIPPER, "right": "My three" });
    let compared = ask(&session, "preset_compare", args);
    assert!(compared.to_string().contains("Extruders count"));
    // Another printer does not keep the number.
    set(&session, COUNT, json!(2));
    ask(
        &session,
        "printer_select",
        json!({ "vendor": "Custom", "model": GENERIC }),
    );
    assert_eq!(list(&settled(&session), "nozzle_diameter"), ["0.4"]);
}

#[test]
fn a_project_saved_with_another_number_opens_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    set(&session, ONE_NOZZLE, json!(false));
    set(&session, COUNT, json!(3));
    set(&session, "retraction_length#1", json!(1.9));
    let was = settled(&session);
    let path = dir.path().join("three.3mf");
    ask(
        &session,
        "project_save",
        json!({ "path": path.to_string_lossy(), "accept": true }),
    );
    // Another file, or the project that is open is what is answered.
    let copy = dir.path().join("copy.3mf");
    std::fs::copy(&path, &copy).unwrap();
    ask(
        &session,
        "project_open",
        json!({ "path": copy.to_string_lossy() }),
    );
    // As the page does with every project it opens.
    ask(&session, "kept_printer", json!({}));
    let now = settled(&session);
    for key in edge_config::extruders::EXTRUDER_KEYS {
        assert_eq!(list(&now, key), list(&was, key), "{key}");
    }
    assert_eq!(over(&session)[COUNT], "3");
}

#[test]
fn a_filament_put_on_a_nozzle_that_goes_is_taken_off_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    set(&session, ONE_NOZZLE, json!(false));
    set(&session, COUNT, json!(3));
    ask(
        &session,
        "filament_edit",
        json!({ "op": "nozzle", "filament": 1, "nozzle": 3 }),
    );
    let put = |session: &Arc<Session>| list(&settled(session), "filament_nozzle_assignment");
    assert!(
        put(&session).contains(&"3".to_owned()),
        "{:?}",
        put(&session)
    );
    set(&session, COUNT, json!(2));
    assert!(!put(&session).contains(&"3".to_owned()));
    ask(&session, "undo", json!({}));
    assert!(put(&session).contains(&"3".to_owned()));
}

#[test]
fn an_extruder_brought_back_has_its_presets_values() {
    let mut own: BTreeMap<String, String> = [("z_hop#0", "1"), ("z_hop#3", "9"), ("notes", "x")]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .into();
    // Of a preset of four: down to two, up to five.
    put(&mut own, 4, 4, 2);
    let names = |own: &BTreeMap<String, String>| own.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&own), [COUNT, "notes", "z_hop#0"]);
    put(&mut own, 4, 2, 5);
    assert_eq!(names(&own), [COUNT, "notes", "z_hop#0", "z_hop#4"]);
    put(&mut own, 4, 5, 4);
    assert_eq!(names(&own), ["notes", "z_hop#0"]);
}

#[test]
fn an_extruders_value_goes_into_its_own_nozzle_variants_place() {
    // Two extruders with two nozzle variants each.
    let printer = Settings::from_json(
        r#"{"nozzle_diameter": ["0.4", "0.4"], "printer_extruder_id": ["1", "1", "2", "2"],
            "printer_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                "Direct Drive Standard", "Direct Drive High Flow"],
            "retraction_length": ["1", "2", "3", "4"], "extruder_offset": ["0x0", "0x0"]}"#,
    )
    .unwrap();
    let own = |list: &[(&str, &str)]| -> BTreeMap<String, String> {
        (list
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string())))
        .collect()
    };
    let set = own(&[("retraction_length#1", "9"), ("extruder_offset#1", "5x0")]);
    let out = kept::with_edits(Book::Printer, &printer, &set);
    assert_eq!(list(&out, "retraction_length"), ["1", "2", "9", "4"]);
    assert_eq!(list(&out, "extruder_offset"), ["0x0", "5x0"]);
    // And with a third extruder, which has all of the first's.
    let set = own(&[(COUNT, "3"), ("retraction_length#2", "7")]);
    let out = kept::with_edits(Book::Printer, &printer, &set);
    assert_eq!(
        list(&out, "retraction_length"),
        ["1", "2", "3", "4", "7", "2"]
    );
    let ids = list(&out, "printer_extruder_id");
    assert_eq!(ids, ["1", "1", "2", "2", "3", "3"]);
    assert!(out.get(COUNT).is_none());
}

#[test]
fn a_project_is_saved_with_flushing_for_the_filaments_it_has() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    // The model has two filaments and no settings of its own: the
    // reference's defaults have the volumes of four.
    assert_eq!(filaments(&session), 2);
    set(&session, ONE_NOZZLE, json!(false));
    set(&session, COUNT, json!(2));
    let path = dir.path().join("two.3mf");
    let path = path.to_string_lossy();
    ask(
        &session,
        "project_save",
        json!({ "path": path, "accept": true }),
    );
    // Another file, or the project that is open is what is answered.
    let copy = dir.path().join("copy.3mf");
    std::fs::copy(&*path, &copy).unwrap();
    let copy = copy.to_string_lossy();
    ask(&session, "project_open", json!({ "path": copy }));
    let saved = {
        let state = lock(&session.state);
        let project = &state.projects[state.target(&Value::Null).unwrap()];
        project.file.as_ref().unwrap().settings.clone().unwrap()
    };
    assert_eq!(list(&saved, "flush_volumes_matrix").len(), 4);
    assert_eq!(list(&saved, "flush_volumes_vector").len(), 4);
    assert_eq!(list(&saved, "nozzle_diameter").len(), 2);
}

#[test]
fn compare_presets_hands_the_extruders_over() {
    let dir = tempfile::tempdir().unwrap();
    let session = on(dir.path(), "Custom", GENERIC);
    let own = ask(&session, "project", json!({}))["choices"]["machine"].clone();
    set(&session, ONE_NOZZLE, json!(false));
    set(&session, COUNT, json!(3));
    set(&session, "retraction_length#2", json!(1.9));
    let args = json!({ "kind": "printer", "name": "My three" });
    ask(&session, "preset_save", args);
    ask(
        &session,
        "printer_select",
        json!({ "vendor": "Custom", "model": GENERIC, "machine": own }),
    );
    assert_eq!(over(&session), json!({}));
    // In the order they are listed: the number is above what unlocks it.
    let keys = ["retraction_length#2", COUNT, ONE_NOZZLE];
    let args = json!({ "kind": "printer", "from": "My three", "to": own, "keys": keys });
    assert_eq!(ask(&session, "preset_transfer", args)["transferred"], 3);
    let now = settled(&session);
    assert_eq!(list(&now, "nozzle_diameter").len(), 3);
    assert_eq!(list(&now, "retraction_length")[2], "1.9");
    assert_eq!(over(&session)[COUNT], "3");
}
