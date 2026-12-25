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

/// What `texture_unwrap` answers, read as the page does.
struct Laid {
    word: String,
    how: u32,
    places: Vec<[f32; 2]>,
    centres: Vec<[f32; 2]>,
    stretch: Vec<f32>,
    islands: Vec<[f32; 4]>,
    piece: Vec<u32>,
    triangles: Vec<[u32; 3]>,
}

impl Tool {
    /// With a cube of 20 mm instead, painted whole, its first layer to be
    /// unwrapped.
    fn cube() -> Self {
        let mut stl = String::from("solid cube\n");
        for axis in 0..3 {
            for (side, order) in [(0, [0, 2, 1, 1, 2, 3]), (1, [0, 1, 2, 1, 3, 2])] {
                // The side's corners, counted by its two other axes.
                let corner = |k: usize| {
                    let mut at = [0; 3];
                    at[axis] = 20 * side;
                    at[(axis + 1) % 3] = 20 * (k & 1);
                    at[(axis + 2) % 3] = 20 * (k >> 1);
                    format!("vertex {} {} {}\n", at[0], at[1], at[2])
                };
                for three in order.chunks(3) {
                    let corners: String = three.iter().map(|k| corner(*k)).collect();
                    stl += &format!("facet normal 0 0 0\nouter loop\n{corners}endloop\nendfacet\n");
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cube.stl");
        std::fs::write(&path, stl + "endsolid cube\n").unwrap();
        let session = Arc::new(Session::new(None));
        ask(&session, "project_open", json!({ "path": path }));
        let scene = ask(&session, "scene", json!({}));
        let copy = scene["placings"][0]["id"].as_u64().unwrap();
        let state = ask(&session, "texture_state", json!({ "copy": copy }));
        let tool = Self {
            copy,
            object: state["object"].as_u64().unwrap(),
            part: state["part"].as_u64().unwrap(),
            session,
        };
        tool.edit(json!({ "op": "add" }));
        tool.edit(json!({ "op": "set", "slot": 0, "says": { "projection_method": 3 } }));
        tool
    }

    fn unwrap(&self) -> Value {
        self.state()["layers"][0]["unwrap"].clone()
    }

    fn laid(&self) -> Laid {
        let args = json!({ "object": self.object, "part": self.part, "slot": 0 });
        let bytes = self.session.call_bytes("texture_unwrap", &args).unwrap();
        let word = |at: usize| <[u8; 4]>::try_from(&bytes[4 * at..4 * at + 4]).unwrap();
        let whole = |at: usize| u32::from_le_bytes(word(at));
        let real = |at: usize| f32::from_le_bytes(word(at));
        let [corners, triangles, pieces, how, long] = [0, 1, 2, 3, 4].map(|k| whole(k) as usize);
        let mut at = 5 + long.div_ceil(4);
        let mut next = |many: usize| {
            at += many;
            at - many
        };
        let (places, _on, centres) = (next(2 * corners), next(3 * corners), next(2 * pieces));
        let (stretch, islands) = (next(pieces), next(4 * pieces));
        let (piece, own) = (next(corners), next(3 * triangles));
        assert_eq!(4 * at, bytes.len());
        fn rows<const N: usize, T>(
            many: usize,
            from: usize,
            read: impl Fn(usize) -> T,
        ) -> Vec<[T; N]> {
            (0..many)
                .map(|row| std::array::from_fn(|k| read(from + N * row + k)))
                .collect()
        }
        Laid {
            word: String::from_utf8(bytes[20..20 + long].to_vec()).unwrap(),
            how: how as u32,
            places: rows(corners, places, real),
            centres: rows(pieces, centres, real),
            stretch: (stretch..stretch + pieces).map(real).collect(),
            islands: rows(pieces, islands, real),
            piece: (piece..piece + corners).map(whole).collect(),
            triangles: rows(triangles, own, whole),
        }
    }
}

#[test]
fn an_unwrapped_layer_is_laid_joined_cut_and_moved_in_the_pane() {
    let tool = Tool::cube();
    let refused = |more: Value| tool.try_with("texture_edit", more).unwrap_err();
    let on = |op: &str, more: Value| {
        let mut args = json!({ "op": op, "slot": 0 });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    };
    assert_eq!(
        refused(on("unwrap", json!({}))),
        "Paint the area on the model, then press Unwrap"
    );
    tool.paint(0);
    let now = tool.unwrap();
    assert_eq!((&now["laid"], &now["angle"]), (&json!(false), &json!(30.0)));
    assert_eq!(
        refused(on("average", json!({}))),
        "Press Unwrap first - there are no islands to work on yet."
    );
    // By itself it is a net already.
    assert_eq!((tool.laid().how, tool.laid().islands.len()), (1, 6));

    assert_eq!(tool.edit(on("unwrap", json!({})))["done"], "Unwrap");
    let laid = tool.laid();
    let now = tool.unwrap();
    assert_eq!((laid.how, &now["current"]), (0, &json!(true)));
    assert_eq!(now["drawn"], json!(laid.word));
    assert_eq!((laid.places.len(), laid.triangles.len()), (24, 12));
    assert_eq!((laid.centres.len(), laid.piece[23]), (6, 5));
    assert!(laid.stretch.iter().all(|by| by.abs() < 1e-3));

    // Moved, all six named; not with one missing.
    let mut islands = now["islands"].clone();
    islands[2] = json!([100.0, 0.0, 30.0, 2.0]);
    tool.edit(on("islands", json!({ "islands": islands })));
    assert_eq!(tool.laid().islands[2], [100.0, 0.0, 30.0, 2.0]);
    refused(on("islands", json!({ "islands": [[0, 0, 0, 1]] })));
    tool.edit(on("average", json!({})));
    let scale = tool.laid().islands[4][3];
    assert!((scale - 7.0 / 6.0).abs() < 1e-5, "{scale}");

    // Joined they go together, until one leaves.
    assert_eq!(
        refused(on("join", json!({ "island": 9 }))),
        "Select an island in the UV editor first."
    );
    tool.edit(on("join", json!({ "island": 2 })));
    let groups = tool.unwrap()["groups"].clone();
    let own = groups.as_array().unwrap();
    assert_eq!(own.iter().filter(|group| **group == own[2]).count(), 2);
    tool.edit(on("unjoin", json!({ "island": 2 })));
    assert_eq!(tool.laid().islands[2], [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(tool.unwrap()["groups"], json!([0, 1, 2, 3, 4, 5]));

    // Cut in two: seven pieces, the others where they were.
    let before = tool.laid();
    tool.edit(on("cut", json!({ "island": 2 })));
    let laid = tool.laid();
    assert_eq!((laid.how, laid.islands.len()), (0, 7));
    assert_eq!(tool.unwrap()["seams"].as_array().unwrap().len(), 13);
    // A piece's middle is only moved, neither turned nor sized.
    let lies = |laid: &Laid, k: usize| {
        let (at, own) = (laid.centres[k], laid.islands[k]);
        [
            at[0] + own[0],
            at[1] + own[1],
            own[2].rem_euclid(360.0),
            own[3],
        ]
    };
    let was = lies(&before, 5);
    let near = |k: usize| (0..4).all(|j| (lies(&laid, k)[j] - was[j]).abs() < 1e-3);
    assert!((0..7).any(near), "{was:?}");

    // A corner drawn aside, and back.
    let to = json!([[0, 5.0, 6.0]]);
    tool.edit(on("corners", json!({ "corners": to })));
    let laid = tool.laid();
    assert_eq!((laid.how, laid.places[0]), (0, [5.0, 6.0]));
    assert_eq!(tool.unwrap()["moved"], json!(true));
    tool.edit(on("clear_moves", json!({})));
    assert_ne!(tool.laid().places[0], [5.0, 6.0]);
    assert_eq!(tool.laid().how, 0);

    // Other seams make other pieces: it is out of date until it is
    // unwrapped again, or the step is taken back.
    tool.edit(on("clear_seams", json!({})));
    assert_eq!(tool.unwrap()["current"], json!(false));
    assert_eq!(tool.laid().how, 2);
    assert!(refused(on("average", json!({}))).starts_with("Out of date"));
    ask(&tool.session, "undo", json!({}));
    assert_eq!(
        (tool.laid().how, &tool.unwrap()["current"]),
        (0, &json!(true))
    );
    tool.edit(on("clear_seams", json!({})));
    tool.edit(on("unwrap", json!({})));
    assert_eq!((tool.laid().how, tool.laid().islands.len()), (0, 6));
    // Each beside the next, not as a net.
    tool.edit(on("connect", json!({ "on": false })));
    tool.edit(on("unwrap", json!({})));
    assert!(
        tool.laid()
            .islands
            .iter()
            .all(|own| *own == [0.0, 0.0, 0.0, 1.0])
    );

    let made = ask_bake(&tool);
    assert!(!made.contains("laid out anew"), "{made}");
}

fn ask_bake(tool: &Tool) -> String {
    let made = tool.try_with("texture_bake", json!({})).unwrap();
    made["note"].as_str().unwrap().to_owned()
}

#[test]
fn seams_are_marked_along_edges_and_the_shortest_way() {
    let tool = Tool::cube();
    tool.paint(0);
    let open = json!({ "kind": "texture", "slot": 0, "part": tool.part, "copy": tool.copy });
    ask(&tool.session, "paint_open", open);
    let scene = ask(&tool.session, "scene", json!({}));
    let matrix = scene["placings"][0]["matrix"].clone();
    let (x, y) = (matrix[12].as_f64().unwrap(), matrix[13].as_f64().unwrap());
    let event = |ray: [f64; 6]| -> Value {
        let args = json!({ "op": "edge", "ray": ray, "matrix": matrix });
        let bytes = tool.session.call_bytes("paint_event", &args).unwrap();
        let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        serde_json::from_slice(&bytes[4..4 + length]).unwrap()
    };
    // From above, near the right edge of the top and its back corner.
    let edge = event([x + 19.5, y + 15.0, 100.0, 0.0, 0.0, -1.0])["edge"].clone();
    for end in edge["ends"].as_array().unwrap() {
        assert_eq!(end[0], json!(x + 20.0), "{edge}");
    }
    assert_eq!(edge["at"][1], json!(y + 20.0));
    assert_eq!(
        event([x + 50.0, y, 100.0, 0.0, 0.0, -1.0])["edge"],
        Value::Null
    );
    ask(&tool.session, "paint_close", json!({}));

    let seams = || tool.unwrap()["seams"].as_array().unwrap().len();
    let mark = json!({ "op": "seam", "slot": 0, "edge": edge["ids"] });
    tool.edit(mark.clone());
    assert_eq!(seams(), 1);
    tool.edit(mark);
    assert_eq!(seams(), 0);
    // From one end of an edge to the other the shortest way is the edge.
    let far = |from: u64, to: u64| json!({ "op": "seam_path", "slot": 0, "from": from, "to": to });
    let from = edge["corner"].as_u64().unwrap();
    let to = edge["ids"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|v| v.as_u64().filter(|v| *v != from));
    tool.edit(far(from, to.unwrap()));
    assert_eq!(seams(), 1);
    assert!(tool.try_with("texture_edit", far(from, 999)).is_err());
}
