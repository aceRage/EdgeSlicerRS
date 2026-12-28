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
