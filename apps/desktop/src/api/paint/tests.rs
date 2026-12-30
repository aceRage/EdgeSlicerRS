use std::path::Path;

use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";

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

/// An event's answer: its JSON, and how many triangles its blocks hold.
fn event(session: &Arc<Session>, args: Value) -> (Value, usize) {
    let bytes = session
        .call_bytes("paint_event", &args)
        .unwrap_or_else(|error| panic!("paint_event {args}: {error}"));
    let length = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let answer: Value = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
    let mut at = (4 + length).next_multiple_of(4);
    let mut triangles = 0;
    while at + 12 <= bytes.len() {
        let count = u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap()) as usize;
        at += 12 + count * 48;
        triangles += count;
    }
    assert_eq!(at, bytes.len(), "the blocks fill the answer");
    (answer, triangles)
}

/// The first copy of a project's scene: its id, matrix and box.
fn first_copy(session: &Arc<Session>, project: u64) -> (u64, Value, [[f64; 3]; 2]) {
    let scene = ask(session, "scene", json!({ "project": project }));
    let copy = &scene["placings"][0];
    let corner = |at: usize| -> [f64; 3] {
        std::array::from_fn(|axis| copy["box"][at][axis].as_f64().unwrap())
    };
    (
        copy["id"].as_u64().unwrap(),
        copy["matrix"].clone(),
        [corner(0), corner(1)],
    )
}

#[test]
fn a_stroke_is_painted_kept_undone_and_redone() {
    let session = Arc::new(Session::new(None));
    let project = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    )["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    let opened = ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "seam" }),
    );
    assert!(!opened["parts"].as_array().unwrap().is_empty());
    // The unpainted mesh: as many triangles as the parts have.
    let mesh = session.call_bytes("paint_mesh", &json!({})).unwrap();
    let count = u32::from_le_bytes(mesh[0..4].try_into().unwrap()) as usize;
    let listed: u64 = opened["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["triangles"].as_u64().unwrap())
        .sum();
    assert_eq!(count as u64, listed);
    assert_eq!(mesh.len(), 8 + count * 48);

    // Straight down onto the middle of the copy's top.
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let base = json!({ "project": project, "matrix": matrix, "eye": [middle[0], middle[1], high[2] + 100.0] });
    let with = |more: Value| {
        let mut args = base.clone();
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        args
    };
    let ray = json!([middle[0], middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    let (hover, _) = event(
        &session,
        with(json!({ "op": "hover", "ray": ray, "tool": "circle" })),
    );
    assert!(hover["hit"].is_object(), "{hover}");
    let (painted, triangles) = event(
        &session,
        with(json!({ "op": "paint", "rays": [ray], "state": 1, "tool": "sphere", "radius": 2.0 })),
    );
    assert!(triangles > 0, "{painted}");
    assert_eq!(painted["states"], json!([1]));
    // A drag: a ray a few millimetres on, and the one before.
    let ray2 = json!([middle[0] + 3.0, middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    event(
        &session,
        with(
            json!({ "op": "paint", "rays": [ray2, ray], "state": 1, "tool": "circle", "radius": 1.0 }),
        ),
    );
    let (done, _) = event(
        &session,
        with(json!({ "op": "commit", "name": "Enforce seam" })),
    );
    assert_eq!(done["done"], "Enforce seam");
    let detail = ask(&session, "project", json!({ "project": project }));
    assert_eq!(detail["edit"]["undo"], "Enforce seam");
    assert_eq!(detail["dirty"], true);

    // Nothing more painted: no step.
    let (none, _) = event(
        &session,
        with(json!({ "op": "commit", "name": "Enforce seam" })),
    );
    assert!(none["done"].is_null());

    // Undone, the tool reads the model again: nothing painted.
    ask(&session, "undo", json!({ "project": project }));
    let (back, _) = event(&session, with(json!({ "op": "refresh" })));
    assert_eq!(back["all"], true);
    assert_eq!(back["states"], json!([]));
    ask(&session, "redo", json!({ "project": project }));
    let (again, triangles) = event(&session, with(json!({ "op": "refresh" })));
    assert_eq!(again["states"], json!([1]));
    assert!(triangles > 0);

    // "Erase all painting": one step, "Reset selection".
    let (erased, _) = event(
        &session,
        with(json!({ "op": "erase_all", "name": "Reset selection" })),
    );
    assert_eq!(erased["done"], "Reset selection");
    assert_eq!(erased["states"], json!([]));
    ask(&session, "paint_close", json!({}));
    assert!(
        session
            .call_bytes("paint_event", &with(json!({ "op": "refresh" })))
            .is_err()
    );
}

#[test]
fn supports_painted_go_into_the_model() {
    let session = Arc::new(Session::new(None));
    let project = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    )["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "supports" }),
    );
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let args = |op: Value| {
        let mut args = json!({ "project": project, "matrix": matrix, "eye": [middle[0], middle[1], high[2] + 100.0] });
        args.as_object_mut()
            .unwrap()
            .extend(op.as_object().unwrap().clone());
        args
    };
    let ray = json!([middle[0], middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    // A smart fill of the face under the pointer, marked as the pointer
    // hovers and painted as the button goes down.
    let (marked, _) = event(
        &session,
        args(json!({ "op": "hover", "ray": ray, "tool": "fill", "angle": 30.0 })),
    );
    assert_eq!(marked["marked"], true);
    event(
        &session,
        args(json!({ "op": "paint", "rays": [ray], "state": 2, "tool": "fill", "angle": 30.0 })),
    );
    let (done, _) = event(
        &session,
        args(json!({ "op": "commit", "name": "Block supports" })),
    );
    assert_eq!(done["done"], "Block supports");
    // Fin spots over it are kept as what they are, and read back.
    event(
        &session,
        args(json!({ "op": "paint", "rays": [ray], "state": 4, "tool": "fill", "angle": 30.0 })),
    );
    let (done, _) = event(
        &session,
        args(json!({ "op": "commit", "name": "Paint fin spots" })),
    );
    assert_eq!(done["done"], "Paint fin spots");
    let painted = |session: &Session| -> Vec<String> {
        let state = lock(&session.state);
        let file = state.projects[0].file.as_ref().unwrap();
        (file.model.objects().iter())
            .flat_map(|object| object.shape().parts().to_vec())
            .flat_map(|part| part.paint_codes(PaintKind::Supports))
            .map(|(_, code)| code)
            .collect()
    };
    let marks = painted(&session);
    assert!(
        !marks.is_empty() && marks.iter().all(|code| code == "1C"),
        "{marks:?}"
    );
    // So are stabilizer points and anchor points, the other marks.
    for (state, name, code) in [
        (3, "Paint stabilizer points", "0C"),
        (5, "Paint anchor points", "2C"),
    ] {
        event(
            &session,
            args(
                json!({ "op": "paint", "rays": [ray], "state": state, "tool": "fill", "angle": 30.0 }),
            ),
        );
        let (done, _) = event(&session, args(json!({ "op": "commit", "name": name })));
        assert_eq!(done["done"], name);
        let painted = painted(&session);
        assert!(
            !painted.is_empty() && painted.iter().all(|kept| kept == code),
            "{painted:?}"
        );
    }
    // A state the tool does not paint is refused.
    assert!(
        session
            .call_bytes(
                "paint_event",
                &args(json!({ "op": "paint", "rays": [ray], "state": 9 }))
            )
            .is_err()
    );
}

#[test]
fn colours_by_height_triangle_and_gap_fill() {
    let session = Arc::new(Session::new(None));
    let project = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    )["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "color", "filaments": 3 }),
    );
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let args = |op: Value| {
        let mut args = json!({ "project": project, "matrix": matrix, "eye": [middle[0], middle[1], high[2] + 100.0] });
        args.as_object_mut()
            .unwrap()
            .extend(op.as_object().unwrap().clone());
        args
    };
    let down = json!([middle[0], middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    // A band of heights up from where the pointer is on the side, on
    // every part.
    let side = json!([
        middle[0],
        low[1] - 50.0,
        (low[2] + high[2]) / 2.0,
        0.0,
        1.0,
        0.0
    ]);
    let (band, _) = event(
        &session,
        args(json!({ "op": "hover", "ray": side, "tool": "height", "height": 1.0 })),
    );
    assert!(!band["band"].as_array().unwrap().is_empty(), "{band}");
    let (painted, _) = event(
        &session,
        args(json!({ "op": "paint", "rays": [side], "state": 2, "tool": "height", "height": 1.0 })),
    );
    assert_eq!(painted["states"], json!([2]));
    event(
        &session,
        args(json!({ "op": "commit", "name": "Painted using: Filament 2", "tool": "height" })),
    );
    // "Triangle": the piece under the pointer, painted with the step.
    event(
        &session,
        args(json!({ "op": "hover", "ray": down, "tool": "triangle" })),
    );
    let (marked, _) = event(
        &session,
        args(json!({ "op": "paint", "rays": [down], "state": 3, "tool": "triangle" })),
    );
    assert_eq!(marked["marked"], true);
    let (done, _) = event(
        &session,
        args(
            json!({ "op": "commit", "name": "Painted using: Filament 3", "tool": "triangle", "state": 3 }),
        ),
    );
    assert_eq!(done["states"], json!([2, 3]), "{done}");
    // "Remap": what is painted in 3 goes to 1 as one step, and is undone.
    assert_eq!(done["filaments"][0], 1);
    let map = json!({ "op": "remap", "map": [[2, 3], [3, 1]] });
    let (moved, _) = event(&session, args(map));
    assert_eq!(moved["done"], "Remap filament assignments");
    assert_eq!(moved["states"], json!([1, 3]), "{moved}");
    assert_eq!(moved["filaments"], done["filaments"]);
    assert_eq!(moved["all"], true);
    ask(&session, "undo", json!({}));
    let (back, _) = event(&session, args(json!({ "op": "refresh" })));
    assert_eq!(back["states"], json!([2, 3]));
    let (same, _) = event(&session, args(json!({ "op": "remap", "map": [[2, 2]] })));
    assert_eq!(same["done"], Value::Null);
    let beyond = args(json!({ "op": "remap", "map": [[2, 4]] }));
    assert!(session.call_bytes("paint_event", &beyond).is_err());
    // "Gap fill": the preview sends every block; "Perform" is one step.
    let (preview, _) = event(&session, args(json!({ "op": "gap", "area": 5.0 })));
    assert_eq!(preview["all"], true);
    let (filled, _) = event(
        &session,
        args(json!({ "op": "gap_fill", "area": 5.0, "name": "Gap fill" })),
    );
    assert!(filled["done"].is_null() || filled["done"] == "Gap fill");
    // A state above the filaments is refused.
    assert!(
        session
            .call_bytes(
                "paint_event",
                &args(json!({ "op": "paint", "rays": [down], "state": 4 }))
            )
            .is_err()
    );
}

/// Rounded to a tenth of a degree.
fn tenth(value: &Value) -> f64 {
    (value.as_f64().unwrap() * 10.0).round() / 10.0
}

#[test]
fn the_thresholds_say_what_automatic_supports_hold_up() {
    let session = Arc::new(Session::new(None));
    let opened = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    );
    let project = opened["id"].as_u64().unwrap();
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].as_u64().unwrap();
    let set = |key: &str, value: &str| {
        ask(
            &session,
            "scene_edit",
            json!({ "project": project, "op": "item_set", "object": object, "key": key, "value": value }),
        );
    };
    for (key, value) in [
        ("outer_wall_line_width", "0.45"),
        ("layer_height", "0.2"),
        ("support_type", "normal(auto)"),
        ("enable_support", "1"),
    ] {
        set(key, value);
    }
    let rule = |more: Value| {
        let mut args = json!({ "project": project, "object": object });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ask(&session, "overhang_rule", args)
    };
    // The angle counts a degree more; half a wall of 0.45 mm at 0.2 mm is
    // 41.6 degrees; the sliver filter caps what is steeper at 65.8
    // (SupportOverhangHighlight.hpp).
    let of = |angle: u32, overlap: u32| rule(json!({ "angle": angle, "overlap": overlap }));
    assert_eq!(tenth(&of(30, 50)["effective"]), 31.0);
    assert_eq!(of(30, 50)["by_overlap"], false);
    assert_eq!(tenth(&of(0, 50)["effective"]), 41.6);
    assert_eq!(of(0, 50)["by_overlap"], true);
    assert_eq!(tenth(&of(80, 50)["effective"]), 65.8);
    assert_eq!(tenth(&of(0, 100)["effective"]), 65.8);
    assert!(
        of(80, 50)["rule"]
            .as_str()
            .unwrap()
            .contains("Normal supports skip overhangs narrower than 0.09 mm")
    );
    assert_eq!(
        of(30, 50)["source"],
        "Preview values, not saved to the settings"
    );
    // Left out, they are the settings in force, the object's own first.
    set("support_threshold_angle", "0");
    let mirrored = rule(json!({}));
    assert_eq!(mirrored["angle"], 0.0);
    assert_eq!(
        mirrored["source"],
        "Angle from this object's settings, overlap from the process"
    );
    // An overlap in mm is a share of the wall.
    set("support_threshold_overlap", "0.09");
    let mirrored = rule(json!({}));
    assert_eq!(tenth(&mirrored["overlap"]), 20.0);
    assert_eq!(mirrored["source"], "From this object's settings");
    // Trees do not know the overlap.
    set("support_type", "tree(manual)");
    let tree = rule(json!({}));
    assert_eq!(tenth(&tree["effective"]), 30.0);
    assert_eq!(tree["by_overlap"], false);
    // "Show Overhang" asks for every object at once, each by its own.
    let angles = ask(&session, "overhang_angles", json!({ "project": project }));
    let angles = angles["objects"].as_array().unwrap();
    let object = angles.iter().find(|one| one["object"] == object).unwrap();
    assert_eq!(tenth(&object["angle"]), 30.0);
    assert!(
        tree["rule"]
            .as_str()
            .unwrap()
            .contains("The support type is manual")
    );
}

/// The seams of the first copy's outer walls, sliced as it stands, with
/// the setup named; what is painted counts.
fn planned(session: &Arc<Session>, project: u64, setup: edge_engine::Seam) -> Vec<[f32; 3]> {
    let model = {
        let state = lock(&session.state);
        let at = state
            .target(&json!({ "project": project }))
            .expect("the project");
        state.projects[at].file.as_ref().unwrap().model.clone()
    };
    let plate = model.plates()[0].id();
    let loaded = model.place(Some(plate)).unwrap();
    let job = edge_engine::prepare(loaded, &Default::default(), &Default::default()).unwrap();
    let sliced = edge_engine::slice(job, &edge_engine::Unwatched).unwrap();
    (sliced.planned_seams(0, setup, false, true).unwrap())
        .iter()
        .flat_map(|layer| layer.iter().filter(|seam| !seam.is_hole))
        .map(|seam| seam.position)
        .collect()
}

#[test]
fn the_seams_of_a_position_are_painted_and_followed_by_the_slice() {
    let session = Arc::new(Session::new(None));
    let project = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    )["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, _) = first_copy(&session, project);
    let args = |replace: bool| {
        json!({ "project": project, "copy": copy, "mode": "right", "part_joints": false,
            "width": null, "replace": replace })
    };
    // Not without the tool open.
    let refused = session.call("seam_auto", &args(true)).unwrap_err();
    assert_eq!(refused, "the seam painting tool is not open on this object");
    let opened = ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "seam" }),
    );
    assert!(opened["auto"]["line_width"].as_f64().unwrap() > 0.2);

    let right = planned(&session, project, edge_engine::Seam::Right);
    let left = planned(&session, project, edge_engine::Seam::Left);
    let middle =
        |seams: &[[f32; 3]]| seams.iter().map(|at| at[0]).sum::<f32>() / seams.len() as f32;
    assert!(middle(&right) > middle(&left) + 1.0, "they differ");

    let answer = ask(&session, "seam_auto", args(true));
    assert_eq!(answer["from_plate"], false);
    assert_eq!(answer["seams"].as_u64().unwrap() as usize, right.len());
    assert_eq!(
        answer["said"],
        format!(
            "Auto-paint seam painted {} seams (from a background slice of the walls).",
            right.len()
        )
    );
    assert_eq!(answer["project"]["edit"]["undo"], "Auto-paint seam");
    // It is seam enforcers that are painted, and no more.
    let (shown, _) = event(
        &session,
        json!({ "project": project, "op": "refresh", "matrix": matrix }),
    );
    let states: Vec<u64> = (shown["states"].as_array().unwrap().iter())
        .filter_map(Value::as_u64)
        .filter(|state| *state != 0)
        .collect();
    assert_eq!(states, [1]);
    // The paint holds the seam on the right though the setup is the left.
    let held = planned(&session, project, edge_engine::Seam::Left);
    assert_eq!(held.len(), right.len());
    let near = (held.iter())
        .filter(|at| {
            (right.iter()).any(|to| {
                (at[2] - to[2]).abs() < 1e-3 && (at[0] - to[0]).hypot(at[1] - to[1]) < 1.0
            })
        })
        .count();
    assert!(
        near * 100 >= right.len() * 95,
        "{near} of {} seams are held where they were painted",
        right.len()
    );

    // A plate that is sliced as it stands gives its own walls, and the same
    // seams.
    ask(&session, "slice", json!({ "project": project }));
    let started = Instant::now();
    loop {
        let status = ask(&session, "status", json!({ "project": project }));
        match status["state"].as_str() {
            Some("done") => break,
            Some("slicing") => assert!(started.elapsed().as_secs() < 240, "it goes on"),
            other => panic!("{other:?}: {status}"),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let again = ask(&session, "seam_auto", args(true));
    assert_eq!(again["seams"], answer["seams"]);
    assert!(
        again["said"]
            .as_str()
            .unwrap()
            .contains("from the sliced plate")
    );
}

/// "Spread" (GLGizmoPainterBase.cpp `spread_press`, `spread_tick`): it
/// grows while it is held, is one step of the history when let go, and Esc
/// brings the paint back as it was.
#[test]
fn a_spread_grows_while_it_is_held_and_is_one_step() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "color", "filaments": 3 }),
    );
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let send = |mut op: Value| {
        op["project"] = json!(project);
        op["matrix"] = matrix.clone();
        event(&session, op)
    };
    let down = |x: f64| json!([x, middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    let press = |radius: f64, state: u8, keep: bool| json!({ "op": "spread", "ray": down(middle[0]), "state": state, "angle": 30.0, "radius": radius, "keep": keep });
    // Beside the object nothing starts.
    let (missed, _) =
        send(json!({ "op": "spread", "ray": down(high[0] + 50.0), "state": 2, "radius": 1.0 }));
    assert_eq!(missed["spread"], Value::Null);
    let (none, _) = send(json!({ "op": "spread_grow", "radius": 5.0 }));
    assert_eq!(none["spread"], Value::Null);
    // Held: more of the object is painted at each step.
    let (started, first) = send(press(0.5, 2, false));
    assert_eq!(started["spread"], json!({ "radius": 0.5, "done": false }));
    assert_eq!(started["states"], json!([2]));
    assert!(first > 0);
    let (grown, _) = send(json!({ "op": "spread_grow", "radius": 1.5 }));
    assert_eq!(grown["spread"]["radius"], 1.5);
    // Esc: nothing painted, nothing to undo.
    let (back, _) = send(json!({ "op": "spread_cancel" }));
    assert_eq!(back["states"], json!([]));
    let (nothing, _) = send(json!({ "op": "commit", "name": "x" }));
    assert_eq!(nothing["done"], Value::Null);
    // Held until there is nothing left, then let go.
    send(press(0.5, 2, false));
    let (all, _) = send(json!({ "op": "spread_grow", "radius": 1000.0 }));
    assert_eq!(all["spread"]["done"], true);
    let reached = all["spread"]["radius"].as_f64().unwrap();
    assert!(reached > 1.0 && reached < 1000.0, "{reached}");
    let (kept, _) = send(json!({ "op": "commit", "name": "Painted using: Filament 2" }));
    assert_eq!(kept["done"], "Painted using: Filament 2");
    // Let go, it no longer grows; other paint kept stops the next one.
    let (over, _) = send(json!({ "op": "spread_grow", "radius": 2000.0 }));
    assert_eq!(over["spread"], Value::Null);
    let (kept, _) = send(press(1000.0, 3, true));
    assert_eq!(kept["spread"]["done"], true);
    assert_eq!(kept["states"], json!([2]));
    let (over, _) = send(press(1.0, 3, false));
    assert_eq!(over["states"], json!([2, 3]));
}

/// How many triangles an answer has of what is being sprayed, and of the
/// paint.
fn drawn(bytes: &[u8]) -> (usize, usize) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut at = (4 + word(0) as usize).next_multiple_of(4);
    let (mut over, mut paint) = (0, 0);
    while at + 12 <= bytes.len() {
        let count = word(at + 8) as usize;
        if word(at) & spray::OVERLAY != 0 {
            over += count;
        } else {
            paint += count;
        }
        at += 12 + count * 48;
    }
    (over, paint)
}

/// The Airbrush: held it builds up over the object, let go it is baked as
/// one step, field and paint; other tools' paint on it stays until it is
/// reset; Esc drops a stroke; "Erase all painting" takes the field too.
#[test]
fn a_spray_is_baked_when_let_go_and_kept_with_its_paint() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    let opening = json!({ "project": project, "copy": copy, "kind": "color", "filaments": 3 });
    let opened = ask(&session, "paint_open", opening);
    assert_eq!(opened["airbrush"]["state"]["settings"], Value::Null);
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let send = |mut op: Value| {
        op["project"] = json!(project);
        op["matrix"] = matrix.clone();
        op["eye"] = json!([middle[0], middle[1], high[2] + 100.0]);
        let bytes = session.call_bytes("paint_event", &op).unwrap();
        let length = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        let answer: Value = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
        (answer, drawn(&bytes))
    };
    let undo = || ask(&session, "undo", json!({ "project": project }));
    let down = |x: f64| json!([x, middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    let brush = |grain: f64, seed: u32| json!({ "radius": 3.0, "hardness": 0.3, "flow": 0.3, "grain": grain, "mix": true, "seed": seed, "nozzle": 0.0 });
    let press = |x: f64, state: u8| json!({ "op": "spray", "ray": down(x), "state": state, "t": 0.0, "brush": brush(0.6, 0) });

    // Beside the object nothing starts.
    let (missed, none) = send(press(high[0] + 50.0, 2));
    assert_eq!((&missed["spray"], none), (&Value::Null, (0, 0)));
    // Held, it is drawn over the object, and the paint is not touched.
    let (held, (over, paint)) = send(press(middle[0], 2));
    assert_eq!(held["spray"]["slots"], json!([2]));
    assert!(over > 100 && paint == 0, "{over} {paint}");
    let (_, (more, _)) = send(json!({ "op": "spray_hold", "t": 0.5 }));
    assert!(more >= over);
    let (_, (moved, _)) =
        send(json!({ "op": "spray_move", "ray": down(middle[0] + 1.0), "t": 0.6 }));
    assert!(moved > 0);
    // Esc: nothing of it is left.
    let (dropped, _) = send(json!({ "op": "spray_cancel" }));
    assert_eq!(
        (&dropped["sprays"], &dropped["states"]),
        (&json!(false), &json!([]))
    );
    let (nothing, _) = send(json!({ "op": "spray_end" }));
    assert_eq!(nothing["done"], Value::Null);

    // Let go: specks of the filament, one step, and nothing over it.
    let stroke = |x: f64, state: u8| {
        send(press(x, state));
        send(json!({ "op": "spray_hold", "t": 1.0 }));
        send(json!({ "op": "spray_end" })).0
    };
    let baked = stroke(middle[0], 2);
    assert_eq!(
        (&baked["done"], &baked["sprays"]),
        (&json!("Airbrush"), &json!(false))
    );
    assert_eq!(baked["states"], json!([2]));
    let grain = &baked["airbrush"]["settings"]["grain"];
    assert_eq!(
        (grain, &baked["airbrush"]["touched"]),
        (&json!(0.6), &json!(false))
    );
    // It costs changes: the object is another filament.
    let cost = json!({ "project": project, "copy": copy, "matrix": matrix });
    let cost = ask(&session, "spray_cost", cost);
    assert!(cost["changes"].as_u64().unwrap() >= 1, "{cost}");
    assert!(cost["grams"].as_f64().unwrap() > 0.0 && cost["seconds"].as_f64().unwrap() > 0.0);

    // Another tool paints on it: kept by the next bake, gone by the reset.
    send(
        json!({ "op": "paint", "rays": [down(middle[0])], "state": 3, "tool": "circle", "radius": 1.0 }),
    );
    let (painted, _) = send(json!({ "op": "commit", "name": "Painted using: Filament 3" }));
    assert_eq!(painted["airbrush"]["touched"], true);
    let (anew, _) = send(json!({ "op": "spray_settings", "brush": brush(0.8, 7) }));
    assert_eq!(
        (&anew["done"], &anew["states"]),
        (&json!("Airbrush"), &json!([2, 3]))
    );
    assert_eq!(anew["airbrush"]["settings"]["seed"], 7);
    let (reset, _) = send(json!({ "op": "spray_reset" }));
    assert_eq!(
        (&reset["states"], &reset["airbrush"]["touched"]),
        (&json!([2]), &json!(false))
    );

    // Undone and all erased, the field follows.
    undo();
    let (back, _) = send(json!({ "op": "refresh" }));
    assert_eq!(back["states"], json!([2, 3]));
    let (bare, _) = send(json!({ "op": "erase_all", "name": "Reset selection" }));
    assert_eq!(
        (&bare["states"], &bare["airbrush"]["settings"]),
        (&json!([]), &Value::Null)
    );
    undo();
    let (back, _) = send(json!({ "op": "refresh" }));
    assert_eq!(back["airbrush"]["settings"]["seed"], 7);
}

/// What was sprayed stays on both halves of a cut and on a repaired part,
/// one step each: undone it is what it was, redone what was made.
#[test]
fn a_spray_goes_with_a_cut_and_a_repair_undone_and_redone() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    let opening = json!({ "project": project, "copy": copy, "kind": "color", "filaments": 3 });
    ask(&session, "paint_open", opening);
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    for op in [
        json!({ "op": "spray", "ray": [middle[0], middle[1], high[2] + 50.0, 0.0, 0.0, -1.0],
            "state": 2, "t": 0.0, "brush": { "radius": 3.0, "hardness": 0.3, "flow": 0.3,
            "grain": 0.6, "mix": true, "seed": 0, "nozzle": 0.0 } }),
        json!({ "op": "spray_hold", "t": 1.0 }),
        json!({ "op": "spray_end" }),
    ] {
        let mut op = op;
        op["project"] = json!(project);
        op["matrix"] = matrix.clone();
        op["eye"] = json!([middle[0], middle[1], high[2] + 100.0]);
        event(&session, op);
    }
    ask(&session, "paint_close", json!({ "project": project }));
    // The field and colour of each part that was sprayed.
    let held = || -> Vec<_> {
        let state = lock(&session.state);
        let at = state.index_of(project as u32).unwrap();
        let file = state.projects[at].file.clone().unwrap();
        (file.model.objects().iter())
            .flat_map(|object| object.shape().parts())
            .filter_map(|part| {
                let codes = part.paint_codes(edge_engine::PaintKind::Color);
                Some((part.airbrush()?.clone(), codes))
            })
            .collect()
    };
    let sprayed = |held: &[(_, Vec<_>)]| (held.iter()).all(|(_, codes)| !codes.is_empty());
    let whole = held();
    assert!(whole.len() == 1 && sprayed(&whole));
    let round = || {
        let made = held();
        ask(&session, "undo", json!({ "project": project }));
        assert!(held() == whole);
        ask(&session, "redo", json!({ "project": project }));
        assert!(held() == made);
        ask(&session, "undo", json!({ "project": project }));
        made
    };
    // Cut upright through the middle of what was sprayed.
    let mut plane = matrix.clone();
    for (at, value) in [0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]
        .into_iter()
        .chain([middle[0], middle[1], (low[2] + high[2]) / 2.0, 1.0])
        .enumerate()
    {
        plane[at] = json!(value);
    }
    ask(
        &session,
        "scene_edit",
        json!({ "project": project, "op": "cut", "copy": copy, "plane": plane }),
    );
    let halves = round();
    assert!(halves.len() == 2 && sprayed(&halves));
    let object = ask(&session, "scene", json!({ "project": project }))["objects"][0]["id"].clone();
    let done = ask(
        &session,
        "mesh_repair",
        json!({ "project": project, "object": object }),
    );
    let note = done["note"].as_str().unwrap();
    assert!(note.starts_with("Repaired "), "{note}");
    let repaired = round();
    assert!(repaired.len() == 1 && sprayed(&repaired));
}

/// "Gradient" and "Pattern": what letting go would lay is shown and goes
/// with the button; let go it is baked as one step, and "Re-apply last"
/// lays it again. A click is no direction, and says so.
#[test]
fn a_gradient_is_shown_while_dragged_and_baked_when_let_go() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    let opening = json!({ "project": project, "copy": copy, "kind": "color", "filaments": 3 });
    ask(&session, "paint_open", opening);
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let send = |mut op: Value| {
        op["project"] = json!(project);
        op["matrix"] = matrix.clone();
        op["eye"] = json!([middle[0], middle[1], high[2] + 100.0]);
        let bytes = session.call_bytes("paint_event", &op).unwrap();
        let length = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        let answer: Value = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
        (answer, drawn(&bytes))
    };
    let down = |x: f64| json!([x, middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    let brush = json!({ "radius": 1.5, "hardness": 0.5, "flow": 0.3, "grain": 0.6, "mix": true, "seed": 0, "nozzle": 0.0 });
    let press = |x: f64, recipe: &str| json!({ "op": "spray_fill", "ray": down(x), "recipe": recipe, "brush": brush });
    let to = |x: f64| json!({ "op": "spray_fill_move", "ray": down(x) });
    let end = json!({ "op": "spray_fill_end" });
    let near = [middle[0] - 1.0, middle[0] + 1.0];

    // The triangles drawn, and those of its parts' own meshes.
    let counts = || {
        let scene = ask(&session, "scene", json!({ "project": project }));
        let object = &scene["objects"][0];
        let parts = object["part_list"].as_array().unwrap();
        let own = parts.iter().map(|part| part["faces"].as_u64().unwrap());
        [object["triangles"].as_u64().unwrap(), own.sum::<u64>()]
    };
    let bare = counts();
    assert_eq!(bare[0], bare[1]);

    let linear = "kind=linear;stops=2@0,3@1";
    let (missed, none) = send(press(high[0] + 50.0, linear));
    assert_eq!((&missed["fill"], none), (&Value::Null, (0, 0)));
    // A click: nothing to show, and why nothing was laid.
    let (held, none) = send(press(near[0], linear));
    assert_eq!((held["fill"].is_object(), none), (true, (0, 0)));
    let (click, _) = send(end.clone());
    assert_eq!(
        (&click["done"], &click["sprays"], &click["unfilled"]),
        (
            &Value::Null,
            &json!(false),
            &json!("drag across the part to set the gradient's direction")
        )
    );
    // Dragged over the whole part it is shown over it all, and the paint is
    // not touched before the button is let go.
    send(press(near[0], linear));
    let (moved, (over, paint)) = send(to(near[1]));
    assert!(over > 100 && paint == 0, "{over} {paint}");
    assert_eq!(moved["states"], json!([]));
    // Off the part it ends where it did.
    assert_eq!(send(to(high[0] + 50.0)).0["fill"], Value::Null);
    let (laid, _) = send(end.clone());
    assert_eq!(
        (&laid["done"], &laid["sprays"], &laid["unfilled"]),
        (&json!("Airbrush"), &json!(false), &Value::Null)
    );
    assert_eq!(laid["states"], json!([2, 3]));
    assert_eq!(laid["airbrush"]["filled"], true);
    // Paint cuts what is drawn into more, not the mesh.
    let painted = counts();
    assert!(painted[0] > bare[0] && painted[1] == bare[1]);
    // The same again changes nothing.
    let (again, _) = send(json!({ "op": "spray_fill_again" }));
    assert_eq!(
        (&again["done"], &again["unfilled"]),
        (&Value::Null, &Value::Null)
    );

    // A pattern under the brush is laid as it goes; Esc takes it back.
    let camo = "kind=camo;stops=1@0,1@1;scale=2;area=brush;radius=4;hardness=0.5;facing=0,0,0";
    for keep in [false, true] {
        let (_, (first, _)) = send(press(near[0], camo));
        let (_, (more, _)) = send(to(near[1]));
        assert!(first > 0 && more > 0);
        let (gone, _) = send(json!({ "op": if keep { "spray_fill_end" } else { "spray_cancel" } }));
        assert_eq!(gone["sprays"], false);
        assert_eq!(
            gone["states"],
            if keep {
                json!([1, 2, 3])
            } else {
                json!([2, 3])
            }
        );
    }
    ask(&session, "undo", json!({ "project": project }));
    let (back, _) = send(json!({ "op": "refresh" }));
    assert_eq!(
        (&back["states"], &back["airbrush"]["filled"]),
        (&json!([2, 3]), &json!(true))
    );
    // Of a filament this tool does not paint there is no gradient.
    let mut unknown = press(near[0], "kind=linear;stops=2@0,9@1");
    unknown["project"] = json!(project);
    unknown["matrix"] = matrix.clone();
    assert!(session.call_bytes("paint_event", &unknown).is_err());
}

#[test]
fn a_painted_colour_is_split_off_as_a_part() {
    let session = Arc::new(Session::new(None));
    let project = ask(
        &session,
        "project_open",
        json!({ "path": reference(SMALL) }),
    )["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [low, high]) = first_copy(&session, project);
    let first = |session: &Arc<Session>| {
        let scene = ask(session, "scene", json!({ "project": project }));
        let object = scene["placings"][0]["object"].as_u64().unwrap() as usize;
        scene["objects"][object].clone()
    };
    let before = first(&session);
    let split = json!({
        "project": project, "op": "split_by_colour", "object": before["id"], "depth": 1.0,
    });
    let error = session.call("scene_edit", &split).unwrap_err();
    assert!(error.contains("no painted colours"), "{error}");

    ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "color" }),
    );
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let ray = json!([middle[0], middle[1], high[2] + 50.0, 0.0, 0.0, -1.0]);
    let with = |more: Value| {
        let mut args = json!({ "project": project, "matrix": matrix, "eye": [middle[0], middle[1], high[2] + 100.0] });
        (args.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        args
    };
    let stroke =
        json!({ "op": "paint", "rays": [ray], "state": 1, "tool": "sphere", "radius": 2.0 });
    event(&session, with(stroke));
    event(
        &session,
        with(json!({ "op": "commit", "name": "Paint-on" })),
    );
    ask(&session, "paint_close", json!({}));

    let painted = first(&session);
    let marks = |object: &Value| -> Vec<bool> {
        (object["part_list"].as_array().unwrap().iter())
            .map(|part| part["painted"].as_bool().unwrap())
            .collect()
    };
    assert_eq!(marks(&painted).iter().filter(|mark| **mark).count(), 1);
    ask(&session, "scene_edit", split);
    let after = first(&session);
    assert_eq!(marks(&after).len(), marks(&painted).len() + 1);
    assert!(!marks(&after).contains(&true));
    let made: Vec<&Value> = (after["part_list"].as_array().unwrap().iter())
        .filter(|part| {
            part["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(" F1"))
        })
        .collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["own"], 1);
    let detail = ask(&session, "project", json!({ "project": project }));
    assert_eq!(detail["edit"]["undo"], "Split by painted colour");
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(marks(&first(&session)), marks(&painted));
}

/// `overhang_layers`' answer: its JSON, and how many triangles of each mark
/// follow it.
fn layered(session: &Arc<Session>, args: Value) -> (Value, [usize; 2]) {
    let bytes = session
        .call_bytes("overhang_layers", &args)
        .unwrap_or_else(|error| panic!("overhang_layers {args}: {error}"));
    let length = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let answer: Value = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
    let marks = marks(&bytes[(4 + length).next_multiple_of(4)..]);
    let count = answer["count"].as_u64().unwrap_or(0) as usize;
    assert_eq!(marks[0] + marks[1], count);
    (answer, marks)
}

/// How many triangles are marked 1, and 2.
fn marks(triangles: &[u8]) -> [usize; 2] {
    assert_eq!(triangles.len() % 48, 0);
    [1, 2].map(|mark| {
        (triangles.chunks(48))
            .filter(|triangle| triangle[15] == mark)
            .count()
    })
}

/// "By layer (before slicing)": what automatic supports hold up, though the
/// object has them off, is found on its faces and layers, kept while nothing
/// changes, painted as one step, and is what blockers leave after that.
#[test]
fn what_supports_would_hold_up_is_shown_by_layer_and_painted() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, matrix, [_, high]) = first_copy(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].as_u64().unwrap();
    let set = |key: &str, value: &str| {
        ask(
            &session,
            "scene_edit",
            json!({ "project": project, "op": "item_set", "object": object, "key": key, "value": value }),
        );
    };
    set("support_type", "normal(manual)");
    set("enable_support", "0");
    let args = |have: Value| json!({ "project": project, "copy": copy, "have": have });
    // Not without the tool open.
    let refused = session
        .call_bytes("overhang_layers", &args(Value::Null))
        .unwrap_err();
    assert_eq!(
        refused,
        "the support painting tool is not open on this object"
    );
    let opened = ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "supports" }),
    );
    let (first, [held, _]) = layered(&session, args(Value::Null));
    assert!(held > 0, "{first}");
    assert_eq!(first["tree"], false);
    let tops: Vec<f64> = (first["tops"].as_array().unwrap().iter())
        .filter_map(Value::as_f64)
        .collect();
    assert!((tops.last().unwrap() - high[2]).abs() < 0.3, "{tops:?}");
    let over = first["over"].as_u64().unwrap() as usize;
    assert!(over > 0 && over < tops.len(), "{first}");
    assert!(
        (first["said"].as_str().unwrap())
            .starts_with(&format!("{over} of {} layers overhang (", tops.len()))
    );
    // Kept while nothing changed: the page has it, or is given it again.
    let (same, _) = layered(&session, args(first["number"].clone()));
    assert_eq!(same, json!({ "same": true }));
    let (again, _) = layered(&session, args(Value::Null));
    assert_eq!(again["number"], first["number"]);
    // Layer by layer: as many as it says have something on them.
    let cut = |number: &Value, layer: usize| {
        let args = json!({ "number": number, "layer": layer });
        session.call_bytes("overhang_layer_cut", &args)
    };
    let filled = (1..=tops.len())
        .filter(|layer| {
            let bytes = cut(&first["number"], *layer).unwrap();
            let count = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
            assert_eq!(marks(&bytes[4..]).iter().sum::<usize>(), count);
            count > 0
        })
        .count();
    assert_eq!(filled, over);
    assert!(cut(&first["number"], 0).is_err());
    assert!(cut(&first["number"], tops.len() + 1).is_err());
    // A steeper threshold set in the tool finds no less.
    let mut steep = args(Value::Null);
    steep["angle"] = json!(60);
    steep["overlap"] = json!(50);
    let (more, _) = layered(&session, steep);
    assert_ne!(more["number"], first["number"]);
    assert!(more["over"].as_u64().unwrap() >= over as u64);

    // "Block highlighted" is one step, and then nothing is held up there.
    let (first, _) = layered(&session, args(Value::Null));
    let highlighted = |state: u8, name: &str| {
        let args = json!({ "project": project, "matrix": matrix, "op": "highlighted", "state": state, "name": name });
        event(&session, args)
    };
    let (done, painted) = highlighted(2, "Block highlighted supports");
    let all: u64 = (opened["parts"].as_array().unwrap().iter())
        .filter_map(|part| part["triangles"].as_u64())
        .sum();
    assert!(painted > 0 && (painted as u64) < all, "{painted} of {all}");
    assert_eq!(done["done"], "Block highlighted supports");
    assert_eq!(done["states"], json!([2]));
    assert_eq!(
        done["edited"]["project"]["edit"]["undo"],
        "Block highlighted supports"
    );
    let (blocked, [still, loose]) = layered(&session, args(first["number"].clone()));
    assert_ne!(blocked["number"], first["number"]);
    assert!(loose > 0 && still < held, "{still} of {held}, {loose}");
    // Another tool on the object has none of it.
    ask(&session, "paint_close", json!({}));
    assert!(cut(&blocked["number"], 1).is_err());
}

/// A preview asked for anew calls the one on its way off.
#[test]
fn a_preview_by_layer_gives_way_to_the_next() {
    let session = Arc::new(Session::new(None));
    let opened = json!({ "path": reference(SMALL) });
    let project = ask(&session, "project_open", opened)["id"]
        .as_u64()
        .unwrap();
    let (copy, ..) = first_copy(&session, project);
    ask(
        &session,
        "paint_open",
        json!({ "project": project, "copy": copy, "kind": "supports" }),
    );
    let work = Arc::new(super::Work {
        progress: Default::default(),
        cancel: std::sync::atomic::AtomicBool::new(false),
        memory: super::super::memory::Guard::default(),
    });
    session.paint.layers.on_its_way(work.clone());
    layered(&session, json!({ "project": project, "copy": copy }));
    assert!(work.cancel.load(std::sync::atomic::Ordering::Relaxed));
}
