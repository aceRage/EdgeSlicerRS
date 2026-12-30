//! "Align" and "Distribute" of the Move tool.

use super::*;

fn low(answer: &Value, axis: usize) -> Vec<f64> {
    let placings = answer["scene"]["placings"].as_array().unwrap();
    (placings.iter())
        .map(|placing| (placing["box"][0][axis].as_f64().unwrap() * 100.0).round() / 100.0)
        .collect()
}

#[test]
fn what_is_selected_is_aligned_and_spread() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let blocks = boxes(
        &dir.path().join("block.stl"),
        &[([0.0; 3], [20.0, 10.0, 5.0])],
    );
    stl_project(&session, &blocks);
    let first = ask(&session, "scene", json!({}))["placings"][0]["id"].clone();
    edit(
        &session,
        json!({ "op": "clone", "copies": [first], "count": 2 }),
    );
    let scene = ask(&session, "scene", json!({}));
    let placings = scene["placings"].as_array().unwrap();
    let copies: Vec<Value> = placings.iter().map(|one| one["id"].clone()).collect();
    assert_eq!(copies.len(), 3);

    let align = |more: Value| {
        let mut args = json!({ "op": "align", "copies": copies });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        edit(&session, args)
    };
    let front = align(json!({ "axis": 1, "side": "low", "to": "selected" }));
    let at = low(&front, 1);
    assert_eq!(at, [at[0]; 3]);
    let back = align(json!({
        "axis": 1, "side": "high", "origin": "low", "to": "item", "item": copies[0],
    }));
    assert_eq!(low(&back, 1), [at[0], at[0] + 10.0, at[0] + 10.0]);
    let spread = json!({ "op": "distribute", "copies": copies, "axis": 0 });
    let mut along = low(&edit(&session, spread), 0);
    along.sort_by(f64::total_cmp);
    assert!((along[0] + along[2] - 2.0 * along[1]).abs() < 0.03);

    // Up in the air it stays there, and that is said.
    let up = align(json!({ "axis": 2, "side": "high", "to": "plate" }));
    assert!(low(&up, 2).iter().all(|low| *low > 200.0), "{up}");
    let note = up["note"].as_str().unwrap_or_default();
    assert!(note.contains("Auto-Drop is now off"), "{note}");
    assert!(note.contains("the alignment"), "{note}");

    let refused = |args: Value| session.call("scene_edit", &args).is_err();
    let copies = &copies[..2];
    assert!(refused(
        json!({ "op": "distribute", "copies": copies, "axis": 0 })
    ));
    assert!(refused(
        json!({ "op": "align", "copies": copies, "axis": 0, "side": "up", "to": "plate" })
    ));
}
