use serde_json::{Value, json};

use super::*;

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn refusal(session: &Arc<Session>, name: &str, args: Value) -> String {
    session.call(name, &args).unwrap_err()
}

/// White paper of 200 by 100 points with a red square at its left, as large
/// as `red`, and a blue one at its right, as a page sends it.
fn sent(red: usize) -> String {
    let rgba = (0..200 * 100usize).flat_map(|i| {
        let (x, y) = (i % 200, i / 200);
        if (20..20 + red).contains(&x) && (20..20 + red).contains(&y) {
            [220, 30, 30, 255]
        } else if (120..180).contains(&x) && (20..80).contains(&y) {
            [20, 40, 220, 255]
        } else {
            [255u8; 4]
        }
    });
    let png = Picture::new(200, 100, rgba.collect())
        .unwrap()
        .png()
        .unwrap();
    format!("data:image/png;base64,{}", crate::hosts::base64(&png))
}

fn session() -> Arc<Session> {
    let session = Arc::new(Session::new(None));
    ask(&session, "project_new", json!({}));
    session
}

fn opened(session: &Arc<Session>, more: Value) -> Value {
    let mut args = json!({ "data": sent(60), "name": "Flag.png" });
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    ask(session, "image_trace_open", args)
}

fn objects(session: &Arc<Session>) -> Vec<Value> {
    let scene = ask(session, "scene", json!({}));
    scene["objects"].as_array().cloned().unwrap_or_default()
}

fn parts(object: &Value) -> Vec<Value> {
    object["part_list"].as_array().unwrap().clone()
}

/// The trace on the plate as an object of its own.
fn added(session: &Arc<Session>, change: Value) -> Value {
    let open = opened(session, json!({}));
    let mut settings = open["settings"].clone();
    for (key, value) in change.as_object().unwrap() {
        settings[key] = value.clone();
    }
    ask(
        session,
        "image_trace_make",
        json!({ "picture": open["picture"], "settings": settings }),
    )
}

/// The object on the plate and its parts.
fn made(session: &Arc<Session>) -> (Value, Vec<Value>) {
    let object = objects(session).pop().unwrap();
    let list = parts(&object);
    (object["id"].clone(), list)
}

fn near(found: &Value, wanted: f64, by: f64) {
    let found = found.as_f64().unwrap();
    assert!((found - wanted).abs() < by, "{found} for {wanted}");
}

fn as_file(name: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name).to_string_lossy().into_owned();
    (dir, path)
}

#[test]
fn a_picture_is_shown_as_its_colours() {
    let session = session();
    let open = opened(&session, json!({}));
    assert_eq!(
        (&open["name"], &open["alpha"]),
        (&json!("Flag"), &json!(false))
    );
    assert_eq!(open["limits"].as_array().unwrap().len(), 6);
    let settings = &open["settings"];
    assert_eq!(
        (&settings["colors"], &settings["width"]),
        (&json!(4), &json!(40.0))
    );
    let shown = |settings: &Value, chosen: Value| {
        let args = json!({ "picture": open["picture"], "settings": settings, "chosen": chosen });
        ask(&session, "image_trace_preview", args)
    };
    let seen = shown(settings, json!([]));
    assert_eq!(seen["found"], 2);
    near(&seen["height"], 20.0, 1e-9);
    assert_eq!(seen["box"], json!([0.0, -20.0, 40.0, 20.0]));
    let layers = seen["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 2);
    assert!(layers.iter().all(|layer| layer["depth"] == 1.0));
    // 0.2 mm a point: as fine as it can be, not told of.
    near(&seen["point"], 0.2, 1e-9);
    assert_eq!(seen["warnings"], json!([]));

    let mut large = settings.clone();
    large["width"] = json!(100.0);
    large["layout"] = json!("stacked");
    let seen = shown(&large, json!([]));
    assert!(seen["warnings"][0].as_str().unwrap().contains("nozzle"));
    near(&seen["layers"][1]["depth"], 1.4, 1e-9);
    // White alone has nothing to trace.
    let args = json!({ "picture": open["picture"], "settings": { "colors": 1, "threshold": 0, "auto_threshold": false } });
    let nothing = ask(&session, "image_trace_preview", args);
    assert!(!nothing["error"].as_str().unwrap().is_empty());
}

#[test]
fn a_trace_is_added_changed_and_taken_back_in_single_steps() {
    let session = session();
    let step = added(&session, json!({ "depth": 2.0 }));
    assert_eq!(step["done"], "Add embossed object");
    assert_eq!(step["settings"]["depth"], 2.0);
    let (object, list) = made(&session);
    assert_eq!(objects(&session)[0]["name"], "Flag");
    let names: Vec<_> = list.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Flag - 1", "Flag - 2"]);

    let told = |part: &Value| {
        ask(
            &session,
            "svg_part",
            json!({ "object": object, "part": part["id"] }),
        )
    };
    let second = told(&list[1]);
    assert_eq!(
        (&second["trace"], &second["ground"]),
        (&json!([2, 2]), &json!(false))
    );
    assert_eq!(
        (&second["name"], &second["depth"]),
        (&json!("Flag - 2"), &json!(2.0))
    );

    // Its settings and its picture come from the project.
    let edit = json!({ "object": object, "part": list[1]["id"] });
    let open = ask(&session, "image_trace_open", edit.clone());
    assert_eq!(
        (&open["name"], &open["size"]),
        (&json!("Flag"), &json!([200, 100]))
    );
    assert_eq!(open["chosen"].as_array().unwrap().len(), 2);
    let mut settings = open["settings"].clone();
    assert_eq!(settings["depth"], 2.0);
    settings["remove_background"] = json!(false);
    settings["width"] = json!(80.0);
    let change = ask(
        &session,
        "image_trace_make",
        json!({ "picture": open["picture"], "settings": settings, "chosen": open["chosen"], "edit": edit }),
    );
    assert_eq!(change["done"], "Edit image trace");
    let (_, now) = made(&session);
    assert_eq!(now.len(), 3);
    assert_eq!(
        (&now[0]["id"], &now[1]["id"]),
        (&list[0]["id"], &list[1]["id"])
    );
    near(&told(&now[2])["size"][0], 80.0, 0.6);

    ask(&session, "undo", json!({}));
    assert_eq!(made(&session).1.len(), 2);
    ask(&session, "undo", json!({}));
    assert!(objects(&session).is_empty());
    ask(&session, "redo", json!({}));
    assert_eq!(made(&session).1.len(), 2);
}

#[test]
fn a_trace_without_its_picture_asks_for_the_file_again() {
    let session = session();
    added(&session, json!({ "keep_source": false }));
    let (object, list) = made(&session);
    let edit = json!({ "object": object, "part": list[0]["id"] });
    assert_eq!(
        ask(&session, "image_trace_open", edit.clone()),
        json!({ "missing": true })
    );
    let open = opened(&session, edit);
    assert_eq!(open["settings"]["keep_source"], false);
    assert_eq!(open["chosen"].as_array().unwrap().len(), 2);
    let other = json!({ "object": object, "part": 1 });
    assert!(!refusal(&session, "image_trace_open", other).is_empty());
}

#[test]
fn its_colours_move_together_and_keep_their_own_depth() {
    let session = session();
    added(&session, json!({}));
    let (object, list) = made(&session);
    let copy = ask(&session, "scene", json!({}))["placings"][0]["id"].clone();
    let told = |part: &Value| {
        let args = json!({ "object": object, "part": part["id"], "copy": copy });
        ask(&session, "svg_part", args)
    };
    let set = |change: Value| {
        let mut args =
            json!({ "op": "set", "object": object, "part": list[0]["id"], "copy": copy });
        for (key, value) in change.as_object().unwrap() {
            args[key] = value.clone();
        }
        ask(&session, "svg_edit", args)
    };
    let size = told(&list[1])["size"][0].as_f64().unwrap();
    set(json!({ "angle": 30.0 }));
    near(&told(&list[1])["angle"], 30.0, 1e-6);
    set(json!({ "size": [24.0, 24.0] }));
    near(&told(&list[1])["size"][0], size * 2.0, 0.5);
    set(json!({ "depth": 3.0 }));
    near(&told(&list[0])["depth"], 3.0, 1e-9);
    near(&told(&list[1])["depth"], 1.0, 1e-9);
}

#[test]
fn outlines_go_into_a_dxf_file() {
    let session = session();
    let open = opened(&session, json!({}));
    let (_dir, path) = as_file("flag");
    let args = json!({ "picture": open["picture"], "settings": open["settings"], "path": path });
    let written = ask(&session, "image_trace_dxf", args);
    assert_eq!(written["path"], format!("{path}.dxf"));
    let text = std::fs::read_to_string(written["path"].as_str().unwrap()).unwrap();
    assert_eq!(text.matches("0\nPOLYLINE\n").count(), 2);
    assert!(text.contains("\nFilament_1__"), "{}", &text[..800]);

    added(&session, json!({}));
    let (object, list) = made(&session);
    let part = json!({ "object": object, "part": list[0]["id"] });
    assert_eq!(
        ask(&session, "outline_dxf", part.clone())["suggested"],
        "Flag - Flag - 1.dxf"
    );
    let mut args = part;
    args["path"] = json!(path);
    let written = ask(&session, "outline_dxf", args);
    let text = std::fs::read_to_string(written["path"].as_str().unwrap()).unwrap();
    assert!(text.contains("\nFlag_-_1\n"));
    // 12 mm wide about its middle.
    let xs = |text: &str| -> Vec<f64> {
        let lines: Vec<&str> = text.lines().collect();
        (lines.windows(2).step_by(2))
            .skip_while(|pair| pair[1] != "VERTEX")
            .filter(|pair| pair[0] == "10")
            .map(|pair| pair[1].parse().unwrap())
            .collect()
    };
    let xs = xs(&text);
    let most = xs.iter().copied().fold(f64::MIN, f64::max);
    let least = xs.iter().copied().fold(f64::MAX, f64::min);
    assert!(
        (most - 6.0).abs() < 0.2 && (least + 6.0).abs() < 0.2,
        "{least} {most}"
    );
}
