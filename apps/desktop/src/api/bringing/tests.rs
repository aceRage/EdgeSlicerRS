use std::sync::Arc;

use super::*;

/// A block between two corners as a text STL.
pub(in crate::api) fn block(dir: &Path, name: &str, low: [f64; 3], high: [f64; 3]) -> PathBuf {
    let corner = |at: usize| {
        let [x, y, z] = [0, 1, 2].map(|k| if at >> k & 1 == 1 { high[k] } else { low[k] });
        format!("vertex {x} {y} {z}\n")
    };
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let text: String = (faces.iter())
        .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
        .map(|face| {
            let corners: String = face.map(corner).concat();
            format!("facet normal 0 0 0\nouter loop\n{corners}endloop\nendfacet\n")
        })
        .collect();
    let path = dir.join(name);
    std::fs::write(&path, format!("solid block\n{text}endsolid block\n")).unwrap();
    path
}

pub(in crate::api) fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

pub(in crate::api) fn begin(session: &Arc<Session>, paths: &[&PathBuf]) -> Value {
    let files: Vec<Value> = paths.iter().map(|path| json!({ "path": path })).collect();
    ask(session, "bring_begin", json!({ "files": files }))
}

fn answer(session: &Arc<Session>, asked: &Value, yes: bool) -> Value {
    ask(
        session,
        "bring_answer",
        json!({ "id": asked["id"], "yes": yes }),
    )
}

pub(in crate::api) fn add(session: &Arc<Session>, asked: &Value) -> Value {
    assert_eq!(asked["ask"], Value::Null);
    assert_eq!(asked["nothing"], false);
    ask(
        session,
        "scene_edit",
        json!({ "op": "add", "brought": asked["id"] }),
    )
}

/// Each object's name, its parts' and the box round its first copy.
pub(in crate::api) fn objects(session: &Arc<Session>) -> Vec<(String, Vec<String>, [[f64; 3]; 2])> {
    let scene = ask(session, "scene", json!({}));
    let placings = scene["placings"].as_array().unwrap();
    (scene["objects"].as_array().unwrap().iter().enumerate())
        .map(|(at, object)| {
            let words = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let parts = object["part_list"].as_array().unwrap();
            let placing = (placings.iter())
                .find(|placing| placing["object"] == at)
                .unwrap();
            (
                words(&object["name"]),
                parts.iter().map(|part| words(&part["name"])).collect(),
                serde_json::from_value(placing["box"].clone()).unwrap(),
            )
        })
        .collect()
}

pub(in crate::api) fn size([low, high]: [[f64; 3]; 2]) -> [i64; 3] {
    [0, 1, 2].map(|k| ((high[k] - low[k]) * 100.0).round() as i64)
}

#[test]
fn several_files_are_one_object_when_the_person_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let base = block(dir.path(), "base.stl", [0.0; 3], [20.0, 20.0, 4.0]);
    let letter = block(dir.path(), "letter.stl", [5.0, 5.0, 4.0], [9.0, 15.0, 5.0]);
    for (one, count) in [(true, 1), (false, 2)] {
        let session = Arc::new(Session::new(None));
        let asked = begin(&session, &[&base, &letter]);
        assert_eq!(
            asked["ask"]["text"],
            "Load these files as a single object with multiple parts?\n"
        );
        let done = add(&session, &answer(&session, &asked, one));
        let step = if one {
            "Import Object"
        } else {
            "Import Objects"
        };
        assert_eq!(done["done"], step);
        let found = objects(&session);
        assert_eq!(found.len(), count);
        if one {
            assert_eq!(found[0].0, "base");
            assert_eq!(found[0].1, ["base.stl", "letter.stl"]);
            assert_eq!(size(found[0].2), [2000, 2000, 500]);
        } else {
            // Each stands on the bed.
            assert!(found.iter().all(|object| object.2[0][2].abs() < 1e-6));
        }
        // One step takes all of it back.
        ask(&session, "undo", json!({}));
        assert!(objects(&session).is_empty());
        // What was taken is not held any more.
        let again = json!({ "op": "add", "brought": asked["id"] });
        assert!(session.call("scene_edit", &again).is_err());
    }
}

#[test]
fn a_file_too_small_is_asked_about_when_it_is_opened_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = block(dir.path(), "metres.stl", [0.0; 3], [0.02, 0.03, 0.01]);
    let open = json!({ "path": path, "questions": true });
    for (yes, wanted) in [(true, [2000, 3000, 1000]), (false, [2, 3, 1])] {
        let session = Arc::new(Session::new(None));
        let asked = ask(&session, "project_open", open.clone())["bring"].clone();
        assert_eq!(asked["ask"]["title"], "Object too small");
        assert!(
            asked["ask"]["text"]
                .as_str()
                .unwrap()
                .contains("metres.stl")
        );
        let rest = answer(&session, &asked, yes);
        assert_eq!(rest["ask"], Value::Null);
        let args = json!({ "path": path, "brought": rest["id"] });
        ask(&session, "project_open", args);
        let found = objects(&session);
        assert_eq!(size(found[0].2), wanted);
        // It is not what its file says any more, and would be saved.
        let project = ask(&session, "project", json!({}));
        assert_eq!(project["dirty"], yes, "{project}");
    }
    // Nothing is asked of a plain one, and it is opened at once.
    let plain = block(dir.path(), "plain.stl", [0.0; 3], [9.0; 3]);
    let session = Arc::new(Session::new(None));
    let listing = ask(
        &session,
        "project_open",
        json!({ "path": plain, "questions": true }),
    );
    assert_eq!(listing["bring"], Value::Null);
    assert_eq!(objects(&session)[0].0, "plain.stl");
}

#[test]
fn a_file_that_cannot_be_read_does_not_keep_back_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let good = block(dir.path(), "good.stl", [0.0; 3], [9.0; 3]);
    let bad = dir.path().join("missing.stl");
    let session = Arc::new(Session::new(None));
    let asked = begin(&session, &[&bad, &good]);
    // One is left, and nothing to make one of.
    assert_eq!(asked["ask"], Value::Null);
    let failed = asked["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].as_str().unwrap().contains("missing.stl"));
    assert_eq!(add(&session, &asked)["done"], "Import Object");
    assert_eq!(objects(&session).len(), 1);
    let files = json!({ "files": [{ "path": bad }] });
    assert!(session.call("bring_begin", &files).is_err());
}

#[test]
fn an_object_with_no_volume_is_told_and_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let flat = block(dir.path(), "flat.stl", [0.0; 3], [9.0, 9.0, 0.0]);
    let session = Arc::new(Session::new(None));
    let told = begin(&session, &[&flat]);
    assert_eq!(told["ask"]["text"], "Objects with zero volume removed");
    assert_eq!(told["ask"]["no"], Value::Null);
    let rest = answer(&session, &told, true);
    assert_eq!(rest["ask"], Value::Null);
    assert_eq!(rest["nothing"], true);
}

#[test]
fn imported_models_keep_their_height_with_the_preference_off() {
    let dir = tempfile::tempdir().unwrap();
    let up = block(dir.path(), "up.stl", [0.0, 0.0, 6.0], [9.0, 9.0, 15.0]);
    for (value, wanted) in [("true", 0.0), ("false", 6.0)] {
        let session = Arc::new(Session::new(None));
        let args = json!({ "key": AUTO_DROP, "value": value });
        ask(&session, "preference_set", args);
        add(&session, &begin(&session, &[&up]));
        let foot = objects(&session)[0].2[0][2];
        assert!((foot - wanted).abs() < 1e-6, "{foot} is not {wanted}");
        // Opened as a project of its own, too.
        let session = Arc::new(Session::new(None));
        let args = json!({ "key": AUTO_DROP, "value": value });
        ask(&session, "preference_set", args);
        let args = json!({ "path": up, "questions": true });
        ask(&session, "project_open", args);
        let foot = objects(&session)[0].2[0][2];
        assert!((foot - wanted).abs() < 1e-6, "{foot} is not {wanted}");
    }
}

#[test]
fn units_are_converted_and_restored_from_the_menu() {
    let dir = tempfile::tempdir().unwrap();
    let path = block(dir.path(), "inch.stl", [0.0; 3], [2.0, 2.0, 3.0]);
    let session = Arc::new(Session::new(None));
    add(&session, &begin(&session, &[&path]));
    let id = || ask(&session, "scene", json!({}))["objects"][0].clone();
    let object = id()["id"].clone();
    assert_eq!(id()["part_list"][0]["unit"], Value::Null);
    let convert = |back: bool| {
        let args =
            json!({ "op": "convert_units", "objects": [object], "unit": "inches", "back": back });
        ask(&session, "scene_edit", args)["done"].clone()
    };
    assert_eq!(convert(false), "Convert from imperial units");
    assert_eq!(id()["part_list"][0]["unit"], "inches");
    assert_eq!(size(objects(&session)[0].2), [5080, 5080, 7620]);
    assert_eq!(convert(true), "Revert conversion from imperial units");
    assert_eq!(id()["part_list"][0]["unit"], Value::Null);
    assert_eq!(size(objects(&session)[0].2), [200, 200, 300]);
}
