//! The flushing multiplier kept with each printer, and flushing volumes
//! read from a project and repaired.

use std::{
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};

use super::{Read, Session, is_damaged, read};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

const U1: (&str, &str) = ("Snapmaker", "Snapmaker U1");
const KOBRA: (&str, &str) = ("Anycubic", "Anycubic Kobra X");

fn session(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    ask(
        &session,
        "set_profiles",
        json!({ "dir": reference("resources/profiles") }),
    );
    ask(
        &session,
        "printers_save",
        json!({ "models": [
            { "vendor": U1.0, "model": U1.1 }, { "vendor": KOBRA.0, "model": KOBRA.1 },
        ] }),
    );
    session
}

fn select(session: &Arc<Session>, id: u64, (vendor, model): (&str, &str)) {
    ask(
        session,
        "printer_select",
        json!({ "project": id, "vendor": vendor, "model": model }),
    );
}

fn multiplier(session: &Arc<Session>, id: u64) -> f64 {
    let shown = ask(session, "flush_volumes", json!({ "project": id }));
    shown["multiplier"].as_f64().unwrap()
}

/// The dialog's OK with another multiplier.
fn set(session: &Arc<Session>, id: u64, multiplier: f64) {
    let shown = ask(session, "flush_volumes", json!({ "project": id }));
    ask(
        session,
        "filament_edit",
        json!({ "project": id, "op": "flush", "matrix": shown["matrix"], "multiplier": multiplier }),
    );
}

fn new_project(session: &Arc<Session>) -> u64 {
    ask(session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap()
}

fn kept(dir: &Path, model: &str) -> Value {
    let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    let settings: Value = serde_json::from_str(&text).unwrap();
    let entry = settings["printers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["machine"].as_str().unwrap().starts_with(model))
        .cloned();
    entry.unwrap_or_default()["flush_multiplier"].clone()
}

#[test]
fn the_multiplier_is_kept_with_each_printer_and_taken_on_a_switch() {
    let dir = tempfile::tempdir().unwrap();
    {
        let session = session(dir.path());
        let id = new_project(&session);
        // Nothing set: the printer preset's, 0.7 on this one.
        select(&session, id, KOBRA);
        assert_eq!(multiplier(&session, id), 0.7);
        select(&session, id, U1);
        assert_eq!(multiplier(&session, id), 1.0);
        set(&session, id, 0.45);
        assert_eq!(multiplier(&session, id), 0.45);
        assert_eq!(kept(dir.path(), U1.1), "0.45");
        // The other printer has its own, and the first keeps what was set.
        select(&session, id, KOBRA);
        assert_eq!(multiplier(&session, id), 0.7);
        assert_eq!(kept(dir.path(), KOBRA.1), Value::Null);
        assert_eq!(kept(dir.path(), U1.1), "0.45");
        select(&session, id, U1);
        assert_eq!(multiplier(&session, id), 0.45);
        // A slice reads the same.
        let fresh = new_project(&session);
        assert_eq!(multiplier(&session, fresh), 0.45);
    }
    // Across a restart, and set back to the preset's it is let go of.
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    assert_eq!(multiplier(&session, id), 0.45);
    set(&session, id, 1.0);
    assert_eq!(kept(dir.path(), U1.1), Value::Null);
    assert_eq!(multiplier(&session, id), 1.0);
}

#[test]
fn undo_puts_the_multiplier_back_only_on_the_printer_it_was_set_on() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, KOBRA);
    set(&session, id, 1.5);
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(multiplier(&session, id), 0.7);
    ask(&session, "redo", json!({ "project": id }));
    assert_eq!(multiplier(&session, id), 1.5);
    select(&session, id, U1);
    assert_eq!(multiplier(&session, id), 1.0);
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(multiplier(&session, id), 1.0);
}

/// The reference's three plate project with its settings changed.
fn project(dir: &Path, change: impl Fn(&mut serde_json::Map<String, Value>)) -> PathBuf {
    let source = std::fs::File::open(reference("tests/mcbrim_test.3mf")).unwrap();
    let mut from = zip::ZipArchive::new(source).unwrap();
    let path = dir.join("project.3mf");
    let mut to = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for at in 0..from.len() {
        let mut part = from.by_index(at).unwrap();
        let name = part.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        if name.ends_with("project_settings.config") {
            let mut settings: Value = serde_json::from_slice(&bytes).unwrap();
            change(settings.as_object_mut().unwrap());
            bytes = serde_json::to_vec(&settings).unwrap();
        }
        to.start_file(name, plain).unwrap();
        to.write_all(&bytes).unwrap();
    }
    to.finish().unwrap();
    path
}

fn texts(numbers: &[f64]) -> Value {
    json!(numbers.iter().map(f64::to_string).collect::<Vec<_>>())
}

fn two_filaments(settings: &mut serde_json::Map<String, Value>, matrix: &[f64]) {
    settings.insert("filament_colour".into(), json!(["#000000", "#FFFFFF"]));
    settings.insert("nozzle_diameter".into(), json!(["0.4", "0.4"]));
    settings.insert("flush_volumes_matrix".into(), texts(matrix));
    settings.insert("flush_multiplier".into(), json!("0.8"));
}

#[test]
fn a_table_for_each_nozzle_is_opened_as_one_with_the_larger_volumes() {
    let dir = tempfile::tempdir().unwrap();
    let path = project(dir.path(), |settings| {
        two_filaments(settings, &[0.0, 418.0, 228.0, 0.0, 0.0, 300.0, 320.0, 0.0]);
    });
    let session = session(dir.path());
    let opened = ask(&session, "project_open", json!({ "path": path }));
    assert_eq!(opened["notice"], Value::Null, "{opened}");
    let id = opened["id"].as_u64().unwrap();
    let shown = ask(&session, "flush_volumes", json!({ "project": id }));
    let count = shown["count"].as_u64().unwrap() as usize;
    let matrix = shown["matrix"].as_array().unwrap();
    assert_eq!(matrix[1], 418.0, "{shown}");
    assert_eq!(matrix[count], 320.0, "{shown}");
    assert_eq!(matrix[0], 0.0);
    // The project's own multiplier stays, and nothing is unsaved.
    assert_eq!(shown["multiplier"], 0.8);
    let listing = ask(&session, "projects", Value::Null);
    let tiles = listing["projects"].as_array().unwrap();
    let tile = tiles.iter().find(|tile| tile["id"] == id).unwrap();
    assert_eq!(tile["dirty"], false, "{tile}");
}

#[test]
fn another_printers_multiplier_does_not_reach_the_projects_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = project(dir.path(), |settings| {
        settings.insert("flush_multiplier".into(), json!("0.8"));
    });
    let session = session(dir.path());
    let id = ask(&session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(multiplier(&session, id), 0.8);
    select(&session, id, KOBRA);
    assert_eq!(multiplier(&session, id), 0.7);
    set(&session, id, 1.5);
    assert_eq!(multiplier(&session, id), 1.5);
    assert_eq!(kept(dir.path(), KOBRA.1), "1.5");
    // Back on its own settings it has what it was saved with.
    ask(
        &session,
        "project_set",
        json!({ "project": id, "source": "project" }),
    );
    assert_eq!(multiplier(&session, id), 0.8);
}

#[test]
fn a_damaged_table_is_worked_out_again_and_the_person_told() {
    let dir = tempfile::tempdir().unwrap();
    let count = {
        let session = session(dir.path());
        let path = reference("tests/mcbrim_test.3mf");
        let id = ask(&session, "project_open", json!({ "path": path }))["id"].clone();
        ask(&session, "flush_volumes", json!({ "project": id }))["count"]
            .as_u64()
            .unwrap() as usize
    };
    assert!(count > 1, "the project needs two filaments");
    let path = project(dir.path(), |settings| {
        settings.insert(
            "flush_volumes_matrix".into(),
            texts(&vec![123.0; count * count]),
        );
    });
    let session = session(dir.path());
    let opened = ask(&session, "project_open", json!({ "path": path }));
    assert_eq!(opened["notice"]["title"], "Flushing volumes", "{opened}");
    let id = opened["id"].as_u64().unwrap();
    let shown = ask(&session, "flush_volumes", json!({ "project": id }));
    let again = ask(
        &session,
        "flush_calc",
        json!({ "project": id, "colours": shown["colours"] }),
    );
    assert_eq!(shown["matrix"], again["matrix"]);
    let tiles = opened["projects"].as_array().unwrap();
    let tile = tiles.iter().find(|tile| tile["id"] == id).unwrap();
    assert_eq!(tile["dirty"], true, "{tile}");
    // Saved, it opens as any other.
    let saved = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": saved }),
    );
    ask(&session, "project_close", json!({ "id": id }));
    let opened = ask(&session, "project_open", json!({ "path": saved }));
    assert_eq!(opened["notice"], Value::Null, "{opened}");
}

#[test]
fn tables_are_told_apart_by_their_length_as_the_reference_does() {
    let one = [0.0, 5.0, 6.0, 0.0];
    let two = [0.0, 5.0, 6.0, 0.0, 0.0, 7.0, 4.0, 0.0];
    assert_eq!(read(&one, 1, 2), Read::Clean);
    assert_eq!(read(&two, 2, 2), Read::PerNozzle(vec![0.0, 7.0, 6.0, 0.0]));
    // Of another count of filaments, all the same.
    assert_eq!(read(&two, 2, 3), Read::PerNozzle(vec![0.0, 7.0, 6.0, 0.0]));
    assert_eq!(read(&two, 1, 2), Read::Clean);
    // A square is one table, whatever the nozzles.
    assert_eq!(read(&[9.0; 16], 4, 2), Read::Clean);
    assert_eq!(read(&[9.0; 16], 4, 4), Read::Damaged);
    // Noise on the diagonal is not a volume, and one filament never flushes.
    assert_eq!(read(&[1e-9, 5.0, 6.0, 0.4], 1, 2), Read::Clean);
    assert_eq!(read(&[60.0], 1, 1), Read::Clean);
    assert_eq!(read(&[60.0, 60.0], 2, 1), Read::PerNozzle(vec![0.0]));
    assert_eq!(read(&[1.0; 8], 2, 2), Read::Damaged);
    assert!(is_damaged(&[1.0; 4]) && !is_damaged(&one) && !is_damaged(&[]));
}

/// The G-code of a project: what it says of a setting.
fn sliced_with(session: &Arc<Session>, id: u64, key: &str, out: &Path) -> String {
    ask(session, "slice", json!({ "project": id }));
    loop {
        let status = ask(session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ask(
        session,
        "export",
        json!({ "project": id, "path": out.to_string_lossy() }),
    );
    let start = format!("; {key} = ");
    std::fs::read_to_string(out)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix(&start).map(str::to_owned))
        .unwrap()
}

/// A single model just opened is sliced with the multiplier set for it in
/// the dialog; with none set, with its printer's.
#[test]
fn a_lone_model_is_sliced_with_its_own_multiplier() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let out = dir.path().join("lone.gcode");
    let cube = reference("resources/handy_models/OrcaToleranceTest.stl");
    let id = ask(&session, "project_open", json!({ "path": cube }))["id"]
        .as_u64()
        .unwrap();
    select(&session, id, KOBRA);
    let sliced = || sliced_with(&session, id, "flush_multiplier", &out);
    assert_eq!((multiplier(&session, id), sliced()), (0.7, "0.7".into()));
    set(&session, id, 0.5);
    assert_eq!((multiplier(&session, id), sliced()), (0.5, "0.5".into()));
}
