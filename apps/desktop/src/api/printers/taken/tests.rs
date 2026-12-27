use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use super::super::super::Session;

const X1C: (&str, &str) = ("BBL", "Bambu Lab X1 Carbon");
const U1: (&str, &str) = ("Snapmaker", "Snapmaker U1");

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    (session.call(name, &args)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A session with both printers added, its project on the first with the
/// process named.
fn session(dir: &Path, process: &str) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    ask(
        &session,
        "set_profiles",
        json!({ "dir": profiles.to_string_lossy() }),
    );
    // The project goes to the one added last, and takes nothing along.
    for added in [&[U1][..], &[U1, X1C]] {
        let models = added.iter();
        let models = models.map(|(vendor, model)| json!({ "vendor": vendor, "model": model }));
        let models: Vec<Value> = models.collect();
        ask(&session, "printers_save", json!({ "models": models }));
    }
    ask(&session, "project_set", json!({ "process": process }));
    session
}

/// Puts the project on a printer; answers its process and what is set over
/// it.
fn to(session: &Arc<Session>, (vendor, model): (&str, &str), nozzle: &str) -> (String, Value) {
    let args = json!({ "vendor": vendor, "model": model, "variant": nozzle });
    let project = ask(session, "printer_select", args);
    let choices = &project["choices"];
    (
        choices["process"].as_str().unwrap().to_owned(),
        choices["over"].clone(),
    )
}

fn set(session: &Arc<Session>, key: &str, value: &str) {
    ask(
        session,
        "process_set",
        json!({ "key": key, "value": value }),
    );
}

const STANDARD: &str = "0.20mm Standard @BBL X1C";

#[test]
fn the_process_goes_along_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path(), STANDARD);
    set(&session, "wall_loops", "5");
    set(&session, "enable_prime_tower", "0");
    let (process, over) = to(&session, U1, "0.4");
    assert!(process.contains("U1"), "{process}");
    assert_eq!(over["wall_loops"], "5");
    // What the preset itself said goes along as well as what was set.
    let there = ask(&session, "process", json!({}));
    let count = there["set"].as_object().unwrap().len();
    assert!(count > 1, "{over}");
    // Not what is the printer's own.
    for (key, _) in over.as_object().unwrap() {
        let key = key.split('#').next().unwrap();
        assert!(!edge_config::carry::is_printers_own(key), "{key}");
        assert!(!edge_config::carry::is_motion(key), "{key}");
    }
    let said = there["taken"].as_str().unwrap();
    assert!(
        said.starts_with("Kept ") && said.ends_with(&format!("from \"{STANDARD}\" (revertable).")),
        "{said}"
    );
    // Back where it came from only what was set by hand is.
    let (process, over) = to(&session, X1C, "0.4");
    assert_eq!(process, STANDARD);
    assert_eq!(over, json!({ "wall_loops": "5" }));
}

#[test]
fn widths_and_heights_follow_the_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path(), STANDARD);
    set(&session, "layer_height", "0.24");
    set(&session, "wall_loops", "5");
    let (_, over) = to(&session, U1, "0.4");
    assert_eq!(over["layer_height"], "0.24");
    let (_, over) = to(&session, U1, "0.2");
    assert_eq!(over["wall_loops"], "5");
    for (key, _) in over.as_object().unwrap() {
        assert!(
            !edge_config::carry::is_nozzles_own(key.split('#').next().unwrap()),
            "{key}"
        );
    }
    let there = ask(&session, "process", json!({}));
    let said = there["taken"].as_str().unwrap();
    assert!(
        said.ends_with(" Line widths and layer heights follow the new nozzle size."),
        "{said}"
    );
}

#[test]
fn a_process_picked_by_hand_starts_afresh() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path(), STANDARD);
    to(&session, U1, "0.4");
    let (process, _) = to(&session, X1C, "0.4");
    assert_eq!(process, STANDARD);
    let fine = "0.16mm Optimal @BBL X1C";
    ask(&session, "project_set", json!({ "process": fine }));
    assert_eq!(ask(&session, "process", json!({}))["taken"], Value::Null);
    let (_, over) = to(&session, U1, "0.4");
    assert_eq!(over["layer_height"], "0.16");
    assert_eq!(to(&session, X1C, "0.4"), (fine.to_owned(), json!({})));
}

#[test]
fn what_does_not_go_together_waits_for_a_printer_where_it_does() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path(), STANDARD);
    // Smoothing the extrusion rate turns arcs off, which the X1 Carbon's
    // process has on and the U1's has not.
    to(&session, U1, "0.4");
    set(&session, "max_volumetric_extrusion_rate_slope", "300");
    let (_, over) = to(&session, X1C, "0.4");
    let values = ask(&session, "process", json!({}))["values"].clone();
    assert_eq!(values["enable_arc_fitting"], "1");
    assert_eq!(over, json!({}));
    let (_, over) = to(&session, U1, "0.4");
    assert_eq!(over["max_volumetric_extrusion_rate_slope"], "300");
}

/// A filament the new nozzle has nothing of the name of is another's until
/// the project is back, and that is said.
#[test]
fn a_filament_another_stands_in_for_is_said_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path(), STANDARD);
    to(&session, U1, "0.4");
    let had = json!([
        "Generic PLA @U1 0.4 nozzle",
        "Snapmaker PLA @U1",
        "Generic PETG @U1 0.4 nozzle"
    ]);
    ask(&session, "project_set", json!({ "filaments": had }));
    let filaments = || ask(&session, "project", json!({}))["choices"]["filaments"].clone();
    let said = || ask(&session, "process", json!({}))["taken"].clone();
    to(&session, U1, "0.2");
    assert_eq!(filaments()[1], "Generic PLA @U1 0.2 nozzle");
    let line = "Filament 2 now uses \"Generic PLA @U1 0.2 nozzle\": there is no \
                \"Snapmaker PLA\" for Snapmaker U1 (0.2 nozzle).";
    let text = said().as_str().unwrap().to_owned();
    assert!(text.ends_with(line), "{text}");
    assert_eq!(text.matches("Filament ").count(), 1, "{text}");
    to(&session, U1, "0.4");
    // (A fourth came for the fourth nozzle.)
    assert_eq!(filaments()[1], "Snapmaker PLA @U1");
    assert!(!said().to_string().contains("Filament "));
    // One picked by hand in its place stays.
    to(&session, U1, "0.2");
    let picked = json!([
        "Generic PLA @U1 0.2 nozzle",
        "Generic PETG @U1 0.2 nozzle",
        "Generic PETG @U1 0.2 nozzle"
    ]);
    ask(&session, "project_set", json!({ "filaments": picked }));
    to(&session, U1, "0.4");
    assert_eq!(filaments()[1], "Generic PETG @U1 0.4 nozzle");
}
