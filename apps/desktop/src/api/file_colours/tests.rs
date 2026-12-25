use std::sync::Arc;

use super::*;
use crate::api::bringing::tests::{add, ask, begin};

/// Two triangles beside each other, one of each material.
fn coloured(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::write(
        dir.join("two.mtl"),
        "newmtl a\nKd 1 0 0\nnewmtl b\nKd 0 1 0\nmap_Kd leaf.png\n",
    )
    .unwrap();
    let path = dir.join("two.obj");
    std::fs::write(
        &path,
        "mtllib two.mtl\nv 0 0 0\nv 20 0 0\nv 0 20 0\nv 0 0 20\n\
         usemtl a\nf 1 3 2\nf 1 2 4\nusemtl b\nf 1 4 3\nf 2 3 4\n",
    )
    .unwrap();
    path
}

#[test]
fn a_files_colours_are_asked_about_and_given_filaments_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let path = coloured(dir.path());
    add(&session, &begin(&session, &[&path]));
    let scene = ask(&session, "scene", json!({}));
    let object = &scene["objects"][0];
    assert_eq!(object["coloured"], true);
    let which = json!({ "object": object["id"] });
    let told = ask(&session, "file_colours", which.clone());
    assert_eq!(told["most"], 2);
    assert_eq!(told["pictures"], json!(["leaf.png"]));
    let held = told["filaments"].as_array().unwrap().len();
    assert_eq!(told["colours"][0]["colour"], "#FF0000");
    assert_eq!(told["colours"][1]["share"], 0.5);
    let mut args = which.clone();
    args["count"] = json!(1);
    let one = ask(&session, "file_colours", args);
    assert_eq!(one["colours"].as_array().unwrap().len(), 1);
    // The first colour in the filament there is, the second in a new one.
    let mut args = which.clone();
    args["op"] = "file_colours".into();
    args["count"] = 2.into();
    args["filaments"] = json!([1, "#00FF00"]);
    let done = ask(&session, "filament_edit", args.clone());
    assert_eq!(done["done"], "Obj file Import color");
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["colours"].as_array().unwrap().len(), held + 1);
    assert_eq!(scene["colours"][held], "#00FF00");
    assert_eq!(scene["objects"][0]["coloured"], false);
    assert_eq!(ask(&session, "file_colours", which.clone()), Value::Null);
    // Taken back at once, it can be asked again.
    ask(&session, "undo", json!({}));
    assert_ne!(ask(&session, "file_colours", which), Value::Null);
    // A filament the project does not have, and more than there may be.
    args["filaments"] = json!([1, held + 1]);
    assert!(session.call("filament_edit", &args).is_err());
}

#[test]
fn a_file_opened_as_a_project_has_its_colours_too() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    ask(
        &session,
        "project_open",
        json!({ "path": coloured(dir.path()) }),
    );
    let scene = ask(&session, "scene", json!({}));
    let object = &scene["objects"][0];
    let args = json!({
        "op": "file_colours", "object": object["id"],
        "filaments": ["#FF0000", "#00FF00"],
    });
    ask(&session, "filament_edit", args);
    let scene = ask(&session, "scene", json!({}));
    let count = scene["colours"].as_array().unwrap().len();
    assert_eq!(scene["objects"][0]["filament"], count - 1);
    assert_eq!(scene["colours"][count - 1], "#00FF00");
}
