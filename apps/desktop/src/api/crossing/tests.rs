//! Every way out of the app with a plate whose paths cross, and with one
//! whose do not. No printer is contacted: past the question each send stops
//! at having no printer.

use std::path::Path;

use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// Two boxes, the second `gap` mm beside the first, as two objects.
fn pair(session: &Arc<Session>, dir: &Path, gap: f32) {
    let path = dir.join(format!("pair{gap}.stl"));
    let mut text = String::from("solid pair\n");
    for x in [100.0, 120.0 + gap] {
        for face in [
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ] {
            text.push_str("facet normal 0 0 0\nouter loop\n");
            for corner in face {
                let at = |axis: i32, size: f32| if corner >> axis & 1 == 1 { size } else { 0.0 };
                text.push_str(&format!(
                    "vertex {} {} {}\n",
                    x + at(0, 20.0),
                    100.0 + at(1, 20.0),
                    at(2, 2.0)
                ));
            }
            text.push_str("endloop\nendfacet\n");
        }
    }
    text.push_str("endsolid pair\n");
    std::fs::write(&path, text).unwrap();
    ask(session, "project_open", json!({ "path": path }));
    let object = ask(session, "scene", json!({}))["objects"][0]["id"].clone();
    ask(
        session,
        "scene_edit",
        json!({ "op": "split_objects", "object": object }),
    );
}

fn sliced(session: &Arc<Session>) {
    ask(session, "slice", json!({}));
    loop {
        let status = ask(session, "status", json!({}));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Each way out, and what stops it past the question; none for the two that
/// write a file, at `path`.
fn ways_out(path: &Path) -> [(&'static str, Value); 6] {
    let sliced = path.with_extension("3mf");
    [
        ("export", json!({ "path": path })),
        ("export_sliced", json!({ "path": sliced })),
        ("export_sliced", json!({ "path": sliced, "all": true })),
        ("bambu_connect_send", json!({})),
        ("bambu_send", json!({})),
        ("print_send", json!({ "name": "a.gcode", "start": true })),
    ]
}

#[test]
fn no_way_out_lets_crossing_paths_through_unasked() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    pair(&session, dir.path(), -5.0);
    sliced(&session);
    let asked = ask(&session, "crossing", json!({}));
    assert_eq!(asked["plates"].as_array().unwrap().len(), 1, "{asked}");
    let between = &asked["plates"][0]["between"];
    assert_ne!(between[0], between[1]);
    let at = asked["plates"][0]["at"].as_str().unwrap();
    assert!(at.starts_with("Layer 1, 0."), "{at}");
    assert!(asked["text"].as_str().unwrap().contains("nozzle may hit"));

    let path = dir.path().join("out.gcode");
    for (name, args) in ways_out(&path) {
        let answer = ask(&session, name, args.clone());
        assert_eq!(answer, json!({ "crossing": asked }), "{name}");
        // Neither a yes to something else nor another slice's number.
        for other in [json!(true), json!("0")] {
            let mut args = args.clone();
            args["crossing"] = other;
            args["confirmed"] = json!(true);
            let answer = ask(&session, name, args);
            assert_eq!(answer, json!({ "crossing": asked }), "{name}");
        }
    }
    assert!(!path.exists() && !path.with_extension("3mf").exists());
    assert_eq!(ask(&session, "print_queue", json!({}))["jobs"], json!([]));
    // A name for the file is no way out.
    let name = ask(&session, "export_sliced", json!({ "suggest": true }));
    assert!(name["suggested"].is_string());

    // Told to go on, each does what it does.
    for (name, mut args) in ways_out(&path) {
        args["crossing"] = asked["slice"].clone();
        args["replace"] = json!(true);
        match session.call(name, &args) {
            Ok(answer) => {
                assert!(answer.get("crossing").is_none(), "{name}: {answer}");
                let written = args["path"].as_str().unwrap();
                assert!(Path::new(written).exists(), "{name}");
                std::fs::remove_file(written).unwrap();
            }
            Err(error) => assert!(
                args.get("path").is_none() && error.to_lowercase().contains("printer"),
                "{name}: {error}"
            ),
        }
    }

    // Sliced again, it is asked again.
    ask(&session, "project_set", json!({ "wall_loops": 3 }));
    sliced(&session);
    let old = json!({ "path": path, "crossing": asked["slice"] });
    let anew = ask(&session, "export", old);
    assert!(anew["crossing"]["slice"].is_string(), "{anew}");
    assert_ne!(anew["crossing"]["slice"], asked["slice"]);
    assert!(!path.exists());
}

#[test]
fn paths_that_do_not_cross_are_not_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    pair(&session, dir.path(), 5.0);
    assert_eq!(ask(&session, "crossing", json!({})), Value::Null);
    sliced(&session);
    assert_eq!(ask(&session, "crossing", json!({})), Value::Null);
    let path = dir.path().join("out.gcode");
    for (name, args) in ways_out(&path) {
        match session.call(name, &args) {
            Ok(answer) => {
                assert!(answer.get("crossing").is_none(), "{name}: {answer}");
                assert!(answer["bytes"].as_u64() > Some(0) || answer["exists"] == true);
            }
            Err(error) => assert!(error.to_lowercase().contains("printer"), "{name}: {error}"),
        }
    }
    assert!(path.exists() && path.with_extension("3mf").exists());
}

/// A printer's stand-in gets the file on OK, and nothing before.
#[test]
fn a_printer_is_sent_nothing_until_it_is_answered() {
    let (printer, shared) = crate::hosts::mock::u1(Default::default());
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    pair(&session, dir.path(), -5.0);
    let machine = json!({ "vendor": "Snapmaker", "machine": "Snapmaker U1 (0.4 nozzle)" });
    let presets = ask(&session, "presets", machine.clone());
    let mut chosen = machine;
    chosen["source"] = json!("presets");
    chosen["process"] = presets["processes"][0].clone();
    chosen["filaments"] = json!([presets["filaments"][0]]);
    ask(&session, "project_set", chosen);
    ask(
        &session,
        "print_host_set",
        json!({ "host_type": "octoprint", "print_host": printer.address() }),
    );
    sliced(&session);
    let mut args = json!({ "name": "pair", "start": false });
    let asked = ask(&session, "print_send", args.clone());
    let slice = asked["crossing"]["slice"].clone();
    assert!(slice.is_string(), "{asked}");
    assert_eq!(ask(&session, "print_queue", json!({}))["jobs"], json!([]));
    assert_eq!(shared.lock().unwrap().files.len(), 0);

    args["crossing"] = slice;
    let sent = ask(&session, "print_send", args);
    assert!(sent["crossing"].is_null(), "{sent}");
    loop {
        let queue = ask(&session, "print_queue", json!({}));
        if queue["busy"] == false {
            assert_eq!(queue["jobs"][0]["said"], "Completed", "{queue}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(shared.lock().unwrap().files.len(), 1);
}
