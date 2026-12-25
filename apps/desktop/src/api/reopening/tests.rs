//! The open projects kept for the next run.

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";
const THREE_PLATES: &str = "tests/mcbrim_test.3mf";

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

fn run(dir: &Path) -> Arc<Session> {
    Arc::new(Session::with_settings(None, Some(dir.to_owned())))
}

/// Each open project: its name, whether it has unsaved changes, its plate.
fn strip(listing: &Value) -> Vec<(String, bool, Value)> {
    (listing["projects"].as_array().unwrap().iter())
        .map(|project| {
            (
                project["name"].as_str().unwrap().to_owned(),
                project["dirty"] == true,
                project["plate"].clone(),
            )
        })
        .collect()
}

/// A run with two projects open: one as it was saved, one changed.
fn two_open(dir: &Path) -> Arc<Session> {
    let session = run(dir);
    let small = dir.join("small.3mf");
    std::fs::copy(reference(SMALL), &small).unwrap();
    ask(&session, "project_open", json!({ "path": small }));
    ask(
        &session,
        "project_open",
        json!({ "path": reference(THREE_PLATES) }),
    );
    ask(&session, "project_set", json!({ "wall_loops": 4 }));
    ask(&session, "project_set", json!({ "plate": 2 }));
    session
}

fn asked_for(session: &Arc<Session>) {
    let args = json!({ "key": REOPEN, "value": "true" });
    ask(session, "preference_set", args);
}

#[test]
fn projects_come_back_as_they_were_and_once() {
    let dir = tempfile::tempdir().unwrap();
    let session = two_open(dir.path());
    let was = ask(&session, "projects", Value::Null);
    assert_eq!(strip(&was).len(), 2);

    // Off until asked for.
    assert_eq!(ask(&session, "session_keep", Value::Null)["kept"], 0);
    assert!(!dir.path().join("session").exists());
    asked_for(&session);
    // The first is shown as the app closes.
    let first = was["projects"][0]["id"].clone();
    ask(&session, "project_select", json!({ "id": first }));
    let kept = ask(&session, "session_keep", Value::Null);
    assert_eq!(kept, json!({ "kept": 2, "failed": [] }));

    let next = run(dir.path());
    let back = ask(&next, "session_reopen", Value::Null);
    assert_eq!(back["failed"], json!([]));
    assert_eq!(strip(&back), strip(&was));
    assert_eq!(back["active"], back["projects"][0]["id"]);
    // Saved to the file it came from, and changed as it was.
    assert_eq!(back["projects"][0]["path"], was["projects"][0]["path"]);
    let second = back["projects"][1]["id"].clone();
    let process = ask(&next, "process", json!({ "project": second }));
    assert_eq!(process["values"]["wall_loops"], "4");
    // The files have done their work: another start has nothing to open.
    let left = std::fs::read_dir(dir.path().join("session")).unwrap();
    assert_eq!(left.count(), 0);
    let after = ask(&run(dir.path()), "session_reopen", Value::Null);
    assert_eq!(after["reopened"], json!([]));
    assert_eq!(after["projects"].as_array().unwrap().len(), 1);
}

#[test]
fn a_file_the_app_is_started_with_stays_in_front() {
    let dir = tempfile::tempdir().unwrap();
    let session = two_open(dir.path());
    asked_for(&session);
    ask(&session, "session_keep", Value::Null);
    let next = run(dir.path());
    let bare = reference("resources/handy_models/OrcaToleranceTest.stl");
    let opened = ask(&next, "project_open", json!({ "path": bare }));
    let back = ask(&next, "session_reopen", Value::Null);
    assert_eq!(back["projects"].as_array().unwrap().len(), 3);
    assert_eq!(back["active"], opened["active"]);
}

#[test]
fn a_copy_that_cannot_be_opened_is_named_and_left_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let session = two_open(dir.path());
    asked_for(&session);
    ask(&session, "session_keep", Value::Null);
    let broken = dir.path().join("session").join("2.3mf");
    std::fs::write(&broken, "not a project").unwrap();

    let next = run(dir.path());
    let back = ask(&next, "session_reopen", Value::Null);
    assert_eq!(back["reopened"].as_array().unwrap().len(), 1);
    let failed = back["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["name"], "mcbrim_test");
    assert_eq!(failed[0]["copy"], json!(shown(&broken)));
    // The next close does not write over it.
    ask(&next, "session_keep", Value::Null);
    assert_eq!(std::fs::read(&broken).unwrap(), b"not a project");
    let again = ask(&run(dir.path()), "session_reopen", Value::Null);
    assert_eq!(again["reopened"].as_array().unwrap().len(), 1);
}

#[test]
fn a_change_to_what_is_sliced_is_counted() {
    let session = Arc::new(Session::new(None));
    let changed = || {
        ask(&session, "project", Value::Null)["changed"]
            .as_u64()
            .unwrap()
    };
    ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    );
    let was = changed();
    ask(&session, "project_set", json!({ "wall_loops": 5 }));
    let then = changed();
    assert!(then > was, "{then} after {was}");
    assert_eq!(changed(), then, "looking changes nothing");
}
