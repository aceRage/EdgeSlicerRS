use std::path::Path;

use super::*;

const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

struct Tool {
    session: Arc<Session>,
    copy: u64,
    object: u64,
    part: u64,
}

impl Tool {
    fn new() -> Self {
        let model = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer")
            .join(BARE);
        let session = Arc::new(Session::new(None));
        ask(&session, "project_open", json!({ "path": model }));
        let scene = ask(&session, "scene", json!({}));
        let copy = scene["placings"][0]["id"].as_u64().unwrap();
        let state = ask(&session, "texture_state", json!({ "copy": copy }));
        Self {
            copy,
            object: state["object"].as_u64().unwrap(),
            part: state["part"].as_u64().unwrap(),
            session,
        }
    }

    fn state(&self) -> Value {
        ask(&self.session, "texture_state", json!({ "copy": self.copy }))
    }

    /// The box of the copy on the bed.
    fn box_of(&self) -> Value {
        ask(&self.session, "scene", json!({}))["placings"][0]["box"].clone()
    }

    fn try_with(&self, name: &str, mut more: Value) -> Result<Value, String> {
        more["object"] = json!(self.object);
        more["part"] = json!(self.part);
        self.session.call(name, &more)
    }

    fn edit(&self, more: Value) -> Value {
        self.try_with("texture_edit", more).unwrap()
    }

    /// Paints the whole of the part with a layer.
    fn paint(&self, slot: u8) {
        let open = json!({ "kind": "texture", "slot": slot, "part": self.part, "copy": self.copy });
        ask(&self.session, "paint_open", open);
        let whole = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
        let all = json!({ "op": "paint_all", "state": 1, "matrix": whole, "name": "Paint" });
        self.session.call_bytes("paint_event", &all).unwrap();
        ask(&self.session, "paint_close", json!({}));
    }
}

#[test]
fn layers_are_made_changed_ordered_and_taken_back() {
    let tool = Tool::new();
    assert_eq!(tool.state()["layers"], json!([]));
    assert_eq!(tool.edit(json!({ "op": "add" }))["slot"], 0);
    let says = json!({ "depth_mm": 99, "blend_mode": 4, "invert": true, "name": "Mine" });
    tool.edit(json!({ "op": "set", "slot": 0, "says": says }));
    assert_eq!(tool.edit(json!({ "op": "add" }))["slot"], 1);
    tool.edit(json!({ "op": "move", "slot": 1, "by": -1 }));
    let layers = tool.state()["layers"].clone();
    assert_eq!(
        (&layers[0]["slot"], &layers[1]["slot"]),
        (&json!(1), &json!(0))
    );
    // No more than there may be.
    assert_eq!(layers[1]["depth_mm"], 10.0);
    assert_eq!(
        (&layers[1]["name"], &layers[1]["invert"]),
        (&json!("Mine"), &json!(true))
    );
    assert_eq!(layers[1]["path"], Value::Null);
    // With the reference's own textures beside the profiles or without.
    assert_eq!(
        layers[0]["image"],
        json!(!tool.state()["library"][0].is_null())
    );
    ask(&tool.session, "undo", json!({}));
    assert_eq!(tool.state()["layers"][0]["slot"], 0);
    for (what, args) in [
        (
            "a layer that is not there",
            json!({ "op": "remove", "slot": 5 }),
        ),
        ("past the end", json!({ "op": "move", "slot": 1, "by": 1 })),
        (
            "what a layer has not",
            json!({ "op": "set", "slot": 0, "says": { "slot": 3 } }),
        ),
        (
            "a word for a number",
            json!({ "op": "set", "slot": 0, "says": { "depth_mm": "deep" } }),
        ),
        (
            "no image",
            json!({ "op": "image", "slot": 0, "data": "AAAA" }),
        ),
        (
            "a way out",
            json!({ "op": "image", "slot": 0, "library": "../../images/OrcaSlicer" }),
        ),
    ] {
        assert!(tool.try_with("texture_edit", args).is_err(), "{what}");
    }
    for _ in 2..8 {
        tool.edit(json!({ "op": "add" }));
    }
    assert!(
        tool.try_with("texture_edit", json!({ "op": "add" }))
            .is_err()
    );
}

#[test]
fn a_layer_is_laid_on_from_a_view_and_through_a_frame() {
    let tool = Tool::new();
    tool.edit(json!({ "op": "add" }));
    let scene = ask(&tool.session, "scene", json!({}));
    let matrix = scene["placings"][0]["matrix"].clone();
    let corner = |k: usize| -> [f64; 3] {
        std::array::from_fn(|axis| scene["placings"][0]["box"][k][axis].as_f64().unwrap())
    };
    let (low, high) = (corner(0), corner(1));
    let middle: [f64; 3] = std::array::from_fn(|k| (low[k] + high[k]) / 2.0);
    let open = json!({ "kind": "texture", "slot": 0, "part": tool.part, "copy": tool.copy });
    ask(&tool.session, "paint_open", open);
    // From above, without perspective.
    let look = |more: Value| -> Value {
        let mut args = json!({
            "op": "look", "matrix": matrix, "eye": [middle[0], middle[1], 1000.0],
            "right": [1.0, 0.0, 0.0], "up": [0.0, 1.0, 0.0], "ahead": [0.0, 0.0, -1.0],
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        let bytes = tool.session.call_bytes("paint_event", &args).unwrap();
        let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        serde_json::from_slice(&bytes[4..4 + length]).unwrap()
    };
    let layer = || tool.state()["layers"][0].clone();
    // The view alone paints nothing.
    let done = look(json!({}));
    assert_eq!(
        (&done["seen"], &done["done"]),
        (&json!(true), &json!("Texture displacement"))
    );
    let now = layer();
    assert_eq!(
        (&now["projection_method"], &now["known"]),
        (&json!(4), &json!(true))
    );
    assert_eq!(
        (&now["framed"], &now["painted"]),
        (&json!(false), &json!(false))
    );
    let done = look(json!({ "seen": true }));
    assert_eq!(
        done["done"],
        "Select visible faces for texture displacement"
    );
    assert_eq!(layer()["painted"], json!(true));
    // Through a frame 10 mm square on the middle; Tile is off with it.
    let frame = |x: f64, y: f64| {
        json!([
            0.1,
            0.0,
            0.0,
            0.5 - x / 10.0,
            0.0,
            -0.1,
            0.0,
            0.5 + y / 10.0,
            0.0,
            0.0,
            0.0,
            1.0
        ])
    };
    let done = look(json!({ "frame": frame(middle[0], middle[1]) }));
    assert_eq!(done["done"], "Apply texture projection frame");
    let now = layer();
    assert_eq!(
        (&now["framed"], &now["tile_enabled"]),
        (&json!(true), &json!(false))
    );
    // One beside the part changes nothing.
    let before = tool.state();
    let done = look(json!({ "frame": frame(high[0] + 50.0, middle[1]) }));
    assert_eq!(
        (&done["seen"], &done["done"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(tool.state(), before);
    // "Clear" goes back to the view, repeated again; so does a new view.
    tool.edit(json!({ "op": "unframe", "slot": 0 }));
    let now = layer();
    assert_eq!(
        (&now["framed"], &now["tile_enabled"]),
        (&json!(false), &json!(true))
    );
    ask(&tool.session, "undo", json!({}));
    assert_eq!(layer()["framed"], json!(true));
    look(json!({}));
    assert_eq!(
        (&layer()["framed"], &layer()["painted"]),
        (&json!(false), &json!(true))
    );
}

#[test]
fn a_painted_layer_is_baked_as_one_step_and_undone() {
    let tool = Tool::new();
    tool.edit(json!({ "op": "add" }));
    assert_eq!(
        tool.try_with("texture_bake", json!({})).unwrap_err(),
        "Nothing is painted, there is nothing to bake."
    );
    let white = Image::new(2, 2, vec![255; 4]).unwrap().to_png();
    let data = crate::hosts::base64(&white);
    tool.edit(json!({ "op": "image", "slot": 0, "name": "White", "data": data }));
    tool.edit(json!({ "op": "fineness", "edge": 2.0 }));
    let image = json!({ "object": tool.object, "part": tool.part, "slot": 0 });
    assert_eq!(
        tool.session.call_bytes("texture_image", &image).unwrap(),
        white
    );
    tool.paint(0);
    let before = tool.state();
    let plain = tool.box_of();
    assert_eq!(before["layers"][0]["painted"], true);
    let done = tool.try_with("texture_bake", json!({})).unwrap();
    assert_eq!(done["done"], "Bake texture displacement");
    let after = tool.state();
    assert_eq!(after["layers"][0]["painted"], false);
    assert_ne!(after["mesh"], before["mesh"]);
    // White stands out by the layer's depth all round, but not at the
    // foot, which stays on the bed.
    let grown = tool.box_of();
    for (end, axis, by) in [
        (0, 0, -0.4),
        (0, 1, -0.4),
        (0, 2, 0.0),
        (1, 0, 0.4),
        (1, 1, 0.4),
        (1, 2, 0.4),
    ] {
        let at = |of: &Value| of[end][axis].as_f64().unwrap();
        let moved = at(&grown) - at(&plain);
        assert!((moved - by).abs() < 1e-3, "{end} {axis}: {moved}");
    }
    ask(&tool.session, "undo", json!({}));
    assert_eq!(tool.state(), before);
    assert_eq!(tool.box_of(), plain);
}

#[test]
fn what_is_done_to_the_project_during_a_bake_is_kept() {
    let tool = Tool::new();
    tool.edit(json!({ "op": "add" }));
    let white = Image::new(2, 2, vec![255; 4]).unwrap().to_png();
    let data = crate::hosts::base64(&white);
    tool.edit(json!({ "op": "image", "slot": 0, "name": "White", "data": data }));
    tool.edit(json!({ "op": "fineness", "edge": 0.4 }));
    tool.paint(0);
    let plain = tool.box_of();
    std::thread::scope(|scope| {
        let bake = scope.spawn(|| tool.try_with("texture_bake", json!({})).unwrap());
        // Renamed as soon as the bake is under way.
        while ask(&tool.session, "mesh_progress", json!({}))["running"] != true
            && !bake.is_finished()
        {
            std::thread::yield_now();
        }
        let args = json!({ "op": "rename", "object": tool.object, "name": "Relief" });
        ask(&tool.session, "scene_edit", args);
        bake.join().unwrap();
    });
    let scene = ask(&tool.session, "scene", json!({}));
    assert_eq!(scene["objects"][0]["name"], "Relief");
    assert_ne!(tool.box_of(), plain);
}
