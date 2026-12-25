use std::sync::Arc;

use super::*;
use crate::api::bringing::tests::{add, ask, begin, block, objects, size};

/// What the page does for a reload: asks for files until none is missing,
/// each answered by `pick`, then makes the edit. Answers it and the names
/// asked for.
fn reload(
    session: &Arc<Session>,
    mut which: Value,
    pick: impl Fn(&str) -> Option<PathBuf>,
) -> (Value, Vec<String>) {
    let mut asked = Vec::new();
    which["found"] = json!([]);
    loop {
        let told = ask(session, "reload_files", which.clone());
        let missing = &told["missing"];
        if missing.is_null() {
            which["op"] = "reload".into();
            return (ask(session, "scene_edit", which), asked);
        }
        let name = missing["name"].as_str().unwrap();
        asked.push(name.to_owned());
        let to = pick(name);
        (which["found"].as_array_mut().unwrap()).push(json!({ "from": missing["from"], "to": to }));
    }
}

fn id(session: &Arc<Session>, object: usize) -> Value {
    ask(session, "scene", json!({}))["objects"][object]["id"].clone()
}

#[test]
fn an_object_is_read_from_its_file_again_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let path = block(dir.path(), "one.stl", [0.0; 3], [20.0, 20.0, 4.0]);
    add(&session, &begin(&session, &[&path]));
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"][0]["part_list"][0]["file"], "one.stl");
    block(dir.path(), "one.stl", [0.0; 3], [30.0, 20.0, 8.0]);
    let which = json!({ "objects": [id(&session, 0)] });
    let (done, asked) = reload(&session, which, |_| panic!("it is where it was"));
    assert_eq!(
        (done["done"].as_str(), asked.len()),
        (Some("Reload from disk"), 0)
    );
    assert_eq!(done["notice"], Value::Null);
    assert_eq!(size(objects(&session)[0].2), [3000, 2000, 800]);
    ask(&session, "undo", json!({}));
    assert_eq!(size(objects(&session)[0].2), [2000, 2000, 400]);
    // Gone, and nothing picked for it: nothing is done.
    std::fs::remove_file(&path).unwrap();
    let which = json!({ "all": true });
    let (done, asked) = reload(&session, which, |_| None);
    assert_eq!(
        (&done["done"], asked),
        (&Value::Null, vec!["one.stl".to_owned()])
    );
}

#[test]
fn files_that_moved_are_picked_once_and_found_together() {
    let (was, now) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let session = Arc::new(Session::new(None));
    let names = ["a.stl", "b.stl", "c.stl"];
    for name in names {
        let path = block(was.path(), name, [0.0; 3], [10.0, 10.0, 2.0]);
        add(&session, &begin(&session, &[&path]));
        std::fs::remove_file(&path).unwrap();
    }
    for name in &names[1..] {
        block(now.path(), name, [0.0; 3], [12.0, 10.0, 2.0]);
    }
    let other = block(now.path(), "other.stl", [0.0; 3], [7.0, 7.0, 7.0]);
    // The last is picked, the one beside it found with it, and another file
    // is picked for the first.
    let (done, asked) = reload(&session, json!({ "all": true }), |name| {
        Some(match name {
            "a.stl" => other.clone(),
            name => now.path().join(name),
        })
    });
    assert_eq!(asked, ["c.stl", "a.stl"]);
    assert_eq!(done["done"], "Reload all");
    let found = objects(&session);
    assert_eq!(found[0].0, "other.stl");
    assert_eq!(size(found[0].2), [700, 700, 700]);
    for (at, name) in [(1, "b.stl"), (2, "c.stl")] {
        assert_eq!(
            (found[at].0.as_str(), size(found[at].2)),
            (name, [1200, 1000, 200])
        );
    }
}

#[test]
fn what_cannot_be_read_again_is_said_and_the_rest_done() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let good = block(dir.path(), "good.stl", [0.0; 3], [10.0, 10.0, 2.0]);
    let bad = block(dir.path(), "bad.stl", [0.0; 3], [10.0, 10.0, 2.0]);
    add(&session, &begin(&session, &[&good]));
    add(&session, &begin(&session, &[&bad]));
    block(dir.path(), "good.stl", [0.0; 3], [14.0, 10.0, 2.0]);
    std::fs::write(&bad, "solid nothing\nendsolid nothing\n").unwrap();
    let (done, _) = reload(&session, json!({ "all": true }), |_| None);
    assert_eq!(done["done"], "Reload all");
    assert_eq!(done["notice"]["title"], "Error during reload");
    let said = done["notice"]["text"].as_str().unwrap();
    assert!(
        said.starts_with("Unable to reload:\n") && said.contains("bad.stl"),
        "{said}"
    );
    assert!(!said.contains("good.stl"), "{said}");
    let found = objects(&session);
    assert_eq!(size(found[0].2), [1400, 1000, 200]);
    assert_eq!(size(found[1].2), [1000, 1000, 200]);
}

#[test]
fn a_project_knows_its_parts_files_when_it_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let path = block(dir.path(), "one.stl", [0.0; 3], [20.0, 20.0, 4.0]);
    add(&session, &begin(&session, &[&path]));
    let project = dir.path().join("saved.3mf");
    ask(&session, "project_save", json!({ "path": project }));
    block(dir.path(), "one.stl", [0.0; 3], [25.0, 20.0, 4.0]);
    // Moved with its folder, it is found beside the project.
    let moved = tempfile::tempdir().unwrap();
    for name in ["one.stl", "saved.3mf"] {
        std::fs::rename(dir.path().join(name), moved.path().join(name)).unwrap();
    }
    let session = Arc::new(Session::new(None));
    ask(
        &session,
        "project_open",
        json!({ "path": moved.path().join("saved.3mf") }),
    );
    let which = json!({ "objects": [id(&session, 0)] });
    reload(&session, which, |name| {
        panic!("{name} is beside the project")
    });
    assert_eq!(size(objects(&session)[0].2), [2500, 2000, 400]);
}

#[test]
fn a_mesh_is_replaced_and_a_part_made_an_object() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let base = block(dir.path(), "base.stl", [0.0; 3], [20.0, 20.0, 4.0]);
    let pin = block(dir.path(), "pin.stl", [5.0, 5.0, 4.0], [9.0, 9.0, 8.0]);
    let asked = begin(&session, &[&base, &pin]);
    let one = ask(
        &session,
        "bring_answer",
        json!({ "id": asked["id"], "yes": true }),
    );
    add(&session, &one);
    let peg = block(dir.path(), "peg.stl", [5.0, 5.0, 4.0], [9.0, 9.0, 20.0]);
    let scene = ask(&session, "scene", json!({}));
    let object = &scene["objects"][0];
    let part = object["part_list"][1]["id"].clone();
    let edit = |mut args: Value| {
        args["object"] = object["id"].clone();
        ask(&session, "scene_edit", args)
    };
    let done = edit(json!({ "op": "replace", "part": part, "path": peg }));
    assert_eq!(done["done"], "Replace with STL");
    let found = objects(&session);
    assert_eq!(
        (found[0].1[1].as_str(), size(found[0].2)),
        ("peg.stl", [2000, 2000, 2000])
    );
    let done = edit(json!({ "op": "part_separate", "parts": [part] }));
    assert_eq!(done["done"], "Assemble Separately");
    let said = done["note"].as_str().unwrap();
    assert!(
        said.contains("Auto-Drop is now off for \"peg.stl\""),
        "{said}"
    );
    let found = objects(&session);
    assert_eq!(
        (found[0].0.as_str(), found[1].0.as_str()),
        ("base", "peg.stl")
    );
    assert_eq!((found[1].2[0][2], found[1].2[1][2]), (4.0, 20.0));
}
