use std::path::Path;

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

fn reference(path: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
        .to_string_lossy()
        .into_owned()
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A session that knows no system fonts: only the bundled ones.
fn session() -> Arc<Session> {
    let session = Arc::new(Session::new(None));
    session.use_font_dirs(Vec::new());
    session
}

fn style(face: &Value, text: &str) -> Value {
    json!({
        "face": face, "text": text, "size": 10.0, "depth": 1.0,
        "char_gap": 0, "line_gap": 0, "boldness": 0.0, "skew": 0.0,
        "horizontal": "center", "vertical": "middle",
    })
}

#[test]
fn the_fonts_offered_are_the_licensed_bundled_ones_and_the_systems() {
    let session = session();
    let fonts = ask(&session, "text_fonts", json!({}));
    let families = fonts["families"].as_array().unwrap();
    let names: Vec<&str> = families
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    // HarmonyOS Sans SC and Noto Sans KR have no licence beside them.
    assert_eq!(names, ["NanumGothic"]);
    assert_eq!(families[0]["bundled"], true);
    let styles: Vec<&str> = families[0]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|face| face["style"].as_str().unwrap())
        .collect();
    assert_eq!(styles, ["Regular", "Bold"]);
    assert_eq!(fonts["default"], 0);
    assert_eq!(fonts["style"]["text"], "Embossed text");
    // No file's place is given to the page.
    assert!(!fonts.to_string().contains(".ttf"));
    let preview = ask(&session, "text_font_preview", json!({ "face": 0 }));
    assert!(preview["d"].as_str().unwrap().starts_with('M'));
    assert!(preview["box"][2].as_f64().unwrap() > 10.0);
}

#[test]
fn a_font_folder_with_what_is_not_a_font_is_read_past() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("broken.ttf"), b"not a font").unwrap();
    std::fs::copy(
        reference("resources/fonts/NanumGothic-Bold.ttf"),
        dir.path().join("Copy.ttf"),
    )
    .unwrap();
    let list = find_fonts(&[dir.path().to_owned()], None);
    assert_eq!(list.faces.len(), 1);
    assert_eq!(list.skipped.len(), 1);
}

#[test]
fn a_text_is_added_on_an_object_edited_as_one_step_and_saved() {
    let session = session();
    ask(&session, "project_open", json!({ "path": reference(BARE) }));
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let reach = &scene["placings"][0]["box"];
    let middle: Vec<f64> = (0..2)
        .map(|i| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0)
        .collect();
    // A line of sight down onto the object's top.
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle[0], middle[1], 100.0], "direction": [0.0, 0.0, -1.0],
            "style": style(&json!(0), "Hello"),
        }),
    );
    assert_eq!(added["done"], "Add Emboss text Volume");
    let part = added["part"].clone();
    let parts = added["scene"]["objects"][0]["part_list"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1]["text"], true);
    assert_eq!(parts[1]["name"], "Hello");
    let info = ask(
        &session,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["style"]["text"], "Hello");
    assert_eq!(info["face"], 0);
    assert_eq!(info["kind"], "part");
    assert!(info["angle"].as_f64().unwrap().abs() < 1e-6);
    assert_eq!(info["lost"], 0);

    // Two changes while the tool is open are one step.
    let edit = |text: &str, merge: bool, kind: &str| {
        ask(
            &session,
            "text_edit",
            json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": kind, "merge": merge, "style": style(&json!(1), text) }),
        )
    };
    edit("Hello w", false, "part");
    let last = edit("Hello world", true, "negative");
    assert_eq!(last["project"]["edit"]["undo"], "Emboss attribute change");
    let info = ask(
        &session,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["style"]["text"], "Hello world");
    assert_eq!(info["face"], 1);
    assert_eq!(info["kind"], "negative");
    let undone = ask(&session, "undo", json!({}));
    assert_eq!(undone["project"]["edit"]["undo"], "Add Emboss text Volume");

    // "Use surface": the part is cut from the object's top, from 0.015 mm
    // under it to the full depth over it (the flat text stops 0.015 mm
    // short of that), following the steps of the tolerance test's top.
    let text_mesh = |session: &Arc<Session>| {
        let state = lock(&session.state);
        let file = state.projects[0].file.clone().unwrap();
        let mesh = file.model.objects()[0].shape().parts()[1].mesh.clone();
        mesh.bounds().unwrap()
    };
    let (_, high) = text_mesh(&session);
    assert!((high[2] - 0.985).abs() < 1e-5, "{high:?}");
    let mut surface = style(&json!(0), "Hello");
    surface["use_surface"] = json!(true);
    let on = |surface: &Value| {
        ask(
            &session,
            "text_edit",
            json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part", "merge": true, "style": surface }),
        )
    };
    let _ = on(&surface);
    let (low, high) = text_mesh(&session);
    assert!(
        high[2] > 1.0 - 1e-5 && low[2] < -0.015 + 1e-5,
        "{low:?} {high:?}"
    );
    let info = ask(
        &session,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["style"]["use_surface"], true);
    // A keystroke more: the surface kept from the change before is used.
    let kept = lock(&session.fonts)
        .surface
        .as_ref()
        .map(|(_, s)| Arc::as_ptr(s));
    surface["text"] = json!("Hello!");
    let _ = on(&surface);
    let now = lock(&session.fonts)
        .surface
        .as_ref()
        .map(|(_, s)| Arc::as_ptr(s));
    assert!(kept.is_some() && kept == now);
    // Turned off, flat again.
    surface["use_surface"] = json!(false);
    surface["text"] = json!("Hello");
    let _ = on(&surface);
    let (_, high) = text_mesh(&session);
    assert!((high[2] - 0.985).abs() < 1e-5, "{high:?}");

    // Saved and opened again, it is the same text in the same font.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("text.3mf");
    let saved = ask(
        &session,
        "project_save",
        json!({ "path": path.to_string_lossy() }),
    );
    assert_eq!(saved["saved"], true, "{saved}");
    let again = Arc::new(Session::new(None));
    again.use_font_dirs(Vec::new());
    ask(
        &again,
        "project_open",
        json!({ "path": path.to_string_lossy() }),
    );
    let scene = ask(&again, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let part = scene["objects"][0]["part_list"][1]["id"].clone();
    let info = ask(
        &again,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["style"]["text"], "Hello");
    assert_eq!(info["face"], 0);
}

#[test]
fn a_text_with_no_object_is_an_object_on_the_plate() {
    let session = session();
    let added = ask(
        &session,
        "text_edit",
        json!({ "op": "add", "style": style(&json!(0), "Tag") }),
    );
    assert_eq!(added["done"], "Add Emboss text object");
    assert_eq!(added["scene"]["objects"][0]["name"], "Tag");
    assert_eq!(added["made"].as_array().unwrap().len(), 1);
}

/// "Use surface" turned on for a text standing off the surface moves it
/// onto the surface first (`calc_surface_offset`); an object of one text
/// has no other surface, and stays flat (`is_the_only_one_part`).
#[test]
fn use_surface_moves_the_text_onto_the_surface_and_not_for_a_lone_text() {
    let lone = session();
    let session = session();
    ask(&session, "project_open", json!({ "path": reference(BARE) }));
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let reach = &scene["placings"][0]["box"];
    let middle: Vec<f64> = (0..2)
        .map(|i| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0)
        .collect();
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle[0], middle[1], 100.0], "direction": [0.0, 0.0, -1.0],
            "style": style(&json!(0), "Up"),
        }),
    );
    let part = added["part"].clone();
    // 2 mm over the top ("From surface").
    let mut away = style(&json!(0), "Up");
    away["distance"] = json!(2.0);
    ask(
        &session,
        "text_edit",
        json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part", "style": away }),
    );
    let info = ask(
        &session,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert!(
        (info["distance"].as_f64().unwrap() - 2.0).abs() < 1e-6,
        "{info}"
    );
    let mut on = style(&json!(0), "Up");
    on["use_surface"] = json!(true);
    on["distance"] = json!(2.0);
    ask(
        &session,
        "text_edit",
        json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part", "style": on }),
    );
    // Its origin is on the surface now: no distance left.
    let info = ask(
        &session,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["distance"], Value::Null, "{info}");
    assert_eq!(info["style"]["use_surface"], true);

    // A text that is an object of its own: "Use surface" is not used.
    let added = ask(
        &lone,
        "text_edit",
        json!({ "op": "add", "style": style(&json!(0), "Tag") }),
    );
    let object = added["scene"]["objects"][0]["id"].clone();
    let part = added["part"].clone();
    let mut on = style(&json!(0), "Tag");
    on["use_surface"] = json!(true);
    ask(
        &lone,
        "text_edit",
        json!({ "op": "set", "object": object, "part": part, "kind": "part", "style": on }),
    );
    let info = ask(
        &lone,
        "text_part",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(info["style"]["use_surface"], false);
}

/// The Text tool's "Rotation" on a copy scaled unevenly and mirrored is the
/// turn it shows in the scene (SurfaceDrag.cpp `calc_angle`).
#[test]
fn a_text_turns_as_asked_on_a_scaled_and_mirrored_copy() {
    let session = session();
    ask(&session, "project_open", json!({ "path": reference(BARE) }));
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let (sin, cos) = 30.0f64.to_radians().sin_cos();
    let scene = ask(
        &session,
        "scene_edit",
        json!({ "op": "transform", "copies": [{ "id": copy, "matrix": [
            -1.5 * cos, -1.5 * sin, 0.0, 0.0,
            -sin, cos, 0.0, 0.0,
            0.0, 0.0, 1.2, 0.0,
            135.0, 135.0, 20.0, 1.0,
        ] }] }),
    );
    let reach = &scene["scene"]["placings"][0]["box"];
    let middle = |i: usize| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0;
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle(0), -500.0, middle(2)], "direction": [0.0, 1.0, 0.0],
            "style": style(&json!(0), "Hello"),
        }),
    );
    let part = added["part"].clone();
    for wanted in [30.0, -10.0] {
        let mut turned = style(&json!(0), "Hello");
        turned["angle"] = json!(wanted);
        ask(
            &session,
            "text_edit",
            json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part", "style": turned }),
        );
        let info = ask(
            &session,
            "text_part",
            json!({ "object": object, "part": part, "copy": copy }),
        );
        let angle = info["angle"].as_f64().unwrap();
        assert!((angle - wanted).abs() < 1e-3, "{angle} for {wanted}");
    }
}

/// Two fonts put into one file, as a collection is made: a head with where
/// each starts, then the fonts, their tables' places counted from the
/// file's start.
fn collection_of(fonts: [Vec<u8>; 2]) -> Vec<u8> {
    let mut out = b"ttcf\0\x01\0\0\0\0\0\x02".to_vec();
    let first = 20u32;
    let second = first + (fonts[0].len() as u32).next_multiple_of(4);
    for start in [first, second] {
        out.extend(start.to_be_bytes());
    }
    for (mut font, start) in fonts.into_iter().zip([first, second]) {
        let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        for at in 0..tables {
            let place = 12 + 16 * at + 8;
            let was = u32::from_be_bytes(font[place..place + 4].try_into().unwrap());
            font[place..place + 4].copy_from_slice(&(was + start).to_be_bytes());
        }
        out.resize(start as usize, 0);
        out.extend(font);
    }
    out
}

#[test]
fn a_font_of_a_collection_is_written_and_found_by_its_number() {
    let dir = tempfile::tempdir().unwrap();
    let read = |name: &str| std::fs::read(reference(&format!("resources/fonts/{name}"))).unwrap();
    let both = collection_of([
        read("NanumGothic-Regular.ttf"),
        read("NanumGothic-Bold.ttf"),
    ]);
    std::fs::write(dir.path().join("Both.ttc"), both).unwrap();
    let list = find_fonts(&[dir.path().to_owned()], None);
    let numbers: Vec<u32> = list.faces.iter().map(|face| face.index).collect();
    assert_eq!(numbers, [0, 1], "{:?}", list.skipped);
    assert_eq!(list.files(), [0, 0]);

    let page = style(&json!(0), "Hello");
    let regular = configuration(&page, &list.faces[0], None).unwrap();
    assert_eq!(regular.collection, None);
    let bold = configuration(&page, &list.faces[1], Some(&regular)).unwrap();
    assert_eq!(bold.collection, Some(1));
    assert_eq!(list.find(&regular), Some(0));
    assert_eq!(list.find(&bold), Some(1));
    // Back to the first, the number goes.
    let again = configuration(&page, &list.faces[0], Some(&bold)).unwrap();
    assert_eq!(again.collection, None);

    // As the reference writes one: the face by its name, the number by
    // hand. The number says what the text was drawn with.
    let mut named = regular.clone();
    named.descriptor_type = edge_engine::DescriptorType::Mac;
    named.font_descriptor = mac_descriptor(&list.faces[1].info.postscript, 10.0);
    assert_eq!(list.find(&named), Some(0));
    named.collection = Some(1);
    assert_eq!(list.find(&named), Some(1));
    // A number the file has no font for: the face named.
    named.collection = Some(7);
    assert_eq!(list.find(&named), Some(1));
}

#[test]
fn a_text_is_mirrored_about_its_middle_and_stays_a_text() {
    let session = session();
    ask(&session, "project_open", json!({ "path": reference(BARE) }));
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let reach = &scene["placings"][0]["box"];
    let middle = |i: usize| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0;
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle(0), -500.0, middle(2)], "direction": [0.0, 1.0, 0.0],
            "style": style(&json!(0), "Hello"),
        }),
    );
    let part = added["part"].as_u64().unwrap();
    let placed = || {
        let state = lock(&session.state);
        let model = &state.projects[0].file.as_ref().unwrap().model;
        model.emboss_frame(object.as_u64().unwrap(), part).unwrap()
    };
    let was = placed();
    for (axis, row) in [("x", 0), ("y", 1)] {
        let before = placed();
        let set = ask(
            &session,
            "text_edit",
            json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part",
                "style": style(&json!(0), "Hello"), "mirror": axis }),
        );
        assert_eq!(set["done"], "Set Mirror");
        let after = placed();
        assert!((after.determinant() + before.determinant()).abs() < 1e-9);
        for i in 0..4 {
            for k in 0..3 {
                let sign = if i == row { -1.0 } else { 1.0 };
                assert!((after.rows[i][k] - sign * before.rows[i][k]).abs() < 1e-9);
            }
        }
        // Its text can be changed as before, where it stands.
        ask(
            &session,
            "text_edit",
            json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part",
                "style": style(&json!(0), "Hallo") }),
        );
        assert_eq!(placed().rows, after.rows);
    }
    // Both ways is half a turn.
    assert!((placed().determinant() - was.determinant()).abs() < 1e-9);
    let error = session
        .call(
            "text_edit",
            &json!({ "op": "set", "object": object, "part": part, "copy": copy, "kind": "part",
                "style": style(&json!(0), "Hello"), "mirror": "z" }),
        )
        .unwrap_err();
    assert!(error.contains("mirroring z"), "{error}");
}

/// A cylinder standing on Z, `n` sides, as an STL file.
fn cylinder(radius: f64, height: f64, n: usize) -> String {
    use std::fmt::Write as _;
    let rim = |at: usize, z: f64| {
        let (sin, cos) = (std::f64::consts::TAU * (at % n) as f64 / n as f64).sin_cos();
        [radius * cos, radius * sin, z]
    };
    let mut out = String::from("solid a\n");
    for at in 0..n {
        let [a, b, c, d] = [
            rim(at, 0.0),
            rim(at + 1, 0.0),
            rim(at + 1, height),
            rim(at, height),
        ];
        let (low, high) = ([0.0; 3], [0.0, 0.0, height]);
        for corners in [[a, b, c], [a, c, d], [low, b, a], [high, d, c]] {
            out.push_str("facet normal 0 0 0\nouter loop\n");
            for [x, y, z] in corners {
                let _ = writeln!(out, "vertex {x} {y} {z}");
            }
            out.push_str("endloop\nendfacet\n");
        }
    }
    out.push_str("endsolid a\n");
    out
}

#[test]
fn a_text_is_set_out_letter_by_letter_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cylinder.stl");
    std::fs::write(&path, cylinder(20.0, 30.0, 180)).unwrap();
    let session = session();
    ask(
        &session,
        "project_open",
        json!({ "path": path.to_string_lossy() }),
    );
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let reach = &scene["placings"][0]["box"];
    let middle = |i: usize| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0;
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle(0), -500.0, middle(2)], "direction": [0.0, 1.0, 0.0],
            "style": style(&json!(0), "Hello you"),
        }),
    );
    let at = json!({ "object": object, "part": added["part"], "copy": copy });
    // How deep the text's own box is.
    let deep = || {
        let state = lock(&session.state);
        let model = &state.projects[0].file.as_ref().unwrap().model;
        let part = &model.objects()[0].shape().parts()[1];
        let (low, high) = part.mesh.bounds().unwrap();
        f64::from(high[2] - low[2])
    };
    let set = |more: Value| {
        let mut args =
            json!({ "op": "set", "kind": "part", "style": style(&json!(0), "Hello you") });
        for (key, value) in at.as_object().unwrap() {
            args[key] = value.clone();
        }
        for (key, value) in more.as_object().unwrap() {
            args["style"][key] = value.clone();
        }
        ask(&session, "text_edit", args)
    };
    let lines = || ask(&session, "text_lines", at.clone())["lines"].clone();
    assert!((deep() - 1.0).abs() < 1e-3);
    assert_eq!(lines(), json!([]));

    set(json!({ "per_glyph": true }));
    assert!(deep() > 5.0, "{}", deep());
    let info = ask(&session, "text_part", at.clone());
    assert_eq!(info["style"]["per_glyph"], true);
    assert_eq!(info["lost"], 0);
    let drawn = lines();
    let line = drawn.as_array().unwrap();
    // Each side of the outline by its two ends.
    assert_eq!(line.len(), 6 * 180);
    // The outline is the cylinder's, where it stands.
    for point in line.chunks(3) {
        let [x, y] = [0, 1].map(|i| point[i].as_f64().unwrap() - middle(i));
        assert!((x.hypot(y) - 20.0).abs() < 1e-3);
    }
    // "From surface" is what the letters stand off by, and stays.
    let near = deep();
    set(json!({ "per_glyph": true, "distance": 0.5 }));
    let info = ask(&session, "text_part", at.clone());
    let distance = info["distance"].as_f64().unwrap();
    assert!((distance - 0.5).abs() < 1e-3, "{distance}");
    set(json!({ "per_glyph": true, "size": 10.5 }));
    let info = ask(&session, "text_part", at.clone());
    assert!((info["distance"].as_f64().unwrap() - 0.5).abs() < 1e-3);
    assert!(deep() > near);

    set(json!({ "per_glyph": true, "use_surface": true }));
    assert!(deep() > 5.0);
    set(json!({ "per_glyph": false, "distance": 0.0 }));
    assert!((deep() - 1.0).abs() < 1e-3);
    assert_eq!(lines(), json!([]));
}

#[test]
fn a_text_is_curved_along_a_round_face_and_centred_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.stl");
    std::fs::write(&path, cylinder(30.0, 5.0, 180)).unwrap();
    let session = session();
    ask(
        &session,
        "project_open",
        json!({ "path": path.to_string_lossy() }),
    );
    let scene = ask(&session, "scene", json!({}));
    let object = scene["objects"][0]["id"].clone();
    let copy = scene["placings"][0]["id"].clone();
    let reach = &scene["placings"][0]["box"];
    let middle = |i: usize| (reach[0][i].as_f64().unwrap() + reach[1][i].as_f64().unwrap()) / 2.0;
    let added = ask(
        &session,
        "text_edit",
        json!({
            "op": "add", "object": object, "copy": copy, "kind": "part",
            "origin": [middle(0) + 2.0, middle(1) + 3.0, 100.0], "direction": [0.0, 0.0, -1.0],
            "style": style(&json!(0), "Round"),
        }),
    );
    let at = json!({ "object": object, "part": added["part"], "copy": copy });
    let set = |style_more: Value, more: Value| {
        let mut args = json!({ "op": "set", "kind": "part", "style": style(&json!(0), "Round") });
        for (key, value) in at
            .as_object()
            .unwrap()
            .iter()
            .chain(more.as_object().unwrap())
        {
            args[key] = value.clone();
        }
        for (key, value) in style_more.as_object().unwrap() {
            args["style"][key] = value.clone();
        }
        ask(&session, "text_edit", args)
    };
    let info = || ask(&session, "text_part", at.clone());
    let shown = || ask(&session, "text_lines", at.clone());
    assert_eq!(info()["style"]["curve"], Value::Null);

    // Ticked over a disc of 30 mm: its edge, the letters and a margin in.
    set(json!({}), json!({ "curve_on": true }));
    let curve = info()["style"]["curve"].clone();
    assert_eq!(curve["by"], "radius");
    let radius = curve["amount"].as_f64().unwrap();
    assert!((18.0..28.5).contains(&radius), "{radius}");
    let said = shown();
    assert!((said["curve"]["radius"].as_f64().unwrap() - radius).abs() < 1e-3);
    assert_eq!(said["curve"]["too_long"], false);
    // 180 pieces of the circle and the two of the cross.
    assert_eq!(said["lines"].as_array().unwrap().len(), 182 * 6);

    // Centred: the circle's middle is the disc's.
    set(json!({ "curve": curve }), json!({ "curve_center": true }));
    let lines = shown()["lines"].clone();
    let lines: Vec<f64> = (lines.as_array().unwrap().iter())
        .map(|v| v.as_f64().unwrap())
        .collect();
    for point in lines[..180 * 6].chunks(3) {
        let far = (point[0] - middle(0)).hypot(point[1] - middle(1));
        assert!((far - radius).abs() < 1e-3, "{far}");
    }

    // What is not said is kept; letter by letter only on the surface.
    set(json!({ "size": 6.0, "per_glyph": true }), json!({}));
    let now = info();
    assert_eq!(now["style"]["curve"], curve);
    assert_eq!(now["style"]["per_glyph"], false);
    let by_angle = json!({ "by": "angle", "amount": 90.0, "inside": false, "rigid": true });
    set(
        json!({ "size": 6.0, "per_glyph": true, "use_surface": true, "curve": by_angle }),
        json!({}),
    );
    let now = info();
    assert_eq!(now["style"]["curve"], by_angle);
    assert_eq!(now["style"]["per_glyph"], true);
    // A flat face: the arc on it is the flat one.
    let said = shown()["curve"].clone();
    let [flat, on] = [&said["radius"], &said["surface"]["radius"]].map(|v| v.as_f64().unwrap());
    assert!((flat - on).abs() < 0.01 * flat, "{said}");
    set(json!({ "curve": null }), json!({}));
    assert_eq!(info()["style"]["curve"], Value::Null);
}

#[test]
fn drawings_are_put_into_a_text_and_stay_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let session = session();
    let offered = ask(&session, "text_shapes", json!({ "face": 0 }));
    let shapes = offered["shapes"].as_array().unwrap();
    assert_eq!(shapes.len(), 25);
    assert_eq!(shapes[0]["category"], "Geometric");
    assert!(shapes[0]["d"].as_str().unwrap().starts_with('M'));
    let symbols = offered["symbols"].as_array().unwrap();
    assert_eq!(symbols.len(), 8);
    let marks = symbols
        .iter()
        .map(|group| group["marks"].as_array().unwrap());
    assert_eq!(marks.flatten().count(), 122);
    assert_eq!(offered["own"], json!([]));

    // Into an object of a text by itself.
    let added = ask(
        &session,
        "text_edit",
        json!({ "op": "add", "kind": "part", "style": style(&json!(0), "a") }),
    );
    let data = ask(&session, "scene", json!({}));
    let object = data["objects"][0]["id"].clone();
    let copy = data["placings"][0]["id"].clone();
    let at = json!({ "object": object, "part": added["part"], "copy": copy });
    let insert = |inline: &Value, text: &str, what: Value| {
        let args = json!({ "face": 0, "inline": inline, "text": text, "what": what });
        session.call("text_insert", &args)
    };
    let star = insert(&json!([]), "a", json!({ "id": "star" })).unwrap();
    let path = dir.path().join("my logo.svg");
    std::fs::write(
        &path,
        r#"<svg viewBox="0 0 9 9"><circle cx="4" cy="4" r="4"/></svg>"#,
    )
    .unwrap();
    let logo = insert(&star["inline"], "a", json!({ "path": path })).unwrap();
    let table = &logo["inline"];
    assert_eq!(table.as_array().unwrap().len(), 2);
    assert_eq!(table[1]["id"], "my logo");
    let words = format!(
        "a{}{}",
        star["ch"].as_str().unwrap(),
        logo["ch"].as_str().unwrap()
    );
    let font = json!({ "face": 0, "inline": table });
    let font = ask(&session, "text_box_font", font);
    assert!(font["font"].as_str().unwrap().starts_with("00010000"));

    let set = |more: Value| {
        let mut args = json!({ "op": "set", "kind": "part", "style": style(&json!(0), &words) });
        for (key, value) in at.as_object().unwrap() {
            args[key] = value.clone();
        }
        for (key, value) in more.as_object().unwrap() {
            args["style"][key] = value.clone();
        }
        ask(&session, "text_edit", args)
    };
    set(json!({ "inline": table }));
    let info = ask(&session, "text_part", at.clone());
    assert_eq!(
        (&info["style"]["inline"], &info["lost"]),
        (table, &json!(0))
    );
    // A change that says nothing of them keeps them.
    set(json!({ "size": 12.0 }));
    let info = ask(&session, "text_part", at.clone());
    assert_eq!(&info["style"]["inline"], table);

    // In the project's file, and from it into another text.
    let file = dir.path().join("text.3mf");
    ask(&session, "project_save", json!({ "path": file }));
    let other = self::session();
    ask(&other, "project_open", json!({ "path": file }));
    let offered = ask(&other, "text_shapes", json!({ "face": 0 }));
    assert_eq!(offered["own"][0]["name"], "my logo");
    let key = offered["own"][0]["key"].clone();
    let again = json!({ "face": 0, "text": "", "what": { "key": key } });
    let again = ask(&other, "text_insert", again);
    assert_eq!(again["inline"][0]["f"], key);

    // What cannot be put in, in the reference's words.
    let full = star["ch"].as_str().unwrap().repeat(200);
    let refused = |text: &str, what: Value| insert(&json!([]), text, what).unwrap_err();
    assert_eq!(
        refused(&full, json!({ "id": "star" })),
        "A text can hold at most 200 shapes."
    );
    let empty = refused("", json!({ "data": "<svg/>", "name": "none.svg" }));
    assert_eq!(
        empty,
        "The SVG file cannot be inserted into the text (none.svg): the SVG drawing shows nothing."
    );
    // A character that stands for nothing here is said.
    set(json!({ "text": "a\u{f8f0}", "inline": [] }));
    let info = ask(&session, "text_part", at.clone());
    assert_eq!(info["lost"], 1);
}
