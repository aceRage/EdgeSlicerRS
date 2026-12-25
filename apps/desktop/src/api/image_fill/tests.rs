use std::path::Path;

use super::*;

/// White and red over blue and yellow, with how clear each is, as a page's
/// canvas writes a picture.
const QUARTERS: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAGUlEQVR4nGP4DwQPFBT+MygoPPj/4QHDfwBphAsKJqZTxgAAAABJRU5ErkJggg==";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A session with a cube in a project of four filaments, and the arguments
/// that name its part.
fn session() -> (Arc<Session>, Value) {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/handy_models/OrcaCube_v2.3mf");
    let session = Arc::new(Session::new(None));
    ask(&session, "project_open", json!({ "path": model }));
    for colour in ["#FFFFFF", "#E02020", "#2020E0", "#F0E000"] {
        ask(
            &session,
            "filament_edit",
            json!({ "op": "add", "colour": colour }),
        );
    }
    let scene = ask(&session, "scene", json!({}));
    let object = &scene["objects"][0];
    let part = &object["part_list"][0]["id"];
    let args = json!({ "object": object["id"], "part": part });
    (session, args)
}

fn with(args: &Value, fill: &Value) -> Value {
    let mut args = args.clone();
    args["fill"] = fill.clone();
    args
}

#[test]
fn a_picture_is_chosen_looked_at_applied_and_undone() {
    let (session, args) = session();
    let open = ask(&session, "image_fill_open", args.clone());
    let count = open["colours"].as_array().unwrap().len();
    assert!(count >= 5);
    assert_eq!(open["fill"]["filaments"].as_array().unwrap().len(), count);
    assert_eq!(open["fill"]["picture"], Value::Null);
    let chosen = ask(&session, "image_fill_picture", json!({ "data": QUARTERS }));
    assert_eq!(chosen["size"], json!([2, 2]));
    let mut fill = open["fill"].clone();
    fill["picture"] = chosen["picture"].clone();
    fill["filaments"] = json!([count - 3, count - 2, count - 1, count]);
    fill["tops"] = json!(true);
    fill["offset"] = json!([25.0, 0.0]);
    let seen = ask(&session, "image_fill_preview", with(&args, &fill));
    let side = seen["side"].as_u64().unwrap() as usize;
    let at = |x: usize, y: usize| seen["places"][y * side + x].as_u64().unwrap() as usize;
    assert_eq!(seen["filaments"], 4);
    // A quarter of the way to the right, and nothing left of that.
    assert_eq!(at(0, 0), 0);
    assert_eq!(at(side / 2, side / 4), count - 3);
    assert_eq!(at(side - 1, side / 4), count - 2);
    assert_eq!(at(side / 2, side - 1), count - 1);

    let before = session.call("scene", &json!({})).unwrap();
    let done = ask(&session, "image_fill_apply", with(&args, &fill));
    assert_eq!(done["done"], "Apply image fill");
    assert_eq!(done["filaments"], 4);
    assert!(done["facets"].as_u64().unwrap() > 100);
    // The mixed filament that carries it is listed after the loaded ones.
    let mixed = done["project"]["mixed"].as_array().unwrap();
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed[0]["number"], count + 1);
    assert_eq!(mixed[0]["way"], Value::Null);
    // Opened again it is as it was set.
    let again = ask(&session, "image_fill_open", args.clone());
    assert_eq!(again["fill"], fill);
    assert_eq!(again["size"], json!([2, 2]));
    // One step back takes all of it.
    let undone = ask(&session, "undo", json!({}));
    assert_eq!(undone["project"]["mixed"], json!([]));
    let after = session.call("scene", &json!({})).unwrap();
    assert_eq!(
        before["objects"][0]["part_list"],
        after["objects"][0]["part_list"]
    );
    let open = ask(&session, "image_fill_open", args);
    assert_eq!(open["fill"]["picture"], Value::Null);
}

#[test]
fn what_is_no_picture_is_refused() {
    let (session, args) = session();
    for data in [
        "data:image/png;base64,////",
        "data:image/png;base64,iVBORw0KGgo=",
    ] {
        let said = session.call("image_fill_picture", &json!({ "data": data }));
        let said = said.unwrap_err();
        assert!(said.starts_with("This image could not be read."), "{said}");
    }
    // A name nothing goes by.
    let mut fill = ask(&session, "image_fill_open", args.clone())["fill"].clone();
    fill["picture"] = json!("3d27");
    let said = session.call("image_fill_apply", &with(&args, &fill));
    assert_eq!(said.unwrap_err(), "This image could not be read.");
    // Numbers beyond the window's own bounds are held to them.
    fill["picture"] = Value::Null;
    fill["gradient"] = json!(2);
    fill["scale"] = json!(1e30);
    fill["detail"] = json!(-4);
    fill["axis"] = json!(99);
    ask(&session, "image_fill_apply", with(&args, &fill));
    let now = ask(&session, "image_fill_open", args)["fill"].clone();
    assert_eq!((&now["scale"], &now["axis"]), (&json!(1000.0), &json!(2)));
}
