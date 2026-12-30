//! The tools on a session without a page, on the reference's profiles.

use serde_json::{Value, json};

use super::{Copy, copy};

const PROCESS: &str = "0.20mm Standard @Elegoo CC 0.4 nozzle";

/// A copy with one printer to slice for, chosen.
fn ready() -> Copy {
    let copy = copy();
    let profiles = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/profiles");
    (copy.mcp.session)
        .call("set_profiles", &json!({ "dir": profiles }))
        .unwrap();
    let cc = json!({ "vendor": "Elegoo", "model": "Elegoo Centauri Carbon" });
    let added = copy.done("preset_add_system", cc);
    assert_eq!(added["changed"], true);
    copy
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 0.02)
}

#[test]
fn printers_are_added_and_presets_chosen() {
    let copy = ready();
    let vendors = copy.done("vendor_list", json!({ "query": "centauri" }));
    let models = vendors["vendors"][0]["models"].as_array().unwrap();
    let cc = models
        .iter()
        .find(|one| one["id"] == "Elegoo Centauri Carbon")
        .unwrap();
    assert!(cc["enabled_count"].as_u64().unwrap() > 0, "{cc}");
    assert_eq!(
        copy.code("preset_add_system", json!({ "vendor": "Nobody" })),
        "no_such_vendor"
    );
    let none = json!({ "vendor": "Elegoo", "model": "Nothing" });
    assert_eq!(copy.code("preset_add_system", none), "no_such_model");

    let printers = copy.done("preset_list", json!({ "type": "printer" }));
    assert_eq!(
        printers["selection"]["printer"], "Elegoo Centauri Carbon 0.4 nozzle",
        "{printers}"
    );
    let processes = copy.done(
        "preset_list",
        json!({ "type": "process", "query": "0.12", "limit": 1 }),
    );
    let other = processes["presets"][0]["name"].clone();
    let picked = copy.done("preset_select", json!({ "type": "process", "name": other }));
    assert_eq!(
        (&picked["changed"], &picked["selection"]["process"]),
        (&json!(true), &other)
    );

    copy.done("settings_set", json!({ "values": { "wall_loops": 5 } }));
    let back = json!({ "type": "process", "name": PROCESS });
    assert_eq!(copy.code("preset_select", back.clone()), "unsaved_changes");
    let mut discard = back;
    discard["unsaved"] = json!("discard");
    let picked = copy.done("preset_select", discard);
    assert_eq!(picked["selection"]["process"], PROCESS);
    assert_eq!(picked["selection"]["dirty"]["process"], false);
    let none = json!({ "type": "process", "name": "Nothing" });
    assert_eq!(copy.code("preset_select", none), "incompatible");
}

#[test]
fn settings_are_read_and_set_as_a_preset_has_them() {
    let copy = ready();
    let values = json!({ "wall_loops": 4, "sparse_infill_density": "20%" });
    let set = copy.done("settings_set", json!({ "values": values }));
    assert_eq!(
        set["values"],
        json!({ "wall_loops": "4", "sparse_infill_density": "20%" })
    );
    let got = copy.done("settings_get", json!({}));
    assert_eq!(got["values"], set["values"]);
    let got = copy.done("settings_get", json!({ "keys": ["layer_height", "nope"] }));
    assert_eq!(
        (&got["values"]["layer_height"], &got["unknown"]),
        (&json!("0.2"), &json!(["nope"]))
    );

    // One that is refused takes nothing along.
    let values = json!({ "wall_loops": 6, "xy_hole_compensation": "no number" });
    assert_eq!(
        copy.code("settings_set", json!({ "values": values })),
        "invalid_value"
    );
    let got = copy.done("settings_get", json!({ "keys": ["wall_loops"] }));
    assert_eq!(got["values"]["wall_loops"], "4");
    let host = json!({ "scope": "printer", "values": { "print_host": "10.0.0.1" } });
    assert_eq!(copy.code("settings_set", host), "refused_key");
    assert_eq!(
        copy.code("settings_set", json!({ "values": { "nope": 1 } })),
        "unknown_key"
    );
    assert_eq!(
        copy.code(
            "settings_set",
            json!({ "values": { "flush_multiplier": 1 } })
        ),
        "project_key"
    );

    copy.done("add_shape", json!({ "shape": "cube" }));
    let own = json!({ "target": "object", "object": 0, "values": { "wall_loops": 5 } });
    let set = copy.done("settings_set", own);
    assert_eq!(
        (&set["values"]["wall_loops"], &set["name"]),
        (&json!("5"), &json!("Cube"))
    );
    let got = copy.done("settings_get", json!({ "target": "object" }));
    assert_eq!(got["overrides"], json!(["wall_loops"]), "{got}");
    // What was there already is no step, so a refusal undoes nothing older.
    let mixed = json!({ "wall_loops": 5, "xy_hole_compensation": "no number" });
    let mixed = json!({ "target": "object", "object": 0, "values": mixed });
    assert_eq!(copy.code("settings_set", mixed), "invalid_value");
    let got = copy.done("settings_get", json!({ "target": "object" }));
    assert_eq!(got["values"], json!({ "wall_loops": "5" }));
    let none = json!({ "target": "object", "object": 0, "values": { "wall_loops": null } });
    assert_eq!(copy.done("settings_set", none)["overrides"], json!([]));

    let project = copy.done("project_get_settings", json!({}));
    assert_eq!(project["values"]["flush_multiplier"], "1.0", "{project}");
}

#[test]
fn objects_are_added_moved_counted_and_taken_back() {
    let copy = ready();
    let cube = copy.done("add_shape", json!({ "shape": "cube" }));
    assert_eq!((&cube["index"], &cube["name"]), (&json!(0), &json!("Cube")));
    copy.done("add_shape", json!({ "shape": "sphere" }));
    let all = copy.done("object_list", json!({}));
    let size = all["objects"][0]["size_mm"].clone();
    let side = size[0].as_f64().unwrap();
    let to = json!({ "objects": [0], "scale": [2, 1, 1], "rotate": [0, 0, 90] });
    let moved = copy.done("transform_objects", to);
    assert!(
        close(&moved["size"][1], 2.0 * side) && close(&moved["size"][0], side),
        "{moved}"
    );
    assert_eq!(
        copy.code("transform_objects", json!({ "objects": [0] })),
        "invalid_argument"
    );
    assert_eq!(
        copy.code(
            "transform_objects",
            json!({ "objects": [9], "scale": [2, 2, 2] })
        ),
        "no_such_object"
    );

    let part = json!({
        "object": 0, "shape": "cylinder", "volume_type": "modifier", "size": [5, 5, 8], "position": [1, 2, 3],
    });
    let part = copy.done("add_volume", part);
    assert_eq!(
        (&part["part"], &part["volume_type"]),
        (&json!(1), &json!("modifier"))
    );
    let got = copy.done("settings_get", json!({ "target": "object", "object": 0 }));
    assert_eq!(got["parts"][1]["kind"], "modifier");
    let inside = json!({ "target": "part", "object": 0, "part": 1, "values": { "wall_loops": 7 } });
    assert_eq!(
        copy.done("settings_set", inside)["values"]["wall_loops"],
        "7"
    );

    let more = copy.done("set_instance_count", json!({ "object": 1, "count": 3 }));
    assert_eq!(more["added_objects"], json!([2, 3]));
    let gone = copy.done("delete_objects", json!({ "objects": [2, 3] }));
    assert_eq!(gone["objects"], 2);
    let undone = copy.done("undo", json!({}));
    assert_eq!(
        (&undone["snapshot"], &undone["objects"]),
        (&gone["undo_label"], &json!(4))
    );
    assert_eq!(copy.done("redo", json!({}))["objects"], 2);
    assert_eq!(copy.code("redo", json!({})), "nothing_to_redo");
    assert_eq!(
        copy.code("object_select", json!({ "objects": [0] })),
        "not_shown"
    );
}

#[test]
fn heights_have_ranges_and_a_profile() {
    let copy = ready();
    copy.done("add_shape", json!({ "shape": "cube" }));
    let top = copy.done("get_layer_height_profile", json!({ "object": 0 }));
    assert_eq!(top["has_custom_layering"], false);
    let height = top["object_height"].as_f64().unwrap();
    let range = |min: f64, max: f64| json!({ "object": 0, "min_z": min, "max_z": max });
    let added = copy.done("add_height_range", range(2.0, 5.0));
    assert_eq!(added["height_ranges"][0]["max_z"], 5.0);
    assert_eq!(copy.code("add_height_range", range(4.0, 6.0)), "overlaps");
    assert_eq!(
        copy.code("add_height_range", range(4.0, height + 1.0)),
        "above_object"
    );
    let to = json!({ "object": 0, "min_z": 2, "max_z": 5, "new_max_z": 7 });
    assert_eq!(
        copy.done("move_height_range", to)["height_ranges"][0]["max_z"],
        7.0
    );
    let set = json!({
        "target": "height_range", "object": 0, "min_z": 2, "max_z": 7, "values": { "layer_height": 0.12 },
    });
    assert_eq!(
        copy.done("settings_set", set)["values"]["layer_height"],
        "0.12"
    );
    assert_eq!(
        copy.code("delete_height_ranges", range(1.0, 2.0)),
        "no_such_range"
    );
    let none = copy.done("delete_height_ranges", json!({ "object": 0, "all": true }));
    assert_eq!(none["height_ranges"], json!([]));

    let profile = json!([[0, 0.2], [height, 0.12]]);
    let put = copy.done(
        "set_layer_height_profile",
        json!({ "object": 0, "profile": profile }),
    );
    assert_eq!(
        (&put["changed"], &put["pair_count"]),
        (&json!(true), &json!(3)),
        "{put}"
    );
    let again = copy.done(
        "set_layer_height_profile",
        json!({ "object": 0, "profile": profile }),
    );
    assert_eq!(again["changed"], false);
    let bad = json!({ "object": 0, "profile": [[0, 0.2], [height, 3]] });
    assert_eq!(
        copy.call("set_layer_height_profile", bad).unwrap_err()["rule"],
        "height"
    );
    let smooth = json!({ "object": 0, "action": "adaptive", "quality": 0.5 });
    assert_eq!(
        copy.done("set_layer_height_profile", smooth)["changed"],
        true
    );
}

#[test]
fn a_part_is_painted_by_a_rule() {
    let copy = ready();
    copy.done("add_shape", json!({ "shape": "cube" }));
    let under = json!({
        "object": 0, "kind": "supports", "state": "enforcer", "select": "normal_direction", "max_angle": 10,
    });
    let painted = copy.done("paint_facets", under.clone());
    let states = &painted["volumes"][0]["states"];
    assert_eq!(
        (&states[1]["state"], &states[1]["triangle_count"]),
        (&json!("enforcer"), &json!(2))
    );
    assert!(close(&states[1]["z_max"], 0.0));
    assert_eq!(copy.done("paint_facets", under)["changed"], false);
    let band = json!({
        "object": 0, "kind": "seam", "state": "blocker", "select": "height_band", "z_min": 2, "z_max": 4,
    });
    let painted = copy.done("paint_facets", band);
    let blocked = &painted["volumes"][0]["states"][1];
    assert!(
        close(&blocked["z_min"], 2.0) && close(&blocked["z_max"], 4.0),
        "{painted}"
    );
    let swap = json!({
        "object": 0, "kind": "supports", "state": "blocker", "select": "painted_with", "painted_state": "enforcer",
    });
    assert_eq!(
        copy.done("paint_facets", swap)["volumes"][0]["states"][1]["state"],
        "blocker"
    );
    let all = copy.done("get_painting", json!({ "object": 0 }));
    let kinds: Vec<&String> = all["volumes"][0]["painting"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(kinds, ["seam", "supports"]);
    assert_eq!(
        copy.done("object_list", json!({}))["objects"][0]["painting"],
        json!({ "supports": true, "seam": true, "multi_material": false, "fuzzy_skin": false })
    );
    let clear = copy.done("clear_painting", json!({ "object": 0, "kind": "seam" }));
    assert_eq!(clear["undo_label"], "MCP clear painting");
    let wrong = json!({ "object": 0, "kind": "seam", "state": "extruder", "select": "all" });
    assert_eq!(copy.code("paint_facets", wrong), "invalid_argument");
}

#[test]
fn a_plate_is_sliced_read_and_exported() {
    let copy = ready();
    assert_eq!(copy.code("plate_slice", json!({})), "plate_empty");
    copy.done("add_shape", json!({ "shape": "cube" }));
    assert_eq!(copy.code("get_gcode_layers", json!({})), "not_sliced");
    let two = copy.done("plate_add", json!({}));
    assert_eq!((&two["count"], &two["current"]), (&json!(2), &json!(1)));
    assert_eq!(
        copy.done("plate_select", json!({ "plate": 0 }))["current"],
        0
    );
    let sliced = copy.done("plate_slice", json!({ "plates": "all" }));
    assert_eq!(sliced["ok"], true, "{sliced}");
    assert_eq!(
        (
            &sliced["plates"][0]["outcome"],
            &sliced["plates"][1]["outcome"]
        ),
        (&json!("ok"), &json!("empty"))
    );
    let count = sliced["plates"][0]["layer_count"].as_u64().unwrap();
    assert!(
        count > 50 && sliced["plates"][0]["filament_g"].as_f64().unwrap() > 1.0,
        "{sliced}"
    );

    let layers = copy.done(
        "get_gcode_layers",
        json!({ "max_layers": 3, "include_roles": true }),
    );
    assert_eq!(
        (&layers["layer_count"], &layers["next_layer"]),
        (&json!(count), &json!(3))
    );
    assert!(
        layers["layers"][0]["role_mm"]["Outer wall"]
            .as_f64()
            .unwrap()
            > 10.0,
        "{layers}"
    );
    let second = copy.done(
        "get_gcode_text",
        json!({ "layer": 2, "search": ";TYPE:", "max_lines": 2 }),
    );
    assert_eq!(
        (&second["lines"][0]["layer"], &second["truncated"]),
        (&json!(2), &json!(true)),
        "{second}"
    );
    let config = copy.done("get_gcode_text", json!({ "search": "; printhost_apikey" }));
    assert_eq!(config["matching"], 0);

    let file = copy.done("export_gcode", json!({ "name": "cube" }));
    let path = std::path::PathBuf::from(file["path"].as_str().unwrap());
    assert!(path.starts_with(copy.dir.path()) && path.is_file());
    assert_eq!(file["name"], "cube.gcode");
    let plates = copy.done("plate_list", json!({}));
    let history = &plates["plates"][0]["print_history"];
    assert_eq!(history[0]["action"], "exported");
    assert_eq!(
        copy.code("export_gcode", json!({ "name": "cube.gcode" })),
        "exists"
    );
    let whole = copy.done("export_gcode", json!({ "name": "cube.gcode.3mf" }));
    assert_eq!(whole["format"], "gcode.3mf");

    let pause = json!({ "action": "add", "layer": 10, "type": "pause" });
    let set = copy.done("layer_command", pause.clone());
    assert_eq!(set["layer_commands"][0]["layer"], 10, "{set}");
    copy.done("plate_slice", json!({}));
    assert_eq!(copy.code("layer_command", pause), "already_there");
    assert_eq!(
        copy.done("layer_command", json!({ "action": "remove", "layer": 10 }))["layer_commands"],
        json!([])
    );
    assert_eq!(
        copy.done("plate_arrange", json!({}))["objects"],
        json!(["Cube"])
    );
    assert_eq!(copy.done("plate_delete", json!({ "plate": 1 }))["count"], 1);
    assert_eq!(
        copy.code("plate_delete", json!({ "plate": 0 })),
        "last_plate"
    );
}

#[test]
fn projects_are_saved_opened_and_closed() {
    let copy = ready();
    assert_eq!(
        copy.code("project_save", json!({ "name": "a" })),
        "empty_project"
    );
    copy.done("add_shape", json!({ "shape": "cube" }));
    let saved = copy.done("project_save", json!({ "name": "cube" }));
    assert_eq!(
        (&saved["dirty"], &saved["objects"]),
        (&json!(false), &json!(1))
    );
    let path = saved["project"].clone();
    copy.done("add_shape", json!({ "shape": "sphere" }));
    assert_eq!(copy.code("project_new", json!({})), "unsaved_changes");
    assert_eq!(copy.code("app_quit", json!({})), "unsaved_changes");
    assert_eq!(
        copy.code("project_open", json!({ "path": path })),
        "unsaved_changes"
    );
    let opened = copy.done("project_open", json!({ "path": path, "discard": true }));
    assert_eq!(
        (&opened["objects"], &opened["gcode_viewer"]),
        (&json!(1), &json!(false)),
        "{opened}"
    );
    assert_eq!(copy.done("project_list", json!({}))["count"], 1);
    let more = copy.done("project_import", json!({ "path": path }));
    assert_eq!(more["added"][0]["index"], 1, "{more}");
    let slot = copy.done("project_new", json!({ "slot": "new" }));
    assert_eq!(slot["objects"], 0);
    let listed = copy.done("project_list", json!({}));
    assert_eq!(listed["count"], 2);
    let first = listed["projects"][0]["id"].clone();
    assert_eq!(
        copy.done("project_select", json!({ "id": first }))["objects"],
        2
    );
    assert_eq!(
        copy.code("project_close", json!({ "id": first })),
        "unsaved_changes"
    );
    let closed = copy.done("project_close", json!({ "id": first, "discard": true }));
    assert_eq!((&closed["count"], &closed["closed"]), (&json!(1), &first));
    assert_eq!(
        copy.code("project_select", json!({ "id": first })),
        "no_such_project"
    );
}
