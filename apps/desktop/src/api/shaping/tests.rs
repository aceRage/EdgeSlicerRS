use std::{path::Path, sync::Arc};

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

struct Tool {
    session: Arc<Session>,
    anchor: Value,
}

impl Tool {
    /// A pick from above, near the left of the tolerance test.
    fn new() -> Self {
        let model = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer")
            .join(BARE);
        let session = Arc::new(Session::new(None));
        ask(&session, "project_open", json!({ "path": model }));
        let [low, high] = box_of(&session);
        let from = [
            low[0] + (high[0] - low[0]) * 0.02,
            (low[1] + high[1]) / 2.0,
            500.0,
        ];
        let mut look = face(json!({ "origin": from, "direction": [0, 0, -1] }));
        let anchor = ask(&session, "shape_look", look.clone())["anchor"].clone();
        assert!(anchor.is_object());
        look["direction"] = json!([0, 0, 1]);
        let missed = ask(&session, "shape_look", look);
        assert_eq!(
            (&missed["anchor"], &missed["is"]),
            (&Value::Null, &Value::Null)
        );
        Self { session, anchor }
    }

    fn with(&self, name: &str, mut more: Value) -> Result<Value, String> {
        more["anchor"] = self.anchor.clone();
        self.session.call(name, &more)
    }

    /// How high the picked face is.
    fn height(&self) -> f64 {
        let seen = self.with("shape_look", face(json!({}))).unwrap();
        seen["is"]["middle"][2].as_f64().unwrap()
    }
}

fn box_of(session: &Arc<Session>) -> [[f64; 3]; 2] {
    let scene = ask(session, "scene", json!({}));
    serde_json::from_value(scene["placings"][0]["box"].clone()).unwrap()
}

fn face(more: Value) -> Value {
    let mut args = json!({ "take": "face", "within": 1 });
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

fn chain(more: Value) -> Value {
    let mut args = json!({ "take": "chain", "bend": 30, "on": 35 });
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    args
}

#[test]
fn a_face_is_seen_pushed_and_put_back() {
    let tool = Tool::new();
    let was = tool.height();
    let seen = tool.with("shape_look", face(json!({}))).unwrap()["is"].clone();
    assert_eq!(seen["normal"][2].as_f64().unwrap().round(), 1.0, "{seen}");
    let many = seen["triangles"].as_u64().unwrap() as usize;
    assert_eq!(seen["fill"].as_array().unwrap().len(), many);
    assert_eq!(seen["lines"].as_array().unwrap().len() % 2, 0);
    let done = tool.with("shape_push", face(json!({ "by": 0.3 }))).unwrap();
    assert_eq!(done["done"], "Edit");
    assert!((tool.height() - was - 0.3).abs() < 1e-3);
    // The pick is on the same face, higher up.
    let now = tool.with("shape_look", face(json!({}))).unwrap()["is"].clone();
    assert_eq!(now["triangles"], seen["triangles"]);
    let why = tool.with("shape_push", face(json!({ "by": -1000 })));
    assert!(why.unwrap_err().contains("not applied"));
    // Letters stand 0.4 mm over it: past them they are cut into it.
    tool.with("shape_push", face(json!({ "by": 0.5 }))).unwrap();
    assert!((tool.height() - was - 0.8).abs() < 1e-3);
    ask(&tool.session, "undo", json!({}));
    ask(&tool.session, "undo", json!({}));
    assert!((tool.height() - was).abs() < 1e-9);
    let curved = json!({ "take": "curved", "step": 8, "total": 20 });
    assert!(tool.with("shape_look", curved).unwrap()["is"]["area"].is_number());
}

#[test]
fn a_chain_is_seen_and_cut_and_the_pick_let_go_of() {
    let tool = Tool::new();
    let seen = tool.with("shape_look", chain(json!({}))).unwrap()["is"].clone();
    assert!(seen["edges"].as_u64().unwrap() >= 1, "{seen}");
    assert!(seen["far"].as_f64().unwrap() > 0.0);
    let how = json!({ "width": 0.2, "segments": 1 });
    let done = tool.with("shape_bevel", chain(how.clone())).unwrap();
    assert_eq!(
        (&done["done"], &done["note"]),
        (&json!("Bevel edges"), &Value::Null)
    );
    // Another mesh: nothing is picked any more.
    let gone = tool.with("shape_look", chain(json!({}))).unwrap();
    assert_eq!(gone["is"], Value::Null);
    assert!(tool.with("shape_bevel", chain(how)).is_err());
    ask(&tool.session, "undo", json!({}));
    assert_eq!(
        tool.with("shape_look", chain(json!({}))).unwrap()["is"],
        seen
    );
    // Wider than there is room for.
    let wide = json!({ "width": 50, "segments": 4 });
    let done = tool.with("shape_bevel", chain(wide)).unwrap();
    assert!(done["note"].as_str().unwrap().contains("clamped"), "{done}");
}

#[test]
fn what_is_not_said_right_is_refused() {
    let tool = Tool::new();
    for (name, args) in [
        ("shape_look", json!({ "take": "all" })),
        ("shape_look", json!({ "take": "face" })),
        ("shape_push", face(json!({}))),
        ("shape_push", chain(json!({ "by": 1 }))),
        ("shape_push", face(json!({ "by": "far" }))),
        ("shape_bevel", chain(json!({ "width": 1 }))),
    ] {
        assert!(tool.with(name, args.clone()).is_err(), "{name} {args}");
    }
    assert!(tool.session.call("shape_look", &face(json!({}))).is_err());
}
