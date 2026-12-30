use std::sync::Arc;

use serde_json::{Value, json};

use super::{Session, figure};

#[test]
fn figures_have_two_places_at_most() {
    let figures = [20.0, 0.5, 12.345, 100.0, 0.001].map(figure);
    assert_eq!(figures, ["20", "0.5", "12.35", "100", "0"]);
}

#[test]
fn what_is_selected_is_said_with_its_size_and_volume() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    crate::api::edit::tests::boxes(&path, &[([0.0; 3], [20.0, 10.0, 5.0])]);
    let session = Arc::new(Session::new(None));
    let ask = |name: &str, args: Value| {
        session
            .call(name, &args)
            .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
    };
    ask("project_open", json!({ "path": path }));
    let scene = ask("scene", json!({}));
    let copy = scene["placings"][0]["id"].clone();
    let part = scene["objects"][0]["part_list"][0]["id"].clone();
    let facts = |args: Value| ask("object_facts", args)["lines"].clone();
    assert_eq!(
        facts(json!({ "copies": [copy] })),
        json!([
            "Object name: block.stl",
            "Size: 20 x 10 x 5 mm",
            "Volume: 1000 mm³",
            "Triangles: 12"
        ])
    );
    ask(
        "preference_set",
        json!({ "key": "use_inches", "value": "1" }),
    );
    let one = facts(json!({ "copies": [copy], "parts": [part] }));
    assert_eq!(one[1], "Size: 0.79 x 0.39 x 0.2 in");
    assert_eq!(one[2], "Volume: 0.06 in³");
    assert_eq!(
        facts(json!({ "copies": [copy, 999] })),
        json!(["Number of currently selected objects: 2"])
    );
    assert!(
        session
            .call("object_facts", &json!({ "copies": [999] }))
            .is_err()
    );
}
