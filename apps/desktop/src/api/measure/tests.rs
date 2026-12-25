use std::{path::Path, sync::Arc};

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// Two copies of a model opened, as two objects, and the box of each.
fn session() -> (Arc<Session>, [u64; 2]) {
    let model = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(BARE);
    let session = Arc::new(Session::new(None));
    ask(&session, "project_open", json!({ "path": model }));
    ask(
        &session,
        "scene_edit",
        json!({ "op": "add", "path": model }),
    );
    let scene = ask(&session, "scene", json!({}));
    let copies = [0, 1].map(|at| scene["placings"][at]["id"].as_u64().unwrap());
    (session, copies)
}

fn box_of(session: &Arc<Session>, copy: u64) -> [[f64; 3]; 2] {
    let scene = ask(session, "scene", json!({}));
    let placing = (scene["placings"].as_array().unwrap().iter())
        .find(|placing| placing["id"] == copy)
        .unwrap();
    serde_json::from_value(placing["box"].clone()).unwrap()
}

/// What is met straight down over a point `(x, y)` of a copy's box, each
/// from 0 to 1.
fn down(session: &Arc<Session>, copy: u64, x: f64, y: f64, more: Value) -> Value {
    let [low, high] = box_of(session, copy);
    let at = [
        low[0] + (high[0] - low[0]) * x,
        low[1] + (high[1] - low[1]) * y,
        500.0,
    ];
    let mut args = json!({ "origin": at, "direction": [0.0, 0.0, -1.0], "snap": 0.2 });
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    ask(session, "measure_pick", args)["hit"].clone()
}

#[test]
fn a_part_is_picked_measured_and_let_go_of_with_its_object() {
    let (session, [copy, other]) = session();
    let top = down(&session, copy, 0.02, 0.5, json!({}));
    assert_eq!(top["is"]["kind"], "plane", "{top}");
    assert_eq!(top["anchor"]["copy"], copy);
    let height = top["is"]["at"][2].as_f64().unwrap();
    assert!(!top["is"]["triangles"].as_array().unwrap().is_empty());
    let one = down(&session, copy, 0.02, 0.5, json!({ "what": "triangle" }));
    assert_eq!(one["is"]["kind"], "triangle");
    let point = down(&session, copy, 0.02, 0.5, json!({ "take": "point" }));
    assert_eq!(point["is"]["kind"], "point");
    assert_eq!(point["is"]["of"]["kind"], "plane");
    let across = down(&session, other, 0.02, 0.5, json!({ "take": "point" }));

    let between = |first: &Value, second: &Value| {
        ask(
            &session,
            "measure",
            json!({ "first": first["anchor"], "second": second["anchor"] }),
        )
    };
    // Two points as far apart as the copies.
    let is = between(&point, &across);
    let [a, b] = [copy, other].map(|copy| box_of(&session, copy)[0]);
    let wanted = (a[0] - b[0]).hypot(a[1] - b[1]);
    let found = is["between"]["direct"]["length"].as_f64().unwrap();
    assert!((found - wanted).abs() < 1e-2, "{found} for {wanted}");
    assert_eq!(is["between"]["one_copy"], false);
    // Two tops at one height are parallel, nothing between them.
    let is = between(&top, &across);
    assert!(is["between"]["plain"]["length"].as_f64().unwrap().abs() < 1e-3);
    assert_eq!(is["between"]["points"], Value::Null);

    // Deleted, the pick is gone; undone, it is there again.
    ask(
        &session,
        "scene_edit",
        json!({ "op": "delete", "copies": [copy] }),
    );
    assert_eq!(between(&top, &across)["first"], Value::Null);
    ask(&session, "undo", json!({}));
    assert_eq!(between(&top, &across)["first"]["at"][2], json!(height));

    // Nothing there, and what cannot be.
    let missed = ask(
        &session,
        "measure_pick",
        json!({ "origin": [-900.0, -900.0, 500.0], "direction": [0, 0, -1], "snap": 0.2 }),
    );
    assert_eq!(missed["hit"], Value::Null);
    let mut wrong = top["anchor"].clone();
    wrong["triangle"] = json!(9_999_999);
    let is = ask(&session, "measure", json!({ "first": wrong }));
    assert_eq!(is["first"], Value::Null);
    assert!(
        session
            .call(
                "measure_pick",
                &json!({ "origin": [0, 0], "direction": [0, 0, -1], "snap": 1 })
            )
            .is_err()
    );
}

#[test]
fn the_second_is_put_on_the_first_in_one_step() {
    let (session, [copy, other]) = session();
    let first = down(&session, copy, 0.02, 0.5, json!({}));
    let second = down(&session, other, 0.02, 0.5, json!({}));
    let was = box_of(&session, other);
    let edit = |more: Value| {
        let mut args = json!({ "first": first["anchor"], "second": second["anchor"] });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        session.call("measure_edit", &args)
    };
    // Top on top: the other on its head over the first.
    let made = edit(json!({ "op": "centres" })).unwrap();
    assert_eq!(made["done"], "Center coincidence");
    let height = |copy: u64| box_of(&session, copy)[1][2];
    // The faces picked are a little under the highest point: what is over
    // the other's reaches into the first.
    let face = first["is"]["at"][2].as_f64().unwrap();
    let foot = 2.0 * face - height(copy);
    let now = box_of(&session, other);
    assert!((now[0][2] - foot).abs() < 1e-3, "{now:?} on {foot}");
    assert!(
        made["note"]
            .as_str()
            .unwrap()
            .starts_with("Auto-Drop is now off for")
    );
    // A drag of a slider is one step.
    for (at, mm) in [2.0, 4.0, 5.0].into_iter().enumerate() {
        edit(json!({ "op": "apart", "mm": mm, "merge": at > 0 })).unwrap();
    }
    assert!((box_of(&session, other)[0][2] - foot - 5.0).abs() < 1e-3);
    ask(&session, "undo", json!({}));
    assert!((box_of(&session, other)[0][2] - foot).abs() < 1e-3);
    ask(&session, "undo", json!({}));
    assert_eq!(box_of(&session, other), was);
    // Twice as large.
    edit(json!({ "op": "scale", "by": 2.0 })).unwrap();
    let top = height(copy);
    assert!((top - 2.0 * height(other)).abs() < 1e-3);
    // What cannot be done says so and changes nothing.
    assert!(edit(json!({ "op": "sideways" })).is_err());
    assert!(edit(json!({ "op": "spin" })).is_err());
    assert!(edit(json!({ "op": "points" })).is_err());
    assert!(edit(json!({ "op": "scale", "by": -1.0 })).is_err());
}

#[test]
fn two_objects_are_made_one_and_auto_drop_is_turned() {
    let (session, [copy, other]) = session();
    let made = ask(
        &session,
        "scene_edit",
        json!({ "op": "assemble", "copies": [copy, other] }),
    );
    assert_eq!(made["done"], "Assemble");
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"].as_array().unwrap().len(), 1);
    assert_eq!(scene["objects"][0]["name"], "Assembly");
    assert_eq!(scene["objects"][0]["parts"], 2);
    assert_eq!(scene["objects"][0]["auto_drop"], true);
    assert_eq!(scene["placings"][0]["id"], made["made"][0]);
    let object = &scene["objects"][0]["id"];
    ask(
        &session,
        "scene_edit",
        json!({ "op": "auto_drop", "objects": [object], "value": false }),
    );
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"][0]["auto_drop"], false);
    ask(&session, "undo", json!({}));
    ask(&session, "undo", json!({}));
    let scene = ask(&session, "scene", json!({}));
    assert_eq!(scene["objects"].as_array().unwrap().len(), 2);
}
