use std::path::Path;

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

/// 8 by 4 mm, a corner out of it.
const SHAPE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8mm" height="4mm"
    viewBox="0 0 8 4"><path id="one" d="M0 0h8v2h-4v2h-4z"/></svg>"#;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn refusal(session: &Arc<Session>, name: &str, args: Value) -> String {
    session.call(name, &args).unwrap_err()
}

fn near(found: &Value, wanted: f64) {
    let found = found.as_f64().unwrap();
    assert!((found - wanted).abs() < 2e-3, "{found} for {wanted}");
}

/// A session with a model open, and its object and copy.
fn session() -> (Arc<Session>, u64, u64) {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(BARE);
    let session = Arc::new(Session::new(None));
    ask(&session, "project_open", json!({ "path": model }));
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].as_u64().unwrap();
    let copy = scene["placings"][0]["id"].as_u64().unwrap();
    (session, object, copy)
}

#[test]
fn a_drawing_is_added_changed_and_undone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mark.svg");
    std::fs::write(&path, SHAPE).unwrap();
    let (session, object, copy) = session();
    let scene = ask(&session, "scene", json!({}));
    let on = &scene["placings"][0]["box"];
    let middle =
        |axis: usize| (on[0][axis].as_f64().unwrap() + on[1][axis].as_f64().unwrap()) / 2.0;
    let added = ask(
        &session,
        "svg_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part", "path": path,
            "origin": [middle(0), middle(1), 500.0], "direction": [0.0, 0.0, -1.0],
        }),
    );
    let part = added["part"].as_u64().unwrap();
    let described = || {
        ask(
            &session,
            "svg_part",
            json!({ "object": object, "part": part, "copy": copy }),
        )
    };
    let is = described();
    assert_eq!(is["name"], "mark");
    assert_eq!(is["on_disk"], true);
    assert_eq!(is["warnings"], json!([]));
    near(&is["size"][0], 8.0);
    near(&is["size"][1], 4.0);
    near(&is["depth"], 10.0);
    assert!(is["picture"]["d"].as_str().unwrap().starts_with('M'));
    assert_eq!(added["scene"]["objects"][0]["part_list"][1]["svg"], true);
    let set = |change: Value| {
        let mut args = json!({ "op": "set", "object": object, "part": part, "copy": copy });
        for (key, value) in change.as_object().unwrap() {
            args[key] = value.clone();
        }
        ask(&session, "svg_edit", args);
        described()
    };
    let is = set(json!({ "use_surface": false }));
    assert_eq!(is["use_surface"], false);
    let is = set(json!({ "depth": 2.5 }));
    near(&is["depth"], 2.5);
    let is = set(json!({ "size": [16.0, 4.0] }));
    near(&is["size"][0], 16.0);
    near(&is["size"][1], 4.0);
    assert_eq!((&is["even"], &is["scaled"]), (&json!(false), &json!(true)));
    // Turned, its size stays, though one side is drawn out.
    let is = set(json!({ "angle": 30.0 }));
    near(&is["angle"], 30.0);
    near(&is["size"][0], 16.0);
    near(&is["size"][1], 4.0);
    let is = set(json!({ "mirror": "x" }));
    near(&is["angle"], 30.0);
    let is = set(json!({ "angle": 45.0 }));
    near(&is["angle"], 45.0);
    let is = set(json!({ "distance": 1.0 }));
    near(&is["distance"], 1.0);
    let is = set(json!({ "reset_scale": true }));
    assert_eq!((&is["even"], &is["scaled"]), (&json!(true), &json!(false)));
    let is = set(json!({ "kind": "negative" }));
    assert_eq!(is["kind"], "negative");
    // The file changed on the disk, read again; then another, by its text.
    std::fs::write(
        &path,
        SHAPE.replace("h8v2", "h7v2").replace("h-4v2", "h-3v2"),
    )
    .unwrap();
    let is = set(json!({ "file": "reload" }));
    near(&is["size"][0], 7.0);
    let is = set(json!({ "file": { "data": SHAPE, "name": "dropped.svg" } }));
    near(&is["size"][0], 8.0);
    assert_eq!(
        (&is["name"], &is["on_disk"]),
        (&json!("dropped"), &json!(false))
    );
    ask(&session, "undo", json!({}));
    assert_eq!(described()["name"], "mark");

    // What is refused leaves the part as it is.
    let bad = |change: Value| {
        let mut args = json!({ "op": "set", "object": object, "part": part, "copy": copy });
        for (key, value) in change.as_object().unwrap() {
            args[key] = value.clone();
        }
        refusal(&session, "svg_edit", args)
    };
    assert!(bad(json!({ "file": { "data": "nothing", "name": "a.svg" } })).contains("a.svg"));
    let empty = json!({ "file": { "data": "<svg/>", "name": "e.svg" } });
    assert!(bad(empty).contains("does NOT contain a single path"));
    let missing = json!({ "file": { "path": "/nowhere/a.svg" } });
    assert_eq!(bad(missing), "File does NOT exist (/nowhere/a.svg).");
    assert!(bad(json!({ "file": { "path": "/etc/hosts" } })).contains("has to end with"));
    assert!(bad(json!({ "size": [0.0, 4.0] })).contains("cannot be made"));
    std::fs::remove_file(&path).unwrap();
    assert!(bad(json!({ "file": "reload" })).contains("does NOT exist"));

    // Its path, saved as, let go of; baked.
    let args = json!({ "object": object, "part": part });
    assert_eq!(
        ask(&session, "svg_paths", json!({}))["parts"],
        json!([part])
    );
    let mut save = args.clone();
    save["path"] = json!(dir.path().join("again"));
    ask(&session, "svg_save_as", save);
    assert!(dir.path().join("again.svg").is_file());
    assert_eq!(described()["name"], "again");
    ask(&session, "svg_edit", json!({ "op": "forget_all" }));
    assert_eq!(described()["path"], Value::Null);
    assert_eq!(ask(&session, "svg_paths", json!({}))["parts"], json!([]));
    ask(
        &session,
        "svg_edit",
        json!({ "op": "bake", "object": object, "part": part }),
    );
    assert!(refusal(&session, "svg_part", args).contains("not an SVG"));
}

#[test]
fn a_drawing_dropped_beside_the_objects_is_one_of_its_own() {
    let session = Arc::new(Session::new(None));
    ask(&session, "project_new", json!({}));
    let added = ask(
        &session,
        "svg_edit",
        json!({ "op": "add", "data": SHAPE, "name": "logo.svg", "at": [40.0, 50.0] }),
    );
    let copy = added["made"][0].as_u64().unwrap();
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"][0]["name"], "logo");
    let object = &scene["objects"][0];
    let is = ask(
        &session,
        "svg_part",
        json!({ "object": object["id"], "part": added["part"], "copy": copy }),
    );
    assert_eq!(
        (&is["only_part"], &is["use_surface"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn a_drawings_faults_are_told_in_words() {
    let warnings = [
        Warning::Invisible("a".into()),
        Warning::Fill(
            "b".into(),
            vec![Unsupported::Opacity(0.5), Unsupported::OpenPath],
        ),
        Warning::NotHealed,
        Warning::NotHealed,
    ];
    assert_eq!(
        words(&warnings),
        [
            "Shape is marked as invisible (a).",
            "Fill of shape (b) contains unsupported: Opacity (0.50), Open filled path.",
            "Path can't be healed from self-intersection and multiple points.",
        ]
    );
    let many: Vec<Warning> = (0..50).map(|n| Warning::Invisible(n.to_string())).collect();
    assert_eq!(words(&many).len(), 21);
}

#[test]
fn a_drawing_turns_as_asked_on_a_scaled_and_mirrored_copy() {
    let (session, object, copy) = session();
    // Mirrored, half as wide again and turned by 30° about Z.
    let (sin, cos) = 30.0f64.to_radians().sin_cos();
    let matrix = [
        -1.5 * cos,
        -1.5 * sin,
        0.0,
        0.0,
        -sin,
        cos,
        0.0,
        0.0,
        0.0,
        0.0,
        1.2,
        0.0,
        135.0,
        135.0,
        20.0,
        1.0,
    ];
    let scene = ask(
        &session,
        "scene_edit",
        json!({ "op": "transform", "copies": [{ "id": copy, "matrix": matrix }] }),
    );
    let on = &scene["scene"]["placings"][0]["box"];
    let middle =
        |axis: usize| (on[0][axis].as_f64().unwrap() + on[1][axis].as_f64().unwrap()) / 2.0;
    let from = json!([middle(0), -500.0, middle(2)]);
    let added = ask(
        &session,
        "svg_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "data": SHAPE, "name": "mark.svg", "origin": from, "direction": [0.0, 1.0, 0.0],
        }),
    );
    let part = added["part"].as_u64().unwrap();
    let at = json!({ "object": object, "part": part, "copy": copy });
    for change in [
        json!({ "use_surface": false }),
        json!({ "angle": 30.0 }),
        json!({ "mirror": "x" }),
        json!({ "angle": -10.0 }),
    ] {
        let mut args = at.clone();
        args["op"] = json!("set");
        for (key, value) in change.as_object().unwrap() {
            args[key] = value.clone();
        }
        ask(&session, "svg_edit", args);
        let is = ask(&session, "svg_part", at.clone());
        if let Some(angle) = change.get("angle") {
            near(&is["angle"], angle.as_f64().unwrap());
        }
        near(&is["size"][0], 8.0);
        near(&is["size"][1], 4.0);
    }
}
