use std::path::{Path, PathBuf};

use super::*;

fn file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("crates")
        .join("edge-step")
        .join("tests")
        .join("files")
        .join(format!("{name}.step"))
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// The names and the triangles of the parts of each object of the project
/// shown.
fn parts(session: &Arc<Session>) -> Vec<Vec<(String, u64)>> {
    let scene = ask(session, "scene", json!({}));
    (scene["objects"].as_array().unwrap().iter())
        .map(|object| {
            (object["part_list"].as_array().unwrap().iter())
                .map(|part| {
                    let name = part["name"].as_str().unwrap_or_default().to_owned();
                    (name, part["triangles"].as_u64().unwrap_or_default())
                })
                .collect()
        })
        .collect()
}

#[test]
fn what_is_asked_before_a_step_file_is_kept_for_the_next() {
    let session = Arc::new(Session::new(None));
    let path = file("two_solids");
    let look = ask(&session, "step_look", json!({ "path": path }));
    assert_eq!(
        look,
        json!({ "ask": true, "linear": 0.003, "angular": 0.5, "split": false, "garbled": false })
    );
    ask(
        &session,
        "step_keep",
        json!({ "linear": 0.0126, "angular": 0.25, "split": true, "quiet": true }),
    );
    let look = ask(&session, "step_look", json!({ "path": path }));
    assert_eq!(
        look,
        json!({ "ask": false, "linear": 0.013, "angular": 0.25, "split": true, "garbled": false })
    );
    // Not asked, it is opened by what is kept: its two solids as two parts.
    ask(&session, "project_open", json!({ "path": path }));
    let names: Vec<String> = parts(&session)
        .remove(0)
        .into_iter()
        .map(|part| part.0)
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names[0].ends_with("-SOLID-1"), "{names:?}");
    // The box in Preferences is the same setting.
    ask(
        &session,
        "preference_set",
        json!({ "key": ASKS, "value": "true" }),
    );
    assert_eq!(
        ask(&session, "step_look", json!({ "path": path }))["ask"],
        true
    );
    // Any other file is not asked about.
    assert_eq!(
        ask(&session, "step_look", json!({ "path": "part.stl" })),
        Value::Null
    );
}

#[test]
fn the_count_shown_is_what_is_opened() {
    let session = Arc::new(Session::new(None));
    let path = file("rounded_disk");
    let count = |linear: f64| {
        let args = json!({ "path": path, "linear": linear, "angular": 0.5 });
        ask(&session, "step_count", args)["count"].as_u64().unwrap()
    };
    let (coarse, fine) = (count(0.1), count(0.01));
    assert!(3 * coarse < fine, "{coarse} {fine}");
    let step = json!({ "linear": 0.1, "angular": 0.5, "split": false });
    ask(
        &session,
        "project_open",
        json!({ "path": path, "step": step }),
    );
    let parts = parts(&session);
    assert_eq!((parts.len(), parts[0].len()), (1, 1));
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"][0]["triangles"], coarse);
}

#[test]
fn a_file_is_added_to_the_plate_and_as_a_part() {
    let session = Arc::new(Session::new(None));
    ask(&session, "project_open", json!({ "path": file("block") }));
    let step = json!({ "linear": 0.05, "angular": 0.5, "split": false });
    let args = json!({ "op": "add", "path": file("assembly"), "step": step });
    ask(&session, "scene_edit", args);
    let held = parts(&session);
    assert_eq!(held.iter().map(Vec::len).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(held[1][1].0, "Zapfen ä阿");
    let scene = ask(&session, "scene", json!({}));
    let object = &scene["objects"][0];
    let args = json!({
        "op": "part_add", "object": object["id"], "copy": object["copies"][0]["id"],
        "kind": "modifier", "path": file("cylinder_seam"), "step": step,
    });
    ask(&session, "scene_edit", args);
    assert_eq!(parts(&session)[0].len(), 2);
}

#[test]
fn deflections_out_of_range_and_files_that_cannot_be_read_are_refused() {
    let session = Arc::new(Session::new(None));
    let path = file("block");
    for (linear, angular, wrong) in [
        (0.0005, 0.5, "linear"),
        (0.2, 0.5, "linear"),
        (0.01, 1.5, "angle"),
    ] {
        let args = json!({ "path": path, "linear": linear, "angular": angular });
        let error = session.call("step_count", &args).unwrap_err();
        assert!(error.contains(wrong), "{error}");
        assert!(session.call("step_keep", &args).is_err());
    }
    // The ends themselves are taken, as in the reference.
    let args = json!({ "path": path, "linear": 0.001, "angular": 1.0 });
    assert_eq!(ask(&session, "step_count", args)["count"], 12);
    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.step");
    std::fs::write(&broken, "ISO-10303-21;\nDATA;\n#1=").unwrap();
    for name in ["step_look", "project_open"] {
        let error = session.call(name, &json!({ "path": broken })).unwrap_err();
        assert!(error.contains("broken.step"), "{error}");
    }
}

#[test]
fn a_file_that_is_not_closed_is_opened_with_a_word_about_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("open.step");
    let whole = std::fs::read_to_string(file("block")).unwrap();
    std::fs::write(&path, whole.replace("(#71,#80,", "(#80,")).unwrap();
    let session = Arc::new(Session::new(None));
    let answer = ask(&session, "project_open", json!({ "path": path }));
    let text = answer["notice"]["text"].as_str().unwrap();
    assert!(text.contains("is not closed"), "{text}");
    let args = json!({ "op": "add", "path": path });
    let answer = ask(&session, "scene_edit", args);
    assert!(answer["notice"]["text"].is_string(), "{answer}");
}

#[test]
fn a_project_with_an_object_that_is_not_printed_is_opened_with_a_word_about_it() {
    use std::io::Write as _;

    let folder = tempfile::tempdir().unwrap();
    let model = r#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" name="drawing" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="9" y="0" z="0"/><vertex x="0" y="9" z="0"/><vertex x="0" y="0" z="9"/></vertices><triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="1" v2="2" v3="3"/><triangle v1="2" v2="0" v3="3"/></triangles></mesh></object></resources><build><item objectid="1"/><item objectid="1" transform="1 0 0 0 1 0 0 0 1 30 0 0"/>FLAT</build></model>"#;
    let flat = r#"<item objectid="2"/>"#;
    let sheet = r#"<object id="2" name="sheet" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="9" y="0" z="0"/><vertex x="0" y="9" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources>"#;
    let with = model.replace("FLAT", flat).replace("</resources>", sheet);
    let session = Arc::new(Session::new(None));
    for (name, model) in [("solid", model.replace("FLAT", "")), ("flat", with)] {
        // One path is opened once only.
        let path = folder.path().join(format!("{name}.3mf"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("3D/3dmodel.model", options).unwrap();
        zip.write_all(model.as_bytes()).unwrap();
        zip.finish().unwrap();
        let answer = ask(&session, "project_open", json!({ "path": path }));
        if name == "solid" {
            assert!(answer["notice"].is_null(), "{answer}");
            continue;
        }
        let notice = &answer["notice"];
        assert_eq!(notice["title"], "Not everything in this file is printed");
        let text = notice["text"].as_str().unwrap();
        assert!(text.starts_with("sheet: it is flat"), "{text}");
    }
}

#[test]
fn names_that_are_not_utf_8_are_told_until_that_is_turned_off() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("names.step");
    let whole = std::fs::read(file("block")).unwrap();
    let at = whole
        .windows(9)
        .position(|part| part == b"PRODUCT('")
        .unwrap()
        + 9;
    let mut bytes = whole.clone();
    bytes.insert(at, 0xE4);
    std::fs::write(&path, bytes).unwrap();
    let session = Arc::new(Session::new(None));
    assert_eq!(
        ask(&session, "step_look", json!({ "path": path }))["garbled"],
        true
    );
    ask(&session, "step_keep", json!({ "quiet_names": true }));
    let look = ask(&session, "step_look", json!({ "path": path }));
    assert_eq!(
        (&look["garbled"], &look["ask"]),
        (&json!(false), &json!(true))
    );
}
