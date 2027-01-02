use std::{path::Path, sync::Arc, time::Duration};

use serde_json::{Value, json};

use super::{MAKERS, Makers, Session};

const CUBE: &str = "../../reference/EdgeSlicer/resources/handy_models/3DBenchy.3mf";

fn session_in(data: &Path) -> Arc<Session> {
    Arc::new(Session::with_settings(None, Some(data.into())))
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// The state once no scan runs.
fn settled(session: &Arc<Session>) -> Value {
    for _ in 0..500 {
        let state = ask(session, "library_state", json!({}));
        if state["scanning"] == false {
            return state;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the scan did not end");
}

fn names(session: &Arc<Session>, args: Value) -> Vec<String> {
    (ask(session, "library_files", args)["cards"]
        .as_array()
        .unwrap()
        .iter())
    .map(|card| card["name"].as_str().unwrap().to_owned())
    .collect()
}

/// A folder of models, and one for the settings.
fn places() -> (tempfile::TempDir, tempfile::TempDir) {
    let (models, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::create_dir(models.path().join("sub")).unwrap();
    std::fs::copy(CUBE, models.path().join("boat.3mf")).unwrap();
    let facet = "facet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 9 0 0\nvertex 0 9 4\nendloop\nendfacet\n";
    std::fs::write(
        models.path().join("sub/plate.stl"),
        format!("solid a\n{facet}endsolid a\n"),
    )
    .unwrap();
    std::fs::write(models.path().join("sub/broken.obj"), "nothing").unwrap();
    (models, data)
}

#[test]
fn a_folder_is_added_listed_tagged_and_removed() {
    let (models, data) = places();
    let session = session_in(data.path());
    // Nothing is there, and nothing is scanned, until a folder is added.
    let state = ask(&session, "library_state", json!({ "look": true }));
    assert_eq!(
        (&state["folders"], &state["scanning"]),
        (&json!([]), &json!(false))
    );
    for wrong in ["none", "sub/plate.stl"] {
        let path = models.path().join(wrong);
        assert!(
            session
                .call("library_folder_add", &json!({ "path": path }))
                .is_err()
        );
    }
    assert!(
        session
            .call("library_folder_add", &json!({ "path": "." }))
            .is_err()
    );

    ask(
        &session,
        "library_folder_add",
        json!({ "path": models.path() }),
    );
    ask(
        &session,
        "library_folder_add",
        json!({ "path": models.path() }),
    );
    let state = settled(&session);
    let folder = &state["folders"][0];
    assert_eq!(
        (state["folders"].as_array().unwrap().len(), &state["files"]),
        (1, &json!(3))
    );
    assert_eq!(
        (&folder["reach"], &folder["files"]),
        (&json!("whole"), &json!(3))
    );
    let by_name = || json!({ "sort": "name" });
    assert_eq!(names(&session, by_name()).len(), 3);
    assert_eq!(
        names(
            &session,
            json!({ "text": "sub", "sort": "name", "from": 1 })
        ),
        ["plate.stl"]
    );

    // Tags show at once, and so are found.
    let path = folder["path"].clone();
    ask(
        &session,
        "library_folder_set",
        json!({ "path": path, "category": " Boats ", "license": "Mine" }),
    );
    let found = ask(
        &session,
        "library_files",
        json!({ "picked": { "type": ["stl"] } }),
    );
    assert_eq!((&found["total"], &found["of"]), (&json!(1), &json!(3)));
    assert_eq!(found["cards"][0]["category"], "Boats");
    assert_eq!(
        found["groups"]["license"],
        json!([{ "value": "Mine", "files": 1, "picked": false }])
    );
    assert!(
        session
            .call("library_files", &json!({ "picked": { "x": [] } }))
            .is_err()
    );

    // Without the folders in it.
    ask(
        &session,
        "library_folder_set",
        json!({ "path": path, "recursive": false }),
    );
    settled(&session);
    assert_eq!(names(&session, by_name()), ["boat.3mf"]);

    // Another run has the folders, and the files before any scan.
    drop(session);
    let session = session_in(data.path());
    assert_eq!(ask(&session, "library_state", json!({}))["files"], 1);
    ask(&session, "library_folder_remove", json!({ "path": path }));
    assert_eq!(settled(&session)["files"], 0);
    assert!(models.path().join("boat.3mf").is_file());
}

#[test]
fn a_hidden_file_is_gone_until_all_are_shown_again() {
    let (models, data) = places();
    let session = session_in(data.path());
    ask(
        &session,
        "library_folder_add",
        json!({ "path": models.path() }),
    );
    settled(&session);
    let card = ask(&session, "library_files", json!({ "text": "boat" }))["cards"][0].clone();
    assert!(
        session
            .library_file(card["id"].as_str().unwrap())
            .unwrap()
            .is_file()
    );
    let state = ask(&session, "library_hide", json!({ "id": card["id"] }));
    assert_eq!((&state["hidden"], &state["files"]), (&json!(1), &json!(2)));
    // Nothing more can be asked of it, nor of a file that is none of these.
    for id in [card["id"].as_str().unwrap(), "0", "/etc/hosts"] {
        assert!(session.library_file(id).is_err());
        assert!(
            session
                .call_bytes("library_cover", &json!({ "id": id }))
                .is_err()
        );
    }
    ask(&session, "library_scan", json!({}));
    assert_eq!(settled(&session)["hidden"], 1);
    assert_eq!(ask(&session, "library_unhide", json!({}))["files"], 3);
}

#[test]
fn covers_are_read_drawn_and_kept() {
    let (models, data) = places();
    let session = session_in(data.path());
    ask(
        &session,
        "library_folder_add",
        json!({ "path": models.path() }),
    );
    settled(&session);
    let id = |text: &str| {
        ask(&session, "library_files", json!({ "text": text }))["cards"][0]["id"].clone()
    };
    let cover = |id: &Value| {
        session
            .call_bytes("library_cover", &json!({ "id": id }))
            .unwrap()
    };
    let (boat, plate, broken) = (id("boat"), id("plate"), id("broken"));
    assert!(cover(&plate).starts_with(b"\x89PNG"));
    assert!(cover(&broken).is_empty());
    let first = cover(&boat);
    let kept = || {
        std::fs::read_dir(data.path().join("library/covers"))
            .unwrap()
            .count()
    };
    assert_eq!(kept(), 3);
    assert_eq!(cover(&boat), first);

    // Offline, a file's cover is the one that was kept.
    let away = models.path().with_extension("away");
    std::fs::rename(models.path(), &away).unwrap();
    ask(&session, "library_scan", json!({}));
    let state = settled(&session);
    assert_eq!(
        (&state["folders"][0]["reach"], &state["files"]),
        (&json!("offline"), &json!(3))
    );
    assert!(cover(&plate).starts_with(b"\x89PNG"));
    std::fs::rename(&away, models.path()).unwrap();
    assert_eq!(kept(), 3);
}

#[test]
fn what_waits_for_a_place_is_let_go_when_the_page_turns() {
    let makers = Arc::new(Makers::default());
    let places: Vec<_> = (0..MAKERS).map(|_| makers.place(0).unwrap()).collect();
    let waiting = {
        let makers = makers.clone();
        std::thread::spawn(move || makers.place(0).is_none())
    };
    std::thread::sleep(Duration::from_millis(20));
    let stop = super::lock(&makers.stop).clone();
    makers.rest();
    assert!(waiting.join().unwrap());
    assert!(stop.load(super::Relaxed));
    drop(places);
    assert!(makers.place(0).is_none() && makers.place(1).is_some());
}
