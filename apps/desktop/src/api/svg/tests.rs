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

/// A red ground with a blue square on it, and a stroke of yellow.
const PICTURE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm"
    viewBox="0 0 20 10"><rect width="20" height="10" fill="#f00000"/>
    <rect x="12" y="2" width="6" height="6" fill="blue"/>
    <path d="M1 1h4" stroke="#fefe00" stroke-width="1"/><path d="M1 3h4" stroke="#ffff00"/></svg>"##;

/// The model's object of an id in what an edit answers.
fn object_of(scene: &Value, id: u64) -> &Value {
    (scene["objects"].as_array().unwrap().iter())
        .find(|object| object["id"] == id)
        .unwrap()
}

#[test]
fn a_drawing_is_taken_apart_into_parts_with_filaments() {
    let (session, object, copy) = session();
    ask(
        &session,
        "filament_edit",
        json!({ "op": "colour", "filament": 1, "colour": "#E80505" }),
    );
    ask(
        &session,
        "filament_edit",
        json!({ "op": "add", "colour": "#FFFF20" }),
    );
    let drawing = json!({ "data": PICTURE, "name": "flag.svg" });
    let told = ask(&session, "svg_split", drawing.clone());
    assert_eq!(
        (&told["name"], &told["parts"], &told["covered"]),
        (&json!("flag"), &json!(4), &json!(0))
    );
    let colours: Vec<_> = (told["colours"].as_array().unwrap().iter())
        .map(|one| {
            let area = one["area"].as_f64().unwrap().round();
            (
                one["colour"].as_str().unwrap(),
                one["parts"].as_u64().unwrap(),
                area,
                one["nearest"].as_u64().unwrap(),
                one["close"].as_bool().unwrap(),
            )
        })
        .collect();
    // Nothing is close to the blue.
    assert_eq!(colours[0], ("#F00000", 1, 156.0, 1, true));
    assert_eq!((colours[1].0, colours[1].4), ("#0000FF", false));
    assert_eq!(colours[2], ("#FEFE00", 1, 4.0, 2, true));

    let scene = ask(&session, "scene", json!({}));
    let on = &scene["placings"][0]["box"];
    let middle =
        |axis: usize| (on[0][axis].as_f64().unwrap() + on[1][axis].as_f64().unwrap()) / 2.0;
    let mut args = drawing.clone();
    for (key, value) in json!({
        "op": "add", "split": true, "object": object, "copy": copy, "kind": "part",
        "filaments": [1, 0, 2, 2],
        "origin": [middle(0), middle(1), 500.0], "direction": [0.0, 0.0, -1.0],
    })
    .as_object()
    .unwrap()
    {
        args[key] = value.clone();
    }
    let made = ask(&session, "svg_edit", args.clone());
    assert_eq!(made["done"], "Add embossed parts");
    let parts = object_of(&made["scene"], object)["part_list"]
        .as_array()
        .unwrap()
        .clone();
    let names: Vec<_> = (parts[1..].iter())
        .map(|part| part["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["flag_0", "flag_1", "flag_2", "flag_3"]);
    assert_eq!(made["part"], parts[1]["id"]);
    let of = |at: usize| {
        let part = &parts[at]["id"];
        ask(
            &session,
            "svg_part",
            json!({ "object": object, "part": part, "copy": copy }),
        )
    };
    let filaments: Vec<_> = (1..5).map(|at| of(at)["filament"].clone()).collect();
    assert_eq!(filaments, [1, 0, 2, 2]);
    near(&of(2)["size"][0], 6.0);
    let one = of(1);
    assert_eq!(
        (&one["path"], &one["name"], &one["made"]),
        (&Value::Null, &json!("flag_0"), &json!(true))
    );
    // A part made again keeps its name and its filament.
    let set = json!({
        "op": "set", "object": object, "copy": copy, "part": parts[3]["id"], "depth": 2.0,
    });
    let set = ask(&session, "svg_edit", set);
    assert_eq!(
        object_of(&set["scene"], object)["part_list"][3]["name"],
        "flag_2"
    );
    assert_eq!(of(3)["filament"], 2);
    // One step each way.
    ask(&session, "undo", json!({}));
    let scene = ask(&session, "undo", json!({}));
    let left = object_of(&scene["scene"], object)["part_list"].as_array();
    assert_eq!(left.map(Vec::len), Some(1));

    // As an object of its own; not as a kind of part without a filament,
    // nor in one the project does not have.
    let mut alone = drawing;
    alone["op"] = json!("add");
    alone["split"] = json!(true);
    let made = ask(&session, "svg_edit", alone.clone());
    assert_eq!(made["done"], "Add embossed object");
    let objects = made["scene"]["objects"].as_array().unwrap();
    assert_eq!(
        (
            &objects[1]["name"],
            objects[1]["part_list"].as_array().unwrap().len()
        ),
        (&json!("flag"), 4)
    );
    alone["filaments"] = json!([7]);
    assert!(refusal(&session, "svg_edit", alone).contains("filament 7"));
    args["kind"] = json!("negative");
    args["filaments"] = json!([]);
    assert!(refusal(&session, "svg_edit", args).contains("printed parts"));
    let empty = json!({ "data": "<svg/>", "name": "e.svg" });
    assert!(refusal(&session, "svg_split", empty).contains("e.svg"));
}

#[test]
fn a_shape_is_made_without_a_file_and_made_another_one() {
    let (session, object, copy) = session();
    ask(&session, "filament_edit", json!({ "op": "add" }));
    let star = json!({
        "kind": "star", "size": 12.0, "depth": 0.8, "points": 6, "inner": 0.4, "corner": 0.2,
    });
    let shown = ask(&session, "svg_shape", json!({ "shape": star }));
    near(&shown["size"][0], 12.0);
    assert!(shown["picture"]["d"].as_str().unwrap().starts_with('M'));
    let scene = ask(&session, "scene", json!({}));
    let on = &scene["placings"][0]["box"];
    let middle =
        |axis: usize| (on[0][axis].as_f64().unwrap() + on[1][axis].as_f64().unwrap()) / 2.0;
    let add = |shape: &Value, kind: &str, surface: bool| {
        ask(
            &session,
            "svg_edit",
            json!({
                "op": "add", "shape": shape, "filament": if kind == "negative" { 0 } else { 2 },
                "object": object, "copy": copy, "kind": kind, "use_surface": surface,
                "origin": [middle(0), middle(1), 500.0], "direction": [0.0, 0.0, -1.0],
            }),
        )
    };
    let made = add(&star, "part", false);
    let part = made["part"].as_u64().unwrap();
    let at = json!({ "object": object, "part": part, "copy": copy });
    let is = || ask(&session, "svg_part", at.clone());
    let now = is();
    assert_eq!(now["shape"]["name"], "Star");
    assert_eq!(now["shape"]["points"], 6);
    assert_eq!(
        (&now["filament"], &now["use_surface"], &now["path"]),
        (&json!(2), &json!(false), &Value::Null)
    );
    near(&now["size"][0], 12.0);
    near(&now["depth"], 0.8);
    let name = |scene: &Value, part: u64| {
        (object_of(&scene["scene"], object)["part_list"]
            .as_array()
            .unwrap()
            .iter())
        .find(|held| held["id"] == part)
        .unwrap()["name"]
            .clone()
    };
    assert_eq!(name(&made, part), "Star");
    // Another shape in its place, called after it.
    let mut change = at.clone();
    change["op"] = json!("shape");
    change["shape"] = json!({ "kind": "hexagon", "size": 9.0, "depth": 1.5 });
    change["filament"] = json!(0);
    let done = ask(&session, "svg_edit", change.clone());
    assert_eq!(name(&done, part), "Hexagon");
    let now = is();
    near(&now["size"][0], 9.0);
    near(&now["depth"], 1.5);
    assert_eq!(
        (&now["filament"], &now["shape"]["corner"]),
        (&json!(0), &json!(0.0))
    );
    // A name of the person's own stays.
    ask(
        &session,
        "scene_edit",
        json!({ "op": "part_rename", "object": object, "part": part, "name": "badge" }),
    );
    change["shape"] = json!({ "kind": "ring" });
    let done = ask(&session, "svg_edit", change.clone());
    assert_eq!(name(&done, part), "badge");
    change["shape"] = json!({ "kind": "blob" });
    assert!(refusal(&session, "svg_edit", change).contains("blob"));

    // A cut that follows the surface.
    let made = add(&json!({ "kind": "circle", "size": 5.0 }), "negative", true);
    let cut = json!({ "object": object, "part": made["part"], "copy": copy });
    let cut = ask(&session, "svg_part", cut);
    assert_eq!(
        (&cut["kind"], &cut["use_surface"]),
        (&json!("negative"), &json!(true))
    );
    // On its own on the plate.
    let made = ask(
        &session,
        "svg_edit",
        json!({ "op": "add", "shape": { "kind": "square" }, "filament": 2 }),
    );
    let square = made["scene"]["objects"].as_array().unwrap().last().unwrap();
    // The object is the shape: it is called after it.
    let done = ask(
        &session,
        "svg_edit",
        json!({
            "op": "shape", "object": square["id"], "part": made["part"], "copy": made["made"][0],
            "shape": { "kind": "pentagon" },
        }),
    );
    let now = done["scene"]["objects"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&now["name"], &now["filament"]),
        (&json!("Pentagon"), &json!(2))
    );
    assert_eq!(
        (&square["name"], &square["filament"]),
        (&json!("Square"), &json!(2))
    );
}

/// Where it was let go of in the scene, whichever plate that is over and
/// whichever is shown.
#[test]
fn a_drawing_lands_on_the_plate_it_is_dropped_over() {
    let session = Arc::new(Session::new(None));
    let project = ask(&session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    crate::api::edit::tests::choose_presets(&session, project);
    ask(&session, "scene_edit", json!({ "op": "add_plate" }));
    let scene = ask(&session, "scene", json!({}));
    for plate in scene["plates"].as_array().unwrap() {
        let at = [0, 1].map(|axis| plate["origin"][axis].as_f64().unwrap() + 60.0);
        let added = ask(
            &session,
            "svg_edit",
            json!({ "op": "add", "data": SHAPE, "name": "logo.svg", "at": at }),
        );
        let scene = ask(&session, "scene", json!({}));
        let placing = (scene["placings"].as_array().unwrap().iter())
            .find(|placing| placing["id"] == added["made"][0])
            .unwrap();
        assert_eq!(placing["plate"], plate["id"]);
        for (axis, at) in at.iter().enumerate() {
            let [low, high] = [0, 1].map(|end| placing["box"][end][axis].as_f64().unwrap());
            assert!((f64::midpoint(low, high) - at).abs() < 1.0, "{placing}");
        }
    }
}
