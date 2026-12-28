//! Each plate's own prime tower in Prepare.

use super::*;

/// A block of 20 mm, 3.25 mm high, its right half in filament 2, on the
/// first plate of a project for the U1: the project and the copy.
fn two_colours(session: &Arc<Session>, dir: &Path) -> (u64, Value) {
    let halves = [
        ([0.0; 3], [10.0, 20.0, 3.25]),
        ([10.0, 0.0, 0.0], [10.0, 20.0, 3.25]),
    ];
    let project = stl_project(session, &boxes(&dir.join("halves.stl"), &halves));
    let filament = ask(session, "project", json!({}))["choices"]["filaments"][0].clone();
    ask(
        session,
        "project_set",
        json!({ "project": project, "filaments": [filament, filament] }),
    );
    let object = ask(session, "scene", json!({}))["objects"][0]["id"].clone();
    let answer = edit(session, json!({ "op": "split_parts", "object": object }));
    let part = part_list(&answer["scene"])[1]["id"].clone();
    let answer = edit(
        session,
        json!({ "op": "part_filament", "object": object, "parts": [part], "filament": 2 }),
    );
    (project, answer["scene"]["placings"][0]["id"].clone())
}

fn set(session: &Arc<Session>, project: u64, key: &str, value: &str) {
    let set = json!({ "project": project, "kind": "process", "key": key, "value": value });
    ask(session, "settings_set", set);
}

fn towers(session: &Arc<Session>, project: u64) -> Vec<Value> {
    let answer = ask(session, "plate_towers", json!({ "project": project }));
    answer["towers"].as_array().unwrap().clone()
}

#[test]
fn a_plates_tower_comes_and_goes_with_what_asks_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, copy) = two_colours(&session, dir.path());
    let set = |key: &str, value: &str| set(&session, project, key, value);
    let towers = || towers(&session, project);
    set("enable_prime_tower", "0");
    assert!(towers().is_empty());
    set("enable_prime_tower", "1");
    let [tower] = &towers()[..] else { panic!() };
    assert_eq!(tower["plate"], 1);
    assert_eq!(tower["filaments"], json!([1, 2]));
    assert_eq!(tower["height"], 3.25);
    assert_eq!(tower["laid"], false);
    // On the bed, brim and all.
    for at in tower["ground"].as_array().unwrap() {
        assert!(
            numbers(at).iter().all(|at| (0.0..=270.0).contains(at)),
            "{tower}"
        );
    }
    // Its size goes by the settings.
    let wide = |tower: &Value| tower["width"].as_f64().unwrap();
    set("wipe_tower_wall_type", "rectangle");
    set("prime_tower_width", "50");
    assert_eq!(wide(&towers()[0]), 50.0);
    // One copy printed by object has it, several have none of the plate's.
    set("print_sequence", "by object");
    assert_eq!(towers().len(), 1);
    edit(&session, json!({ "op": "clone", "copies": [copy] }));
    assert!(towers().is_empty());
    set("print_sequence", "by layer");
    assert_eq!(towers().len(), 1);
    ask(&session, "undo", json!({ "project": project }));
    // In one filament there is nothing to change.
    let object = ask(&session, "scene", json!({}))["objects"][0].clone();
    let part = object["part_list"][1]["id"].clone();
    edit(
        &session,
        json!({ "op": "part_filament", "object": object["id"], "parts": [part], "filament": 1 }),
    );
    assert!(towers().is_empty());
}

#[test]
fn a_sliced_plates_tower_is_shown_as_it_was_laid() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    set(&session, project, "wipe_tower_wall_type", "rectangle");
    let before = towers(&session, project)[0].clone();
    sliced(&session, project, None);
    let after = towers(&session, project)[0].clone();
    assert_eq!(
        (&before["laid"], &after["laid"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(before["corner"], after["corner"]);
    let deep = |tower: &Value| tower["depth"].as_f64().unwrap();
    assert!(deep(&after) < deep(&before), "{after} {before}");
    // Another setting lets the slice go, and the reckoning stands again.
    set(&session, project, "sparse_infill_density", "33%");
    assert_eq!(towers(&session, project)[0], before);
}

/// Drops the tower of `plate` with its corner at `corner` in the scene.
fn dropped(session: &Arc<Session>, plate: u64, corner: [f64; 2]) -> Value {
    let args = json!({ "op": "plate_tower_move", "plate": plate, "corner": corner });
    edit(session, args)
}

#[test]
fn a_tower_moved_by_hand_is_that_plates_alone_and_printed_there() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    set(&session, project, "wipe_tower_wall_type", "rectangle");
    edit(&session, json!({ "op": "plate_duplicate", "plate": 1 }));
    let corners = || -> Vec<Vec<f64>> {
        (towers(&session, project).iter())
            .map(|tower| numbers(&tower["corner"]))
            .collect()
    };
    let count = || ask(&session, "project", json!({}))["filament_count"].clone();
    let (before, filaments) = (corners(), count());
    for plate in [1, 2] {
        sliced(&session, project, Some(plate));
    }
    let done = || -> Vec<bool> {
        let project = ask(&session, "project", json!({ "project": project }));
        (project["plates"].as_array().unwrap().iter())
            .map(|plate| plate["sliced"] == true)
            .collect()
    };
    assert_eq!(done(), [true, true]);
    // The second plate's goes; the first plate keeps its place and its slice.
    let to = [before[1][0] + 40.0, before[1][1] - 60.0];
    dropped(&session, 2, to);
    assert_eq!(corners(), [before[0].clone(), to.to_vec()]);
    assert_eq!(done(), [true, false]);
    assert_eq!(count(), filaments);
    // It is printed where it was dropped.
    sliced(&session, project, Some(2));
    let tower = &towers(&session, project)[1];
    assert_eq!(tower["laid"], true);
    assert_eq!(numbers(&tower["corner"]), to);
    // A step of the history, there and back.
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(corners(), before);
    ask(&session, "redo", json!({ "project": project }));
    assert_eq!(corners()[1], to);
    // Saved with the project, one place for each plate.
    let saved = dir.path().join("moved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": project, "path": saved }),
    );
    let again = Arc::new(Session::new(None));
    let opened = ask(&again, "project_open", json!({ "path": saved }));
    let there = towers(&again, opened["id"].as_u64().unwrap());
    assert_eq!(numbers(&there[1]["corner"]), to);
    assert_eq!(numbers(&there[0]["corner"]), before[0]);
    // And moved in a project that came with settings of its own.
    let to = [to[0] + 10.0, to[1] + 5.0];
    dropped(&again, 2, to);
    let project = opened["id"].as_u64().unwrap();
    ask(
        &again,
        "project_save",
        json!({ "project": project, "path": saved }),
    );
    let third = Arc::new(Session::new(None));
    let opened = ask(&third, "project_open", json!({ "path": saved }));
    let there = towers(&third, opened["id"].as_u64().unwrap());
    assert_eq!(numbers(&there[1]["corner"]), to);
    assert_eq!(numbers(&there[0]["corner"]), before[0]);
}

#[test]
fn a_tower_dropped_off_the_bed_is_held_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    let bed = numbers(&ask(&session, "scene", json!({}))["bed"]["box"]);
    for (corner, turned) in [
        ([-50.0, -50.0], "0"),
        ([900.0, 900.0], "0"),
        ([900.0, -50.0], "30"),
    ] {
        set(&session, project, "wipe_tower_rotation_angle", turned);
        dropped(&session, 1, corner);
        let tower = towers(&session, project)[0].clone();
        let ground = tower["ground"].as_array().unwrap();
        for axis in [0, 1] {
            let at: Vec<f64> = ground.iter().map(|at| numbers(at)[axis]).collect();
            let low = at.iter().copied().fold(f64::MAX, f64::min);
            let high = at.iter().copied().fold(f64::MIN, f64::max);
            // A millimetre from the edge it was dragged over, brim and all.
            let gap = if corner[axis] < 0.0 {
                low - bed[axis]
            } else {
                bed[axis + 2] - high
            };
            assert!((0.99..1.1).contains(&gap), "{gap} {corner:?} {turned}");
        }
        let held = numbers(&tower["corner"]);
        sliced(&session, project, Some(1));
        assert_eq!(numbers(&towers(&session, project)[0]["corner"]), held);
    }
}

#[test]
fn what_is_wrong_with_a_towers_place_is_said_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    let said = || {
        let held = ask(&session, "held", json!({ "project": project }));
        let of = |kind: &str| held[kind]["1"].as_str().unwrap_or_default().to_owned();
        (of("plates"), of("warned"))
    };
    let tower = || towers(&session, project)[0].clone();
    assert_eq!(
        (said(), &tower()["wrong"]),
        (Default::default(), &json!(false))
    );
    // In the block in the middle of the plate: told, but not held back.
    dropped(&session, 1, [130.0, 130.0]);
    let (refused, warned) = said();
    assert_eq!(refused, "");
    assert_eq!(
        warned,
        "Prime Tower is too close to others, and collisions may be caused."
    );
    assert_eq!(tower()["wrong"], true);
    // On ground the printer keeps clear the slice would refuse it.
    dropped(&session, 1, [10.0, 10.0]);
    assert_eq!(said(), Default::default());
    let kept_clear = json!({
        "project": project, "kind": "printer", "key": "bed_exclude_area",
        "value": "0x0,60x0,60x60,0x60",
    });
    ask(&session, "settings_set", kept_clear);
    let (refused, _) = said();
    assert_eq!(
        refused,
        "Prime Tower is too close to an exclusion area, and collisions will be caused."
    );
    assert_eq!(tower()["wrong"], true);
}

/// A tower grown too large for its place is moved, which is said, and the
/// rings the head goes round it stand where it is drawn.
#[test]
fn a_tower_that_no_longer_fits_is_said_to_be_moved_and_ringed_there() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    let set = |key: &str, value: &str| set(&session, project, key, value);
    set("enable_prime_tower", "1");
    set("wipe_tower_no_sparse_layers", "1");
    set("wipe_tower_wall_type", "rectangle");
    set("prime_tower_width", "20");
    let tower = || towers(&session, project)[0].clone();
    // Moved from the default place of a new project nothing is said.
    assert_eq!(tower()["moved"], Value::Null);
    dropped(&session, 1, [900.0, 100.0]);
    assert_eq!(tower()["moved"], Value::Null);
    set("prime_tower_width", "60");
    let moved = tower();
    assert_eq!(
        moved["moved"],
        "The prime tower on plate 1 no longer fits where it was placed, so it was moved to free space on the plate."
    );
    let span = |outline: &Value| {
        let at: Vec<f64> = (outline.as_array().unwrap().iter())
            .map(|at| numbers(at)[0])
            .collect();
        let low = at.iter().copied().fold(f64::MAX, f64::min);
        (low, at.iter().copied().fold(f64::MIN, f64::max))
    };
    let around = ask(
        &session,
        "clearances",
        json!({ "project": project, "plate": 1 }),
    );
    let rings = around["rings"].as_array().unwrap();
    assert!(!rings.is_empty());
    let (left, right) = span(&moved["ground"]);
    for ring in rings {
        let (low, high) = span(ring);
        // As far out on either side.
        assert!(
            ((left - low) - (high - right)).abs() < 0.1,
            "{ring} {moved}"
        );
    }
}

/// Each plate's tower goes where its plate goes.
#[test]
fn towers_follow_their_plates() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    set(&session, project, "wipe_tower_wall_type", "rectangle");
    // Where the towers stand on their plates, 324 mm from one to the next.
    let stand = || -> Vec<[f64; 2]> {
        (towers(&session, project).iter())
            .map(|tower| {
                let corner = numbers(&tower["corner"]);
                let column = tower["plate"].as_f64().unwrap() - 1.0;
                [corner[0] - 324.0 * column, corner[1]]
            })
            .collect()
    };
    let (first, second) = ([40.0, 60.0], [150.0, 190.0]);
    dropped(&session, 1, first);
    // A copy of a plate has its tower beside the same objects.
    edit(&session, json!({ "op": "plate_duplicate", "plate": 1 }));
    assert_eq!(stand(), [first, first]);
    dropped(&session, 2, [second[0] + 324.0, second[1]]);
    assert_eq!(stand(), [first, second]);
    edit(&session, json!({ "op": "plate_front", "plate": 2 }));
    assert_eq!(stand(), [second, first]);
    edit(&session, json!({ "op": "delete_plate", "plate": 1 }));
    assert_eq!(stand(), [first]);
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(stand(), [second, first]);
}

/// On a printer with a smaller bed the tower is held to that bed, and back on
/// the first it stands where it was put.
#[test]
fn on_another_printer_a_tower_is_held_to_its_bed() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    let put = [215.0, 215.0];
    dropped(&session, 1, put);
    let on = |vendor: &str, machine: &str| {
        let presets = json!({ "vendor": vendor, "machine": machine });
        let presets = ask(&session, "presets", presets);
        let pla = (presets["filaments"].as_array().unwrap().iter())
            .find(|name| name.as_str().unwrap().starts_with("Generic PLA"))
            .unwrap();
        let to = json!({
            "project": project, "source": "presets", "vendor": vendor, "machine": machine,
            "process": presets["processes"][0], "filaments": [pla, pla],
        });
        ask(&session, "project_set", to);
        set(&session, project, "enable_prime_tower", "1");
        let bed = numbers(&ask(&session, "scene", json!({}))["bed"]["box"]);
        (bed, towers(&session, project)[0].clone())
    };
    let (bed, tower) = on("Elegoo", "Elegoo Neptune 4 (0.4 nozzle)");
    assert!(bed[2] < 250.0, "{bed:?}");
    for at in tower["ground"].as_array().unwrap() {
        let at = numbers(at);
        assert!(at[0] <= bed[2] && at[1] <= bed[3], "{tower} {bed:?}");
    }
    assert!(tower["moved"].is_string());
    let (_, tower) = on("Snapmaker", MACHINE);
    assert_eq!(numbers(&tower["corner"]), put);
}

/// Turned by hand, every plate's tower turns about its own middle, and one
/// step of the history takes the angle and the places back together.
#[test]
fn towers_turned_by_hand_keep_their_middles_and_come_back_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    edit(&session, json!({ "op": "plate_duplicate", "plate": 1 }));
    dropped(&session, 1, [60.0, 60.0]);
    dropped(&session, 2, [324.0 + 180.0, 190.0]);
    let angle = || {
        let rows = ask(&session, "project", json!({ "project": project }));
        rows["choices"]["over"]["wipe_tower_rotation_angle"].clone()
    };
    let stand = || {
        (towers(&session, project).iter())
            .map(|tower| {
                let (corner, middle) = (numbers(&tower["corner"]), numbers(&tower["middle"]));
                (tower["turned"].as_f64().unwrap(), corner, middle)
            })
            .collect::<Vec<_>>()
    };
    let turn = |angle: f64| {
        edit(
            &session,
            json!({ "op": "plate_tower_turn", "angle": angle }),
        )
    };
    let was = stand();
    assert_eq!(was.len(), 2);
    assert_eq!(towers(&session, project)[0]["turns"], true);
    turn(390.0);
    let now = stand();
    for (was, now) in was.iter().zip(&now) {
        assert_eq!((was.0, now.0), (0.0, 30.0));
        for axis in [0, 1] {
            assert!((was.2[axis] - now.2[axis]).abs() < 0.01, "{was:?} {now:?}");
        }
        assert!((was.1[0] - now.1[0]).abs() > 1.0, "{was:?} {now:?}");
    }
    let set_to = angle();
    // Turned so already, nothing is done.
    assert_eq!(turn(30.0)["done"], Value::Null);
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(stand(), was);
    assert_eq!(angle(), Value::Null);
    ask(&session, "redo", json!({ "project": project }));
    assert_eq!(stand(), now);
    assert_eq!(angle(), set_to);
    // Back to none by hand it is the process's own again.
    turn(0.0);
    assert_eq!(angle(), Value::Null);
    // Near the edge it is held to the bed.
    dropped(&session, 1, [900.0, 900.0]);
    turn(45.0);
    let bed = numbers(&ask(&session, "scene", json!({}))["bed"]["box"]);
    let tower = towers(&session, project)[0].clone();
    assert_eq!(tower["moved"], Value::Null, "{tower}");
    for at in tower["ground"].as_array().unwrap() {
        let at = numbers(at);
        assert!(at[0] <= bed[2] + 0.01 && at[1] <= bed[3] + 0.01, "{at:?}");
    }
    // The slice lays it there.
    sliced(&session, project, Some(1));
    let laid = towers(&session, project)[0].clone();
    assert_eq!(
        (&laid["laid"], &laid["turned"]),
        (&json!(true), &json!(45.0))
    );
    assert_eq!(laid["corner"], tower["corner"]);
}

/// A tower of Bambu's kind stands square.
#[test]
fn a_bambu_tower_is_not_turned() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let (project, _) = two_colours(&session, dir.path());
    set(&session, project, "enable_prime_tower", "1");
    let kind = json!({
        "project": project, "kind": "printer", "key": "wipe_tower_type", "value": "type1",
        "answers": ["yes"],
    });
    ask(&session, "settings_set", kind);
    assert_eq!(towers(&session, project)[0]["turns"], false);
    let turn = json!({ "op": "plate_tower_turn", "angle": 30.0 });
    let refused = session.call("scene_edit", &turn);
    assert!(
        format!("{refused:?}").contains("cannot be rotated"),
        "{refused:?}"
    );
}
