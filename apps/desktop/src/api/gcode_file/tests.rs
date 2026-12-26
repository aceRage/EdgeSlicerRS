//! A G-code file and a sliced file without objects, opened through the
//! session.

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

fn sliced(session: &Arc<Session>) -> u64 {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(SMALL);
    let id = ask(session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    ask(session, "slice", json!({}));
    loop {
        let status = ask(session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            return id;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn near(a: &Value, b: &Value, by: f64) -> bool {
    (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() <= by * b.as_f64().unwrap().abs()
}

/// Whether an entry of the menu can be used.
fn enabled(menu: &Value, id: &str) -> Option<bool> {
    match menu {
        Value::Object(entry) if entry.get("id").is_some_and(|own| own == id) => {
            entry["enabled"].as_bool()
        }
        Value::Object(entry) => entry.values().find_map(|value| enabled(value, id)),
        Value::Array(entries) => entries.iter().find_map(|value| enabled(value, id)),
        _ => None,
    }
}

/// What the page is told of a project that is only looked at, against the
/// slice its file was written from.
fn is_the_print(session: &Arc<Session>, opened: &Value, slice: &[Value; 3]) {
    assert_eq!(opened["preview_only"], true, "{opened}");
    let id = &opened["id"];
    let project = ask(session, "project", json!({ "project": id }));
    assert_eq!(project["preview_only"], true);
    assert_eq!([&project["empty"], &project["dirty"]], [false, false]);
    assert_eq!(project["sliced"], true);
    assert_eq!(project["tab"], "preview");
    let [summary, index, lines] = slice;
    let own = ask(session, "summary", json!({ "project": id }));
    assert_eq!(own["layers"], summary["layers"]);
    assert_eq!(own["filaments"], summary["filaments"]);
    assert_eq!(own["colours"], summary["colours"]);
    for key in ["filament_m", "grams", "minutes"] {
        let (own, told) = (&own["gcode"][key], &summary["gcode"][key]);
        assert!(near(own, told, 0.02), "{key}: {own} {told}");
    }
    let [cost, told] = [&own, summary].map(|of| &of["gcode"]["costs"]);
    assert!(near(&cost["total"], &told["total"], 0.02), "{cost} {told}");
    let mut own = ask(session, "toolpath", json!({ "project": id }));
    let mut told = index.clone();
    for of in [&mut own, &mut told] {
        of.as_object_mut().unwrap().retain(|key, _| key != "run");
    }
    assert_eq!(own["pace"]["seconds"], told["pace"]["seconds"]);
    assert_eq!(own["counts"], told["counts"]);
    assert_eq!(
        [&own["box"], &own["layers"]],
        [&told["box"], &told["layers"]]
    );
    let count = json!({ "project": id, "from": 1, "count": 200 });
    assert_eq!(ask(session, "gcode_lines", count)["lines"], lines["lines"]);
    assert_eq!([&own["file"], &told["file"]], [true, false]);
    // There is nothing to slice in it, and no project to save; it can be
    // written again.
    assert!(session.call("slice", &json!({ "project": id })).is_err());
    let refused = session.call("project_save", &json!({ "project": id, "suggest": true }));
    assert!(refused.unwrap_err().contains("no project to save"));
    let menu = ask(session, "menu", json!({ "tab": "preview", "window": true }));
    let on = |id: &str| enabled(&menu, id).unwrap_or_else(|| panic!("no {id}"));
    assert!(on("export.gcode") && on("file.new"));
    assert!(!on("export.plate_sliced") && !on("file.save") && !on("file.save_as"));
}

#[test]
fn a_gcode_file_is_looked_at_as_it_was_sliced() {
    let session = Arc::new(Session::new(None));
    // What a filament costs is in the file only where that is asked for.
    let prices = json!({ "key": "gcode_include_filament_prices", "value": true });
    ask(&session, "preference_set", prices);
    let id = sliced(&session);
    let slice = [
        ask(&session, "summary", json!({ "project": id })),
        ask(&session, "toolpath", json!({ "project": id })),
        ask(
            &session,
            "gcode_lines",
            json!({ "project": id, "from": 1, "count": 200 }),
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("small.GCODE");
    ask(&session, "export", json!({ "project": id, "path": path }));
    let opened = ask(&session, "project_open", json!({ "path": path }));
    is_the_print(&session, &opened, &slice);
    let project = ask(&session, "project", json!({ "project": opened["id"] }));
    assert_eq!(
        [&project["name"], &project["file"]],
        ["small", "small.GCODE"]
    );
    // Opened again it is shown, not read twice.
    let again = ask(&session, "project_open", json!({ "path": path }));
    assert_eq!(
        [&again["id"], &again["already"]],
        [&opened["id"], &json!(true)]
    );
    // Written again as it is.
    let copy = dir.path().join("copy.gcode");
    ask(
        &session,
        "export",
        json!({ "project": opened["id"], "path": copy }),
    );
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&path).unwrap());

    // The sliced file of the same plate holds no objects either.
    let out = dir.path().join("plate.gcode.3mf");
    let written = ask(
        &session,
        "export_sliced",
        json!({ "project": id, "path": out }),
    );
    let opened = ask(&session, "project_open", json!({ "path": written["path"] }));
    is_the_print(&session, &opened, &slice);
}

#[test]
fn a_file_that_is_no_print_is_refused() {
    let session = Arc::new(Session::new(None));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("none.gcode");
    let refused = |path: &Path| {
        session
            .call("project_open", &json!({ "path": path }))
            .unwrap_err()
    };
    let told = format!("The selected file:\n{}\n", shown(&path));
    assert_eq!(refused(&path), format!("{told}does not exist."));
    std::fs::write(&path, "; nothing\nG28\nG1 X10 Y10 F3000\n").unwrap();
    let said = refused(&path);
    assert!(
        said.starts_with(&told) && said.ends_with("not contain valid G-code."),
        "{said}"
    );
    let projects = ask(&session, "projects", Value::Null);
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    assert_eq!(projects["projects"][0]["preview_only"], false);

    // One that does not say its settings is shown all the same.
    std::fs::write(
        &path,
        "G1 Z0.2 F600\nG1 X10 Y10 F3000\nG1 X20 Y10 E1 F1200\n",
    )
    .unwrap();
    let opened = ask(&session, "project_open", json!({ "path": path }));
    let summary = ask(&session, "summary", json!({ "project": opened["id"] }));
    assert_eq!(summary["gcode"]["filament_m"], 0.001);
    assert_eq!(summary["gcode"]["grams"], Value::Null);
    assert_eq!(summary["remarks"].as_array().unwrap().len(), 1);
}
