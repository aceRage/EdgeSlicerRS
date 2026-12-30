//! An object's, a part's and a height range's own settings through the
//! session: what each may set, what is in force, the rules, each edit one
//! step of the history, the slices it lets go, and the round trip through
//! a saved file.

use std::{path::Path, sync::Arc};

use serde_json::{Value, json};

use edge_config::Settings;

use super::{Following, ItemKind, item_followed};
use crate::api::Session;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";
const THREE_PLATES: &str = "tests/mcbrim_test.3mf";
const MACHINE: &str = "Snapmaker U1 (0.4 nozzle)";

fn reference(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

fn refused(session: &Arc<Session>, name: &str, args: Value) -> String {
    session
        .call(name, &args)
        .expect_err("the call should be refused")
}

fn open(session: &Arc<Session>, path: &Path) -> u64 {
    ask(session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap()
}

fn choose_presets(session: &Arc<Session>, project: u64) {
    let presets = ask(
        session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MACHINE }),
    );
    ask(
        session,
        "project_set",
        json!({
            "project": project, "source": "presets", "vendor": "Snapmaker",
            "machine": MACHINE, "process": presets["processes"][0],
            "filaments": [presets["filaments"][0]], "initial": true,
        }),
    );
}

fn edit(session: &Arc<Session>, args: Value) -> Value {
    ask(session, "scene_edit", args)
}

fn sliced(session: &Arc<Session>, project: u64, plate: u64) {
    ask(
        session,
        "slice",
        json!({ "project": project, "plate": plate }),
    );
    loop {
        let status = ask(session, "status", json!({ "project": project }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn has(list: &Value, key: &str) -> bool {
    list.as_array()
        .unwrap()
        .iter()
        .any(|held| held.as_str() == Some(key))
}

#[test]
fn each_kind_of_item_offers_the_references_options() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let part = scene["objects"][0]["part_list"][0]["id"].clone();
    let of = |args: Value| ask(&session, "item_settings", args);
    let on_object = of(json!({ "object": object }));
    let on_part = of(json!({ "object": object, "part": part }));
    assert_eq!(on_object["item"]["kind"], "object");
    assert_eq!(on_part["item"]["kind"], "part");
    // An object: its own (PrintObjectConfig) and its regions' options.
    assert!(has(&on_object["keys"], "layer_height"));
    assert!(has(&on_object["keys"], "enable_support"));
    assert!(has(&on_object["keys"], "wall_loops"));
    // Not what is the printer's or the whole print's.
    assert!(!has(&on_object["keys"], "skirt_loops"));
    assert!(!has(&on_object["keys"], "spiral_mode"));
    // A part: its region's and the part support keys, no layer height.
    assert!(!has(&on_part["keys"], "layer_height"));
    assert!(!has(&on_part["keys"], "enable_support"));
    assert!(has(&on_part["keys"], "support_interface_top_layers"));
    assert!(has(&on_part["keys"], "sparse_infill_density"));
    // What the engine does with each (regions.rs): walls and infill
    // followed on an object and a part.
    for (answer, key) in [
        (&on_object, "wall_loops"),
        (&on_part, "sparse_infill_density"),
        (&on_part, "wall_loops"),
    ] {
        assert!(!has(&answer["unread"], key), "{key} followed");
    }
    // An object's layer height is followed (`edge_engine::layering`).
    assert!(!has(&on_object["unread"], "layer_height"));
    // Of the supports' options the reference has a part set
    // (`part_support_keys`), the dense layers' are followed; the others,
    // the object's there too, are said not to be.
    // The contact's loop is on no page of the reference's (Tab.cpp has it
    // commented out), only in its menu of single settings to add.
    for key in [
        "support_interface_top_layers",
        "support_interface_bottom_layers",
        "support_interface_spacing",
        "support_bottom_interface_spacing",
        "support_interface_pattern",
        "support_interface_filament",
        "support_ironing",
        "support_ironing_pattern",
        "support_ironing_flow",
        "support_ironing_spacing",
        "over_support_surfaces",
        "over_support_flow",
        "over_support_speed",
    ] {
        assert!(has(&on_part["keys"], key), "{key} offered");
        assert!(!has(&on_part["unread"], key), "{key} followed");
    }
    for key in [
        "support_threshold_angle",
        "support_top_z_distance",
        "support_style",
    ] {
        assert!(has(&on_part["keys"], key), "{key} offered");
        assert!(has(&on_part["unread"], key), "{key} the object's");
    }
}

/// A part's gap over supports is its object's, but for none at all, which
/// the whole object then has (PrintObject.cpp `support_groups_want_soluble`).
#[test]
fn no_gap_over_supports_counts_on_a_part() {
    let key = "support_top_z_distance";
    let with = |gap: &str| {
        let mut settings = Settings::default();
        settings.insert(key, edge_config::Value::One(gap.to_owned()));
        item_followed(ItemKind::Part, key, &settings)
    };
    assert_eq!(with("0"), Following::Followed);
    assert!(matches!(with("0.2"), Following::NotFollowed(_)));
}

#[test]
fn an_object_a_part_and_a_range_take_settings_of_their_own_one_step_each() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("twopart.3mf");
    std::fs::copy(reference(SMALL), &copy).unwrap();
    let session = Arc::new(Session::new(None));
    let project = open(&session, &copy);
    choose_presets(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let parts = scene["objects"][0]["part_list"].as_array().unwrap().clone();
    let part = parts[0]["id"].clone();
    let global_walls =
        ask(&session, "process", json!({ "project": project }))["values"]["wall_loops"].clone();

    // The object: in force, the project's; set, its own; the global value
    // stays; one step; unsaved.
    let before = ask(&session, "item_settings", json!({ "object": object }));
    assert_eq!(before["values"]["wall_loops"], global_walls);
    assert!(before["set"].get("wall_loops").is_none());
    let answer = edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": 5 }),
    );
    assert_eq!(answer["done"], "Change Option wall_loops");
    assert_eq!(answer["project"]["dirty"], true);
    assert_eq!(answer["scene"]["objects"][0]["settings"], 1);
    let after = ask(&session, "item_settings", json!({ "object": object }));
    assert_eq!(after["set"]["wall_loops"], "5");
    assert_eq!(after["counts"]["Frequent"], 1);
    assert_eq!(after["counts"]["Strength"], 1);
    let process = ask(&session, "process", json!({ "project": project }));
    assert_eq!(process["values"]["wall_loops"], global_walls);
    assert!(process["set"].get("wall_loops").is_none());

    // A part takes its object's as what is in force over it.
    let on_part = ask(
        &session,
        "item_settings",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(on_part["values"]["wall_loops"], "5");
    let answer = edit(
        &session,
        json!({ "op": "item_set", "object": object, "part": part, "key": "sparse_infill_density", "value": "60%" }),
    );
    assert_eq!(answer["done"], "Change Option sparse_infill_density");
    let on_part = ask(
        &session,
        "item_settings",
        json!({ "object": object, "part": part }),
    );
    assert_eq!(on_part["set"]["sparse_infill_density"], "60%");
    // What a part cannot set, a value out of range, a helper part.
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "item_set", "object": object, "part": part, "key": "layer_height", "value": 0.1 })
        )
        .contains("cannot be set on a part")
    );
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": -1 })
        )
        .contains("out of range")
    );
    if let Some(helper) = parts
        .iter()
        .find(|held| held["kind"] != "part" && held["kind"] != "modifier")
    {
        refused(
            &session,
            "scene_edit",
            json!({ "op": "item_set", "object": object, "part": helper["id"], "key": "wall_loops", "value": 2 }),
        );
    }

    // The rules go by the item's own settings: no infill on the object
    // hides its pattern there, not on the project's pages.
    edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "sparse_infill_density", "value": "0%" }),
    );
    let ruled = ask(&session, "item_settings", json!({ "object": object }));
    assert!(has(&ruled["hidden"], "sparse_infill_pattern"));
    let process = ask(&session, "process", json!({ "project": project }));
    assert!(!has(&process["hidden"], "sparse_infill_pattern"));

    // A height range: added from 0 to 2 mm with the object's layer height,
    // edited, given its own, another after it, one deleted.
    let answer = edit(&session, json!({ "op": "range_add", "object": object }));
    assert_eq!(answer["done"], "Add layers");
    let ranges = &answer["scene"]["objects"][0]["ranges"];
    assert_eq!(ranges[0]["min_z"], 0.0);
    assert_eq!(ranges[0]["max_z"], 2.0);
    let on_range = ask(
        &session,
        "item_settings",
        json!({ "object": object, "range": 0 }),
    );
    assert!(has(&on_range["keys"], "layer_height"));
    assert!(!has(&on_range["keys"], "enable_support"));
    assert_eq!(
        on_range["values"]["wall_loops"], "5",
        "the object's is over it"
    );
    let answer = edit(
        &session,
        json!({ "op": "range_set", "object": object, "range": 0, "max_z": 3 }),
    );
    assert_eq!(answer["done"], "Edit height range");
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "range_set", "object": object, "range": 0, "max_z": 0 })
        )
        .contains("above its bottom")
    );
    let answer = edit(
        &session,
        json!({ "op": "item_set", "object": object, "range": 0, "key": "layer_height", "value": 0.1 }),
    );
    assert_eq!(
        answer["scene"]["objects"][0]["ranges"][0]["layer_height"],
        "0.1"
    );
    let answer = edit(
        &session,
        json!({ "op": "range_add", "object": object, "range": 0 }),
    );
    assert_eq!(answer["done"], "Add height range");
    let ranges = answer["scene"]["objects"][0]["ranges"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(ranges.len(), 2);
    assert_eq!(
        (ranges[1]["min_z"].clone(), ranges[1]["max_z"].clone()),
        (json!(3.0), json!(5.0))
    );
    // A bottom typed into the range under it.
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "range_set", "object": object, "range": 1, "min_z": 2 })
        )
        .starts_with("Height ranges cannot overlap")
    );
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "range_set", "object": object, "range": 1, "min_z": -1 })
        )
        .contains("Invalid numeric.")
    );

    // Saved as, opened in another session: as left.
    let saved = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": project, "path": saved, "accept": true }),
    );
    let other = Arc::new(Session::new(None));
    let again = open(&other, &saved);
    let scene = ask(&other, "scene", json!({ "project": again }));
    let object_again = scene["objects"][0]["id"].clone();
    let part_again = scene["objects"][0]["part_list"][0]["id"].clone();
    let on_object = ask(
        &other,
        "item_settings",
        json!({ "project": again, "object": object_again }),
    );
    assert_eq!(on_object["set"]["wall_loops"], "5");
    assert_eq!(on_object["set"]["sparse_infill_density"], "0%");
    let on_part = ask(
        &other,
        "item_settings",
        json!({ "project": again, "object": object_again, "part": part_again }),
    );
    assert_eq!(on_part["set"]["sparse_infill_density"], "60%");
    let on_range = ask(
        &other,
        "item_settings",
        json!({ "project": again, "object": object_again, "range": 0 }),
    );
    assert_eq!(
        on_range["item"]["heights"],
        json!({ "min_z": 0.0, "max_z": 3.0 })
    );
    assert_eq!(on_range["set"]["layer_height"], "0.1");

    // The arrow, the reset of all, the delete; then every step undone back
    // to the project as it was opened.
    let answer = edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": null }),
    );
    assert_eq!(answer["done"], "Change Option wall_loops");
    let answer = edit(&session, json!({ "op": "item_reset", "object": object }));
    assert_eq!(answer["done"], "Reset Options");
    assert_eq!(answer["scene"]["objects"][0]["settings"], 0);
    let answer = edit(
        &session,
        json!({ "op": "range_delete", "object": object, "range": 1 }),
    );
    assert_eq!(answer["done"], "Remove height range");
    let mut names = Vec::new();
    loop {
        let detail = ask(&session, "project", json!({ "project": project }));
        if detail["edit"]["undo"].is_null() {
            break;
        }
        names.push(ask(&session, "undo", json!({ "project": project }))["done"].clone());
    }
    assert_eq!(
        names,
        [
            "Remove height range",
            "Reset Options",
            "Change Option wall_loops",
            "Add height range",
            "Change Option layer_height",
            "Edit height range",
            "Add layers",
            "Change Option sparse_infill_density",
            "Change Option sparse_infill_density",
            "Change Option wall_loops",
        ]
    );
    let on_object = ask(&session, "item_settings", json!({ "object": object }));
    assert!(on_object["set"].as_object().unwrap().is_empty());
    // Saved with them, the project is unsaved once they are taken back.
    let detail = ask(&session, "project", json!({ "project": project }));
    assert_eq!(detail["dirty"], true);
}

#[test]
fn only_the_plate_the_object_is_on_loses_its_slice() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(THREE_PLATES));
    let scene = ask(&session, "scene", json!({ "project": project }));
    let on_two = scene["placings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|placing| placing["plate"] == 2)
        .unwrap()
        .clone();
    let object = scene["objects"][on_two["object"].as_u64().unwrap() as usize]["id"].clone();
    sliced(&session, project, 1);
    sliced(&session, project, 2);
    let answer = edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": 5 }),
    );
    let plates: Vec<bool> = answer["project"]["plates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|plate| plate["sliced"] == true)
        .collect();
    assert_eq!(plates, [true, false, false]);
    // The same value again is no step.
    let again = edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": 5 }),
    );
    assert!(again["done"].is_null());
}

/// How much filament each feature takes in a G-code file, by `;TYPE:`.
fn extruded(gcode: &str) -> std::collections::BTreeMap<String, f64> {
    let mut by = std::collections::BTreeMap::new();
    let mut feature = String::new();
    for line in gcode.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            feature = name.trim().to_owned();
        } else if line.starts_with("G1 ")
            && let Some(at) = line.find(" E")
        {
            let amount: f64 = line[at + 2..]
                .split_whitespace()
                .next()
                .and_then(|text| text.parse().ok())
                .unwrap_or(0.0);
            if amount > 0.0 {
                *by.entry(feature.clone()).or_insert(0.0) += amount;
            }
        }
    }
    by
}

fn exported(session: &Arc<Session>, project: u64, dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    ask(
        session,
        "export",
        json!({ "project": project, "path": path.to_string_lossy() }),
    );
    std::fs::read_to_string(path).unwrap()
}

/// The whole path: an object's walls, a part's infill and a height
/// range's layer height set through `scene_edit`, sliced: the walls and
/// the infill in the G-code, and the range's layer height said in a note,
/// as the engine does not follow it.
#[test]
fn what_an_object_a_part_and_a_range_set_reaches_the_slice() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let detail = ask(&session, "project", json!({ "project": project }));
    let plate = detail["plates"][0]["id"].as_u64().unwrap();
    sliced(&session, project, plate);
    let before = extruded(&exported(&session, project, dir.path(), "before.gcode"));
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let part = scene["objects"][0]["part_list"][0]["id"].clone();
    edit(
        &session,
        json!({ "op": "item_set", "object": object, "key": "wall_loops", "value": 5 }),
    );
    edit(
        &session,
        json!({ "op": "item_set", "object": object, "part": part, "key": "sparse_infill_density", "value": "60%" }),
    );
    edit(&session, json!({ "op": "range_add", "object": object }));
    edit(
        &session,
        json!({ "op": "item_set", "object": object, "range": 0, "key": "layer_height", "value": 0.1 }),
    );
    sliced(&session, project, plate);
    let after = extruded(&exported(&session, project, dir.path(), "after.gcode"));
    let more = |feature: &str| {
        after.get(feature).copied().unwrap_or(0.0) / before.get(feature).copied().unwrap_or(1.0)
    };
    assert!(more("Inner wall") > 1.5, "inner walls {before:?} {after:?}");
    assert!(
        more("Sparse infill") > 1.2,
        "sparse infill {before:?} {after:?}"
    );
    let summary = ask(
        &session,
        "summary",
        json!({ "project": project, "plate": plate }),
    );
    let gaps: Vec<&str> = summary["gaps"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // The range's layer height is followed.
    assert!(
        !gaps.iter().any(|gap| gap.starts_with("layer_height")),
        "{gaps:?}"
    );
}

#[test]
fn the_variable_layer_height_tool_edits_an_objects_profile_one_step_each() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let layers = |session: &Arc<Session>, project: u64, object: &Value| {
        ask(
            session,
            "layer_profile",
            json!({ "project": project, "object": object }),
        )
    };
    let plain = layers(&session, project, &object);
    assert_eq!(plain["own_profile"], false);
    assert_eq!(plain["min_layer_height"], 0.08);
    assert_eq!(plain["max_layer_height"], 0.32);
    let count = |answer: &Value| answer["layers"].as_array().unwrap().len();
    let plain_count = count(&plain);

    // "Adaptive" at "Quality / Speed" 0: upright walls take the greatest
    // height (SlicingAdaptive.cpp), so the layers change; one step.
    let answer = edit(
        &session,
        json!({ "op": "profile_adaptive", "object": object, "quality": 0.0 }),
    );
    assert_eq!(answer["done"], "Variable layer height - Adaptive");
    let adaptive = layers(&session, project, &object);
    assert_eq!(adaptive["own_profile"], true);
    assert_ne!(count(&adaptive), plain_count);
    // Beside "Subdivide Mixing Layers" both sides say that the two do not
    // go together.
    let split = json!({ "project": project, "key": "dithering_local_z_mode", "value": "1" });
    let both = "Cannot enable both Variable Layer Height and Subdivide Mix Layer.";
    let asked = ask(&session, "process_set", split.clone());
    assert_eq!(asked["question"]["text"], both);
    assert_eq!(adaptive["notice"], Value::Null);
    let mut told = split.clone();
    told["answers"] = json!(["yes"]);
    ask(&session, "process_set", told);
    assert_eq!(layers(&session, project, &object)["notice"], both);
    ask(
        &session,
        "process_set",
        json!({ "project": project, "reset": true }),
    );
    // "Smooth" with its radius and "Keep min".
    let answer = edit(
        &session,
        json!({ "op": "profile_smooth", "object": object, "radius": 3, "keep_min": true }),
    );
    assert_eq!(answer["done"], "Variable layer height - Smooth all");
    // A drag over the bar: strokes of the left button, one step.
    let middle = plain["height"].as_f64().unwrap() / 2.0;
    let strokes: Vec<Value> = (0..20)
        .map(|_| json!({ "z": middle, "action": "increase" }))
        .collect();
    let answer = edit(
        &session,
        json!({ "op": "profile_strokes", "object": object, "strokes": strokes, "band_width": 2.0 }),
    );
    assert_eq!(answer["done"], "Variable layer height - Manual edit");
    assert!(
        refused(
            &session,
            "scene_edit",
            json!({ "op": "profile_strokes", "object": object, "strokes": [{ "z": 1, "action": "up" }] })
        )
        .contains("no stroke named")
    );
    let edited = layers(&session, project, &object);

    // Saved and opened again: the profile is the object's.
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("profile.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": project, "path": saved, "accept": true }),
    );
    let other = Arc::new(Session::new(None));
    let again = open(&other, &saved);
    choose_presets(&other, again);
    let object_again =
        ask(&other, "scene", json!({ "project": again }))["objects"][0]["id"].clone();
    let reread = layers(&other, again, &object_again);
    assert_eq!(reread["own_profile"], true);
    assert_eq!(count(&reread), count(&edited));

    // "Reset", and nothing more to reset.
    let answer = edit(&session, json!({ "op": "profile_reset", "object": object }));
    assert_eq!(answer["done"], "Variable layer height - Reset");
    assert_eq!(layers(&session, project, &object)["own_profile"], false);
    let mut names = Vec::new();
    loop {
        let detail = ask(&session, "project", json!({ "project": project }));
        if detail["edit"]["undo"].is_null() {
            break;
        }
        names.push(ask(&session, "undo", json!({ "project": project }))["done"].clone());
    }
    assert_eq!(
        names,
        [
            "Variable layer height - Reset",
            "Variable layer height - Manual edit",
            "Variable layer height - Smooth all",
            "Variable layer height - Adaptive",
        ]
    );
    assert_eq!(count(&layers(&session, project, &object)), plain_count);
}

#[test]
fn an_items_option_brings_what_it_needs_in_the_same_step() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let args = json!({ "object": object, "key": "wall_generator", "value": "classic" });
    let with = |extra: Value| {
        let mut args = args.clone();
        for (key, value) in extra.as_object().unwrap() {
            args[key] = value.clone();
        }
        args
    };
    let global = |key: &str, value: &str| {
        ask(
            &session,
            "process_set",
            json!({ "project": project, "key": key, "value": value }),
        )
    };
    global("wall_generator", "arachne");
    global("fuzzy_skin_mode", "extrusion");
    let asked = ask(&session, "item_needs", args.clone());
    let text = asked["question"]["text"].as_str().unwrap();
    assert!(text.contains("Arachne"), "{text}");
    let needs = ask(&session, "item_needs", with(json!({ "answers": ["no"] })));
    assert_eq!(
        needs,
        json!({ "with": { "fuzzy_skin_mode": "displacement" } })
    );
    let set = with(json!({ "op": "item_set", "with": needs["with"] }));
    edit(&session, set);
    let own = |key: &str| {
        let item = ask(&session, "item_settings", json!({ "object": object }));
        item["set"].get(key).cloned()
    };
    assert_eq!(own("wall_generator"), Some(json!("classic")));
    assert_eq!(own("fuzzy_skin_mode"), Some(json!("displacement")));
    // One step takes both back.
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(
        (own("wall_generator"), own("fuzzy_skin_mode")),
        (None, None)
    );
    // What the item cannot set is refused.
    let foreign = with(json!({ "op": "item_set", "with": { "spiral_mode": "1" } }));
    assert!(refused(&session, "scene_edit", foreign).contains("spiral_mode"));
}

#[test]
fn an_items_value_for_one_flow_is_its_own_and_goes_back_alone() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = scene["objects"][0]["id"].clone();
    let view = |flow: &str| {
        ask(
            &session,
            "item_settings",
            json!({ "project": project, "object": object, "flow": flow }),
        )
    };
    let set = |flow: &str, value: Value| {
        edit(
            &session,
            json!({
                "project": project, "op": "item_set", "object": object, "flow": flow,
                "key": "outer_wall_speed", "value": value,
            }),
        )
    };
    let held = || {
        let state = crate::api::lock(&session.state);
        let at = state.target(&json!({ "project": project })).unwrap();
        let model = &state.projects[at].file.as_ref().unwrap().model;
        let id = object.as_u64().unwrap();
        let named = super::Named::of(&json!({ "object": id })).unwrap();
        (super::found(model, named).unwrap().own.into_iter())
            .find(|(key, _)| key == "outer_wall_speed")
            .map(|(_, value)| value)
    };
    assert_eq!(view("standard")["values"]["outer_wall_speed"], "200");
    assert_eq!(view("high_flow")["values"]["outer_wall_speed"], "500");
    // The list is kept whole; what the object did not set is not marked.
    set("standard", json!(60));
    assert_eq!(held().as_deref(), Some("60,500"));
    assert_eq!(view("standard")["set"]["outer_wall_speed"], "60");
    assert_eq!(view("high_flow")["set"], json!({}));
    assert_eq!(view("high_flow")["changed"], 1);
    assert_eq!(view("high_flow")["flows"]["flows"][0]["changed"], true);
    // The other flow's value too; then one back, then the other.
    set("high_flow", json!(70));
    assert_eq!(held().as_deref(), Some("60,70"));
    set("standard", Value::Null);
    assert_eq!(held().as_deref(), Some("200,70"));
    assert_eq!(view("standard")["set"], json!({}));
    set("high_flow", Value::Null);
    assert_eq!(held(), None);
    // Each edit is a step of its own.
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(held().as_deref(), Some("200,70"));
}

/// "Object/Part Setting" (GUI_ObjectTable.cpp): a row for each object and
/// part; a value typed is every flow's, and the one over it is no value of
/// the item's own.
#[test]
fn the_table_has_every_item_and_sets_a_value_for_every_flow() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let table = || ask(&session, "object_table", json!({ "project": project }))["rows"].clone();
    let rows = table();
    let scene = ask(&session, "scene", json!({ "project": project }));
    let expected: usize = (scene["objects"].as_array().unwrap().iter())
        .map(
            |object| match object["part_list"].as_array().unwrap().len() {
                1 => 1,
                parts => 1 + parts,
            },
        )
        .sum();
    assert_eq!(rows.as_array().unwrap().len(), expected);
    let object = rows[0]["object"].clone();
    let part = rows[1]["part"].clone();
    // What only an object has is empty on a part.
    assert_eq!(rows[0]["cells"].as_object().unwrap().len(), 6);
    let on_part: Vec<_> = rows[1]["cells"].as_object().unwrap().keys().collect();
    assert_eq!(on_part.len(), 3);
    assert_eq!(rows[1]["cells"]["layer_height"], Value::Null);
    let set = |part: Option<&Value>, key: &str, value: Value| {
        let mut args = json!({
            "project": project, "op": "item_set", "object": object,
            "key": key, "value": value, "every": true,
        });
        if let Some(part) = part {
            args["part"] = part.clone();
        }
        edit(&session, args)
    };
    // The part's stands over the object's, which stands over the plate's.
    set(None, "wall_loops", json!(5));
    set(Some(&part), "wall_loops", json!(7));
    let rows = table();
    assert_eq!(rows[0]["cells"]["wall_loops"]["value"], "5");
    let cell = json!({ "value": "7", "over": "5", "own": true });
    assert_eq!(rows[1]["cells"]["wall_loops"], cell);
    set(Some(&part), "wall_loops", json!(5));
    let cell = json!({ "value": "5", "over": "5", "own": false });
    assert_eq!(table()[1]["cells"]["wall_loops"], cell);
    // A speed: both flows, and gone where it is the plate's.
    let plates = table()[0]["cells"]["outer_wall_speed"]["value"].clone();
    set(None, "outer_wall_speed", json!(61));
    let view = |flow: &str| {
        let args = json!({ "project": project, "object": object, "flow": flow });
        ask(&session, "item_settings", args)["set"]["outer_wall_speed"].clone()
    };
    assert_eq!([view("standard"), view("high_flow")], ["61", "61"]);
    set(None, "outer_wall_speed", plates);
    assert_eq!(table()[0]["cells"]["outer_wall_speed"]["own"], json!(false));
    set(None, "outer_wall_speed", json!(61));
    set(None, "outer_wall_speed", Value::Null);
    assert_eq!(view("high_flow"), Value::Null);
}

/// The "Fila." cell of a height range: its layers print in that filament.
#[test]
fn a_height_range_has_a_filament_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let scene = || ask(&session, "scene", json!({ "project": project }))["objects"][0].clone();
    let object = scene()["id"].clone();
    ask(
        &session,
        "filament_edit",
        json!({ "project": project, "op": "add", "upto": 4 }),
    );
    edit(&session, json!({ "op": "range_add", "object": object }));
    assert_eq!(scene()["ranges"][0]["filament"], 0);
    let give = |filament: u32| json!({ "op": "range_filament", "object": object, "range": 0, "filament": filament });
    let detail = ask(&session, "project", json!({ "project": project }));
    let plate = detail["plates"][0]["id"].as_u64().unwrap();
    let changes = |name: &str| {
        sliced(&session, project, plate);
        let text = exported(&session, project, dir.path(), name);
        text.lines().filter(|line| line.trim() == "T3").count()
    };
    assert_eq!(changes("before.gcode"), 0);
    assert_eq!(edit(&session, give(4))["done"], "Change Filament");
    assert_eq!(scene()["ranges"][0]["filament"], 4);
    assert!(changes("after.gcode") > 0);
    // The same again is no step.
    assert_eq!(edit(&session, give(4))["done"], Value::Null);
    // A filament before it taken out of the list: it follows.
    let gone = json!({ "project": project, "op": "delete", "filament": 2 });
    ask(&session, "filament_edit", gone);
    assert_eq!(scene()["ranges"][0]["filament"], 3);
    ask(&session, "undo", json!({ "project": project }));
    ask(&session, "undo", json!({ "project": project }));
    assert_eq!(scene()["ranges"][0]["filament"], 0);
    let none = json!({ "op": "range_filament", "object": object, "range": 3, "filament": 1 });
    let why = refused(&session, "scene_edit", none);
    assert!(why.contains("no height range 4"), "{why}");
}

#[test]
fn an_object_says_what_it_sets_in_its_filaments_place() {
    let session = Arc::new(Session::new(None));
    let project = open(&session, &reference(SMALL));
    choose_presets(&session, project);
    let scene = ask(&session, "scene", json!({ "project": project }));
    let object = &scene["objects"][0];
    assert_eq!(object["overrides"], json!([]));
    let id = object["id"].clone();
    let set = |own: &[(&str, &str)]| {
        let mut said = Value::Null;
        for (key, value) in own {
            let done = edit(
                &session,
                json!({ "op": "item_set", "object": id, "key": key, "value": value }),
            );
            said = done["scene"]["objects"][0]["overrides"].clone();
        }
        said
    };
    // By the settings' names, each as its own field shows it; what changes
    // nothing is not among them.
    let own = set(&[
        ("obj_z_hop", "1.2"),
        ("obj_wipe", "off"),
        ("obj_retract_before_wipe", "30%"),
        ("obj_nozzle_temperature_delta", "-5"),
        ("obj_override_filament", "1"),
        ("obj_fan_min_speed", "-1"),
    ]);
    assert_eq!(
        own,
        json!([
            "Nozzle temperature change: -5 °C",
            "Retract amount before wipe: 30%",
            "Wipe while retracting: Off",
            "Z-hop height: 1.2 mm",
        ])
    );
    // A setting that names a filament is picked from the project's.
    let pages = ask(&session, "settings_pages", json!({}));
    assert_eq!(
        pages["options"]["obj_override_filament"]["filament"],
        "default"
    );
    assert_eq!(pages["options"]["ironing_filament"]["filament"], "ironed");
    assert_eq!(pages["options"]["wall_loops"]["filament"], Value::Null);
}
