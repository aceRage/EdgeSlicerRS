//! The centres of mass, through the session.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn opened() -> (Arc<Session>, Value) {
    let session = Arc::new(Session::new(None));
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(SMALL);
    let id = ask(&session, "project_open", json!({ "path": path }))["id"].clone();
    (session, id)
}

/// The markers of one kind.
fn of<'a>(answer: &'a Value, kind: &str) -> Vec<&'a Value> {
    (answer["markers"].as_array().unwrap().iter())
        .filter(|marker| marker["kind"] == kind)
        .collect()
}

fn grams(marker: &Value, part: &str) -> f64 {
    marker[part]["grams"].as_f64().unwrap_or(0.0)
}

/// Whether the centre of mass lies in the box it is told with.
fn inside(marker: &Value) -> bool {
    (0..3).all(|axis| {
        let at = |of: &Value| of[axis].as_f64().unwrap();
        let centre = at(&marker["whole"]["centre"]);
        at(&marker["low"]) <= centre && centre <= at(&marker["high"])
    })
}

#[test]
fn a_model_weighs_what_stands_on_the_plate() {
    let (session, id) = opened();
    let answer = ask(&session, "model_masses", json!({ "project": id }));
    let (plates, objects) = (of(&answer, "plate"), of(&answer, "object"));
    assert_eq!(plates.len(), 1, "{answer}");
    assert!(!objects.is_empty());
    assert!(answer["markers"].as_array().unwrap().iter().all(inside));
    let all: f64 = objects.iter().map(|marker| grams(marker, "whole")).sum();
    assert!((grams(plates[0], "whole") - all).abs() < 1e-6);
    // Two parts of one object are an assembly, and told apart only where
    // nothing joins them.
    assert!(objects.iter().any(|marker| marker["assembly"] == true));
    assert_ne!(of(&answer, "piece").len(), 1);
}

#[test]
fn a_print_weighs_what_is_laid_layer_by_layer() {
    let (session, id) = opened();
    ask(&session, "slice", json!({ "project": id }));
    loop {
        let status = ask(&session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let at = |layer: u32| {
        let args = json!({ "project": id, "plate": 1, "layer": layer });
        ask(&session, "print_masses", args)
    };
    let (first, last) = (at(0), at(1_000_000));
    let plate = of(&last, "plate")[0];
    assert!(inside(plate));
    assert_eq!(plate["whole"], plate["so_far"]);
    let begun = grams(of(&first, "plate")[0], "so_far");
    assert!(
        begun > 0.0 && begun < grams(plate, "whole") / 2.0,
        "{begun}"
    );
    // All that is not brim is of an object or holds one up.
    let shared: f64 = (of(&last, "object").iter().chain(&of(&last, "support")))
        .map(|marker| grams(marker, "whole"))
        .sum();
    assert!(shared > 0.0 && shared <= grams(plate, "whole") + 1e-6);
    // The object prints about as heavy as it is hollow, where it stands.
    let model = ask(&session, "model_masses", json!({ "project": id }));
    let (solid, laid) = (of(&model, "object")[0], of(&last, "object")[0]);
    assert!(grams(laid, "whole") < grams(solid, "whole") * 1.1);
}
