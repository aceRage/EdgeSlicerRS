//! Slices compared through the session.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn slice(session: &Arc<Session>, id: &Value) {
    ask(session, "slice", json!({ "project": id }));
    loop {
        let status = ask(session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// How many lines a layer's answer holds of each kind.
fn counts(bytes: &[u8]) -> [usize; 4] {
    assert_eq!(&bytes[..4], LINES);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let counts = [4, 8, 12, 16].map(word);
    assert_eq!(bytes.len(), 20 + 16 + counts.iter().sum::<usize>() * 16);
    counts
}

#[test]
fn the_last_slices_are_set_against_each_other() {
    let session = Arc::new(Session::new(None));
    assert_eq!(
        ask(&session, "compare_list", Value::Null)["kept"],
        json!([])
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(SMALL);
    let id = ask(&session, "project_open", json!({ "path": path }))["id"].clone();
    slice(&session, &id);
    ask(
        &session,
        "project_set",
        json!({ "project": id, "wall_loops": 4 }),
    );
    slice(&session, &id);
    let kept = ask(&session, "compare_list", Value::Null)["kept"].clone();
    let [new, old] = [&kept[0], &kept[1]];
    assert_eq!(kept.as_array().unwrap().len(), 2);
    assert_eq!([&new["plate"], &new["project"]], [&json!(1), &id]);
    assert_eq!(new["name"], "twopart_groups");

    let pair = json!({ "a": old["id"], "b": new["id"] });
    let found = ask(&session, "compare", pair.clone());
    let settings = found["settings"].as_array().unwrap();
    let walls = settings.iter().find(|row| row[0] == "wall_loops");
    assert_eq!(walls.map(|row| &row[2]), Some(&json!("4")), "{settings:?}");
    let [a, b] = [0, 1].map(|at| found["stats"]["grams"][at].as_f64().unwrap());
    assert!(b > a, "{a} {b}");
    let walls = (found["features"].as_array().unwrap().iter())
        .find(|row| row["feature"] == "Inner wall")
        .unwrap();
    assert!(walls["grams"][1].as_f64() > walls["grams"][0].as_f64());
    let biggest = &found["layers"][found["biggest"].as_u64().unwrap() as usize];
    assert_eq!(biggest["changed"], true);
    let lines = |keys: Value| {
        let args = json!({ "a": pair["a"], "b": pair["b"], "keys": keys });
        counts(&session.call_bytes("compare_lines", &args).unwrap())
    };
    let [_, _, a, b] = lines(biggest["keys"].clone());
    assert!(a + b > 0);
    // A layer against nothing, and a slice against itself.
    let [both, moved, a, b] = lines(json!([biggest["keys"][0], null]));
    assert!(a > 0 && both + moved + b == 0);
    let same = ask(
        &session,
        "compare",
        json!({ "a": old["id"], "b": old["id"] }),
    );
    assert_eq!(same["biggest"], Value::Null);
    assert_eq!(
        [&same["settings"], &same["stats"]["seconds"][0]],
        [&json!([]), &same["stats"]["seconds"][1]]
    );

    // The file written of the last slice is that slice again.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("written.gcode");
    ask(&session, "export", json!({ "project": id, "path": path }));
    let opened = ask(&session, "compare_open", json!({ "path": path }));
    assert_eq!(opened["kept"][0]["name"], "written");
    let found = ask(
        &session,
        "compare",
        json!({ "a": new["id"], "b": opened["id"] }),
    );
    assert_eq!(found["settings"], json!([]));
    assert!((found["layers"].as_array().unwrap().iter()).all(|layer| layer["changed"] == false));
    let [a, b] = [0, 1].map(|at| found["stats"]["seconds"][at].as_f64().unwrap());
    assert!((a - b).abs() < 1e-6 * a, "{a} {b}");

    // Eight are kept, the oldest let go first; files are counted apart.
    for _ in 0..KEPT {
        ask(&session, "compare_open", json!({ "path": path }));
    }
    let kept = ask(&session, "compare_list", Value::Null)["kept"].clone();
    assert_eq!(kept.as_array().unwrap().len(), KEPT + 2);
    let gone = json!({ "a": opened["id"], "b": new["id"] });
    assert!(session.call("compare", &gone).is_err());
}

#[test]
fn a_file_with_nothing_to_compare_is_refused() {
    let session = Arc::new(Session::new(None));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("none.gcode");
    let refused = || {
        session
            .call("compare_open", &json!({ "path": path }))
            .unwrap_err()
    };
    assert!(refused().starts_with("File not found: "));
    std::fs::write(&path, "G28\n").unwrap();
    assert!(refused().starts_with("No extrusion moves found in: "));
    let path = dir.path().join("none.3mf");
    std::fs::write(&path, "no archive").unwrap();
    let refused = session
        .call("compare_open", &json!({ "path": path }))
        .unwrap_err();
    assert!(refused.starts_with("Unable to open 3mf archive: "));
}
