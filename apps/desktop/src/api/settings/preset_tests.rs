//! The filament's and the printer's pages: as the reference has them, a
//! value set for one filament or one extruder being that one's alone, and
//! what is set reaching the G-code.

use std::path::Path;

use super::*;

const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";
const MACHINE: &str = "Snapmaker U1 (0.4 nozzle)";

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
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn refused(session: &Arc<Session>, name: &str, args: Value) -> String {
    session
        .call(name, &args)
        .expect_err("the call should be refused")
}

fn wait(session: &Arc<Session>, project: u64) -> Value {
    loop {
        let status = ask(session, "status", json!({ "project": project }));
        if status["state"] != "slicing" {
            return status;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A project on the U1's usual presets with two filaments of different
/// presets, as the page puts it.
fn on_presets(session: &Arc<Session>) -> u64 {
    let id = ask(session, "project_open", json!({ "path": reference(SMALL) }))["id"]
        .as_u64()
        .unwrap();
    let presets = ask(
        session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MACHINE }),
    );
    ask(
        session,
        "project_set",
        json!({
            "project": id, "source": "presets", "vendor": "Snapmaker", "machine": MACHINE,
            "process": presets["processes"][0],
            "filaments": [presets["filaments"][0], presets["filaments"][1]],
            "initial": true,
        }),
    );
    // The model printed in filament 2, so the project has two.
    let scene = ask(session, "scene", json!({ "project": id }));
    ask(
        session,
        "scene_edit",
        json!({ "project": id, "op": "filament", "object": scene["objects"][0]["id"], "filament": 2 }),
    );
    id
}

/// The settings the project would be sliced with now.
fn settled(session: &Arc<Session>) -> Settings {
    let (choices, file) = {
        let state = lock(&session.state);
        let project = &state.projects[state.target(&Value::Null).unwrap()];
        (project.choices.clone(), project.file.clone())
    };
    let basis = session.basis(&choices, file.as_deref()).unwrap();
    edge_engine::settled(
        &basis.chosen,
        &overrides(&choices, &basis),
        basis.project.as_deref(),
    )
    .unwrap()
}

/// The project's G-code as it is exported.
fn gcode(session: &Arc<Session>, id: u64, name: &str) -> String {
    ask(session, "slice", json!({ "project": id }));
    assert_eq!(wait(session, id)["state"], "done");
    let out =
        std::env::temp_dir().join(format!("edge-presets-{}-{name}.gcode", std::process::id()));
    ask(
        session,
        "export",
        json!({ "project": id, "path": out.to_string_lossy() }),
    );
    let text = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    text
}

/// A setting's line in the list of settings at the end of a G-code file.
fn listed<'a>(gcode: &'a str, key: &str) -> &'a str {
    let head = format!("; {key} = ");
    gcode
        .lines()
        .find_map(|line| line.strip_prefix(head.as_str()))
        .unwrap_or_else(|| panic!("{key} is not in the G-code's settings"))
}

fn titles(pages: &Value) -> Vec<&str> {
    pages["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["title"].as_str().unwrap())
        .collect()
}

#[test]
fn the_filament_and_printer_pages_are_the_references() {
    let session = Arc::new(Session::new(None));
    let filament = ask(&session, "settings_pages", json!({ "kind": "filament" }));
    assert_eq!(
        titles(&filament),
        [
            "Filament",
            "Cooling",
            "Setting Overrides",
            "Advanced",
            "Multimaterial",
            "Dependencies",
            "Notes"
        ]
    );
    assert_eq!(
        filament["pages"][0]["groups"][0]["title"],
        "Basic information"
    );
    let printer = ask(&session, "settings_pages", json!({ "kind": "printer" }));
    assert_eq!(
        titles(&printer),
        [
            "Basic information",
            "Machine G-code",
            "Multimaterial",
            "Extruder %d",
            "Motion ability",
            "Notes"
        ]
    );
    assert_eq!(printer["pages"][3]["per"], "extruder");
    // The reference's own words, and what it says the options are.
    let options = &filament["options"];
    assert_eq!(options["nozzle_temperature"]["label"], "Other layers");
    assert_eq!(options["nozzle_temperature"]["unit"], "℃");
    assert_eq!(options["filament_retraction_length"]["override"], "printer");
    assert_eq!(options["filament_ironing_flow"]["override"], "process");
    assert_eq!(printer["options"]["machine_start_gcode"]["code"], true);
    assert_eq!(
        printer["options"]["machine_max_speed_x"]["label"],
        "Maximum speed X"
    );
    assert_eq!(printer["options"]["printable_area"]["widget"], true);
    // Every option the pages name is described and is one the reference's
    // defaults table knows, but the tab's own count of extruders.
    for pages in [&filament, &printer] {
        let mut named = BTreeSet::new();
        for page in pages["pages"].as_array().unwrap() {
            for group in page["groups"].as_array().unwrap() {
                for line in group["lines"].as_array().unwrap() {
                    for key in line["keys"].as_array().unwrap() {
                        let key = key.as_str().unwrap();
                        assert!(named.insert(key), "{key} is on two lines");
                        assert!(pages["options"].get(key).is_some(), "{key}");
                        // The reference's own table has no default for
                        // an option that may be "nil" and few others.
                        if pages["options"][key].get("default").is_some() {
                            assert!(edge_config::reference_knows(key), "{key}");
                        }
                    }
                }
            }
        }
        assert_eq!(named.len(), pages["options"].as_object().unwrap().len());
    }
}

#[test]
fn a_filaments_value_is_that_filaments_alone_and_reaches_the_gcode() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let filaments = ask(&session, "project", Value::Null)["filament_count"]
        .as_u64()
        .unwrap();
    assert_eq!(filaments, 2);
    // A filament the project does not have is refused.
    let missing = refused(
        &session,
        "settings",
        json!({ "kind": "filament", "filament": filaments + 2 }),
    );
    assert!(missing.contains("no filament"), "{missing}");
    let first = ask(
        &session,
        "settings",
        json!({ "kind": "filament", "filament": 1 }),
    );
    assert_eq!(first["kind"], "filament");
    assert_eq!(first["filament"], 1);
    assert_eq!(first["set"], json!({}));
    let temperature = first["values"]["nozzle_temperature"]
        .as_str()
        .unwrap()
        .to_owned();
    let flow = first["values"]["filament_flow_ratio"]
        .as_str()
        .unwrap()
        .to_owned();

    // Filament 1's own: set, counted on its page, and nobody else's.
    let set = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "filament_flow_ratio", "value": "0.91" }),
    );
    assert_eq!(set["set"], json!({ "filament_flow_ratio": "0.91" }));
    assert_eq!(set["counts"]["Filament"], 1);
    assert_eq!(set["values"]["filament_flow_ratio"], flow);
    let fan = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "fan_max_speed", "value": 60 }),
    );
    assert_eq!(fan["counts"]["Cooling"], 1);
    let project = ask(&session, "project", Value::Null);
    assert_eq!(project["dirty"], true);
    assert_eq!(
        project["choices"]["filament_over"],
        json!([{ "filament_flow_ratio": "0.91", "fan_max_speed": "60" }])
    );
    // Filament 2's temperature is filament 2's.
    let second = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 2, "key": "nozzle_temperature", "value": 245 }),
    )
    .clone();
    let shown_first = ask(
        &session,
        "settings",
        json!({ "kind": "filament", "filament": 1 }),
    );
    assert_eq!(shown_first["values"]["nozzle_temperature"], temperature);
    assert_eq!(shown_first["set"].get("nozzle_temperature"), None);
    assert_eq!(second["set"], json!({ "nozzle_temperature": "245" }));
    let now = settled(&session);
    let temperatures = now.texts("nozzle_temperature").unwrap();
    assert_eq!(temperatures[0], temperature);
    assert_eq!(temperatures[1], "245");
    assert_eq!(now.texts("filament_flow_ratio").unwrap()[0], "0.91");
    assert_ne!(now.texts("filament_flow_ratio").unwrap()[1], "0.91");

    // In the G-code: the settings' list, and filament 2's temperature in
    // the moves themselves (the model prints in filament 2).
    let made = gcode(&session, id, "filament");
    assert!(
        listed(&made, "nozzle_temperature").starts_with(&format!("{temperature},245")),
        "{}",
        listed(&made, "nozzle_temperature")
    );
    assert!(listed(&made, "filament_flow_ratio").starts_with("0.91,"));
    assert!(listed(&made, "fan_max_speed").starts_with("60,"));
    assert!(made.contains(" S245"), "filament 2 is brought to 245 °C");

    // Given back: filament 1's, then all of filament 2's.
    let back = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "reset": true }),
    );
    assert_eq!(back["set"], json!({}));
    let back = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 2, "key": "nozzle_temperature", "value": null }),
    );
    assert_eq!(back["changed"], 0);
    let project = ask(&session, "project", Value::Null);
    assert_eq!(project["choices"]["filament_over"], json!([]));
}

#[test]
fn a_printers_value_and_an_extruders_reach_the_gcode() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let printer = ask(&session, "settings", json!({ "kind": "printer" }));
    assert_eq!(printer["extruders"], 4);
    assert_eq!(
        printer["pages"],
        json!([
            "Basic information",
            "Machine G-code",
            "Multimaterial",
            "Extruder 1",
            "Extruder 2",
            "Extruder 3",
            "Extruder 4",
            "Motion ability",
            "Notes"
        ])
    );
    // The U1 is Klipper's: "Motion ability" is shown.
    assert_eq!(printer["away"], json!([]));
    assert_eq!(printer["values"]["retraction_length#1"], "0.8");
    assert_eq!(printer["values"]["extruders_count"], "4");
    assert!(printer["fixed"]["printable_area"].is_string());
    let start = printer["values"]["machine_start_gcode"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(start.contains('\n'), "{start:?}");

    // Extruder 2's retraction, extruder 2's alone. The model prints in
    // filament 2, on extruder 2; its filament's own retraction is turned
    // off so the printer's is what it retracts by.
    let set = ask(
        &session,
        "settings_set",
        json!({ "kind": "printer", "key": "retraction_length#1", "value": "2.5" }),
    );
    assert_eq!(set["counts"]["Extruder 2"], 1);
    assert_eq!(set["counts"]["Extruder 1"], 0);
    ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 2, "key": "filament_retraction_length", "value": "nil" }),
    );
    let marked = format!("{start}\n; set on the printer's page");
    ask(
        &session,
        "settings_set",
        json!({ "kind": "printer", "key": "machine_start_gcode", "value": marked }),
    );
    let limit = ask(
        &session,
        "settings_set",
        json!({ "kind": "printer", "key": "machine_max_speed_z", "value": "15" }),
    );
    assert_eq!(limit["counts"]["Motion ability"], 1);
    let now = settled(&session);
    assert_eq!(
        now.texts("retraction_length").unwrap(),
        ["0.8", "2.5", "0.8", "0.8"]
    );
    // Of a limit, the normal mode's; the silent one stays.
    let speeds = now.texts("machine_max_speed_z").unwrap();
    assert_eq!(speeds[0], "15");
    assert_eq!(speeds.len(), 2);

    let made = gcode(&session, id, "printer");
    assert!(made.contains("; set on the printer's page"));
    assert!(listed(&made, "retraction_length").starts_with("0.8,2.5,"));
    assert!(made.contains("G1 E-2.5"), "extruder 2 retracts 2.5 mm");
    assert!(listed(&made, "machine_max_speed_z").starts_with("15,"));

    // What is refused: another extruder than the printer has, an option
    // of one extruder named without it, one set in a dialog of the
    // reference's own, a value out of range.
    assert!(
        refused(
            &session,
            "settings_set",
            json!({ "kind": "printer", "key": "retraction_length#7", "value": 1 })
        )
        .contains("no extruder 8")
    );
    assert!(
        refused(
            &session,
            "settings_set",
            json!({ "kind": "printer", "key": "retraction_length", "value": 1 })
        )
        .contains("an extruder's own")
    );
    assert!(
        refused(
            &session,
            "settings_set",
            json!({ "kind": "printer", "key": "printable_area", "value": "0x0" })
        )
        .contains("cannot be changed here")
    );
    assert!(
        refused(
            &session,
            "settings_set",
            json!({ "kind": "printer", "key": "machine_max_speed_z", "value": -1 })
        )
        .contains("out of range")
    );
    assert!(
        refused(
            &session,
            "settings_set",
            json!({ "kind": "printer", "key": "extruder_offset#0", "value": "a" })
        )
        .contains("XxY")
    );

    // Kept through a change of printer preset, as the process's are.
    let other = ask(
        &session,
        "project_set",
        json!({ "machine": "Snapmaker U1 (0.6 nozzle)" }),
    );
    assert!(
        other["choices"]["machine"]
            .as_str()
            .unwrap()
            .contains("0.6")
    );
    assert_eq!(
        other["choices"]["printer_over"]["retraction_length#1"],
        "2.5"
    );
    let all = ask(
        &session,
        "settings_set",
        json!({ "kind": "printer", "reset": true }),
    );
    assert_eq!(all["changed"], 0);
}

#[test]
fn an_override_is_turned_on_and_off_and_falls_back_to_the_printer() {
    let session = Arc::new(Session::new(None));
    on_presets(&session);
    let shown = ask(
        &session,
        "settings",
        json!({ "kind": "filament", "filament": 1 }),
    );
    // Off, it stands for the printer's value for this filament's extruder.
    assert_eq!(shown["fallback"]["filament_z_hop"], "0.4");
    // On, with a value; off again with "nil".
    let on = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "filament_z_hop", "value": "0.6" }),
    );
    assert_eq!(on["set"]["filament_z_hop"], "0.6");
    assert_eq!(settled(&session).texts("filament_z_hop").unwrap()[0], "0.6");
    let preset = &shown["values"]["filament_z_hop"];
    let off = ask(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "filament_z_hop", "value": "nil" }),
    );
    if preset == "nil" {
        assert_eq!(off["set"], json!({}));
    } else {
        assert_eq!(off["set"]["filament_z_hop"], "nil");
    }
    // "nil" is for an override only.
    let not = refused(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "nozzle_temperature", "value": "nil" }),
    );
    assert!(not.contains("Invalid numeric"), "{not}");
    // A setting of the preset's own, not a filament's, is not set here.
    let own = refused(
        &session,
        "settings_set",
        json!({ "kind": "filament", "filament": 1, "key": "compatible_printers_condition", "value": "x" }),
    );
    assert!(own.contains("cannot be changed here"), "{own}");
}

#[test]
fn the_rules_and_the_engine_answer_for_filament_and_printer() {
    let session = Arc::new(Session::new(None));
    on_presets(&session);
    let filament = ask(
        &session,
        "settings",
        json!({ "kind": "filament", "filament": 1 }),
    );
    let has = |answer: &Value, list: &str, key: &str| {
        answer[list]
            .as_array()
            .unwrap()
            .iter()
            .any(|listed| listed == key)
    };
    // The U1's plates, named its way.
    assert_eq!(
        filament["labels"]["supertack_plate_temp_initial_layer"],
        "Cool Steel Plate"
    );
    assert!(has(&filament, "hidden", "eng_plate_temp"));
    assert!(!has(&filament, "hidden", "textured_plate_temp"));
    // Read: the temperatures, flow, fans and price; not read: the notes.
    for key in [
        "nozzle_temperature",
        "filament_flow_ratio",
        "fan_max_speed",
        "filament_cost",
    ] {
        assert!(!has(&filament, "unread", key), "{key} is followed");
    }
    // Of no print: no mark. Nor on what this plate has no use for, which
    // says when it counts.
    assert!(!has(&filament, "unread", "filament_notes"));
    assert!(!has(&filament, "unread", "eng_plate_temp"));
    assert_eq!(
        filament["when"]["eng_plate_temp"],
        "Used when this plate is the bed type chosen."
    );
    assert_eq!(filament["unread"], json!([]));
    let printer = ask(&session, "settings", json!({ "kind": "printer" }));
    for key in ["machine_start_gcode", "retraction_length#0", "z_hop#2"] {
        assert!(!has(&printer, "unread", key), "{key} is followed");
    }
    // Retracting, extruder 1's lift settings are open.
    assert!(!has(&printer, "off", "z_hop#0"));
}

#[test]
fn the_flow_tables_edited_here_reach_the_print() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let table = |more: Value| {
        let mut args = json!({ "project": id, "filament": 2 });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        ask(&session, "flow_table", args)
    };
    let set = |kind: &str, key: &str, value: &Value| {
        let args =
            json!({ "project": id, "filament": 2, "kind": kind, "key": key, "value": value });
        ask(&session, "settings_set", args)
    };
    // The filament's own limit until there is a table.
    let first = table(json!({}));
    assert_eq!(
        (&first["own"], &first["value"]),
        (&json!(false), &json!(""))
    );
    set(
        "filament",
        "filament_adaptive_volumetric_speed",
        &json!("1"),
    );
    let slow = table(json!({ "edit": { "row": 0, "column": "flow", "value": "1.5" } }));
    assert_eq!(slow["rows"][0][1], "1.5");
    let before = gcode(&session, id, "table-before");
    set("filament", "filament_adaptive_flow_table", &slow["value"]);
    let after = table(json!({}));
    assert_eq!(
        (&after["own"], &after["value"]),
        (&json!(true), &slow["value"])
    );
    let limited = gcode(&session, id, "table-after");
    let time = |text: &str| {
        listed(text, "filament_adaptive_flow_table").contains(slow["value"].as_str().unwrap())
    };
    assert!(!time(&before) && time(&limited));
    assert_ne!(moves(&before), moves(&limited));

    // One that cannot be read is said to be left out, until it is edited.
    assert_eq!(after["unread"], Value::Null);
    set("filament", "filament_adaptive_flow_table", &json!("0.2:9"));
    let odd = table(json!({}));
    assert_eq!(
        odd["unread"],
        "This table cannot be read and is not used: \"0.2:9\""
    );
    assert_eq!((&odd["own"], &odd["rows"]), (&json!(false), &first["rows"]));
    set("filament", "filament_adaptive_flow_table", &slow["value"]);

    // The curve: set, and taken away whole, which lays every line in full.
    set(
        "process",
        "small_area_infill_flow_compensation",
        &json!("1"),
    );
    let curve = |args: Value| ask(&session, "flow_curve", args)["value"].clone();
    let mut texts = Vec::new();
    for value in [
        curve(json!({ "value": "", "add": 0 })),
        curve(json!({ "value": "0,0.2\n30,1" })),
        json!(""),
    ] {
        set(
            "process",
            "small_area_infill_flow_compensation_model",
            &value,
        );
        texts.push(moves(&gcode(&session, id, "curve")).to_vec());
    }
    assert!(texts[0] != texts[1] && texts[1] != texts[2]);
    assert_eq!(texts[2], moves(&limited));
}

/// "Values per nozzle" is typed as its text, is not marked as not followed,
/// and holds on the nozzle it names.
#[test]
fn a_filaments_values_for_a_nozzle_reach_the_print() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = |value: &str| {
        let args = json!({ "project": id, "kind": "filament", "filament": 2,
            "key": "filament_nozzle_variants", "value": value });
        ask(&session, "settings_set", args)
    };
    let heats = |text: &str| text.lines().any(|line| line.contains(" S233 T1"));
    let answer = set("T2: nozzle_temperature=233 | 0.6: nozzle_temperature=199");
    let unread = answer["unread"].as_array().unwrap();
    assert!(!unread.iter().any(|key| key == "filament_nozzle_variants"));
    assert!(heats(&gcode(&session, id, "nozzle-values")));
    set("T1: nozzle_temperature=233");
    assert!(!heats(&gcode(&session, id, "nozzle-values")));
}

/// A filament's own retraction, set over its preset, is in the project
/// saved and there again when it is opened.
#[test]
fn a_filaments_overrides_are_in_the_project_saved() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = json!({ "project": id, "kind": "filament", "filament": 2,
        "key": "filament_retraction_length", "value": "1.3" });
    ask(&session, "settings_set", set);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("own.3mf");
    let saved = ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path }),
    );
    assert_eq!(saved["saved"], true);
    ask(
        &session,
        "project_close",
        json!({ "id": id, "discard": true }),
    );
    let id = ask(&session, "project_open", json!({ "path": path }))["id"].clone();
    let shown = |filament: usize| {
        let args = json!({ "project": id, "kind": "filament", "filament": filament });
        ask(&session, "settings", args)["values"]["filament_retraction_length"].clone()
    };
    assert_eq!(shown(2), "1.3");
    assert_ne!(shown(1), "1.3");
}

/// Typed with a nozzle size or flow picked over the pages, it holds on
/// such a nozzle and on no other.
#[test]
fn a_value_typed_for_a_size_or_a_flow_reaches_the_print_on_such_a_nozzle() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = |flow: &str, size: Value, value: Value| {
        let args = json!({ "project": id, "kind": "filament", "filament": 2, "flow": flow,
            "size": size, "key": "nozzle_temperature", "value": value });
        let answer = ask(&session, "settings_set", args);
        assert!(answer["question"].is_null(), "{answer}");
    };
    let heats = || {
        let text = gcode(&session, id, "typed-values");
        text.lines().any(|line| line.contains(" S251 T1"))
    };
    for (flow, size, holds) in [
        ("both", json!(0.6), false),
        ("both", json!(0.4), true),
        ("high_flow", Value::Null, false),
        ("standard", Value::Null, true),
    ] {
        set(flow, size.clone(), json!(251));
        assert_eq!(heats(), holds, "{flow} {size}");
        set(flow, size, Value::Null);
        assert!(!heats(), "given back");
    }
    // Saved and opened again, it is still that nozzle's.
    set("both", json!(0.4), json!(251));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.3mf");
    let saved = json!({ "project": id, "path": path });
    assert_eq!(ask(&session, "project_save", saved)["saved"], true);
    let gone = json!({ "id": id, "discard": true });
    ask(&session, "project_close", gone);
    let opened = ask(&session, "project_open", json!({ "path": path }));
    let id = opened["id"].as_u64().unwrap();
    assert!(gcode(&session, id, "opened").contains(" S251 T1"));
}

/// An excluded bed area that says nothing is refused, and the old one kept.
#[test]
fn an_excluded_bed_area_that_crosses_itself_is_not_taken() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let call = |value: &str| {
        let args = json!({ "project": id, "kind": "printer", "key": "bed_exclude_area",
            "value": value });
        session.call("settings_set", &args)
    };
    let strip = "0x0,6x0,6x100,0x100";
    assert_eq!(call(strip).unwrap()["set"]["bed_exclude_area"], strip);
    let refused = call("0x0,6x0,1x100,6x100").unwrap_err();
    assert!(
        refused.starts_with("The excluded bed area is invalid"),
        "{refused}"
    );
    let now = ask(
        &session,
        "settings",
        json!({ "project": id, "kind": "printer" }),
    );
    assert_eq!(now["set"]["bed_exclude_area"], strip);
}

/// Nor one a project comes with: it is let go of, and the person told.
#[test]
fn a_projects_excluded_bed_area_that_crosses_itself_is_removed_and_said() {
    let dir = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let good = dir.path().join("good.3mf");
    let strip = json!({ "project": id, "kind": "printer", "key": "bed_exclude_area",
        "value": "0x0,6x0,6x100,0x100" });
    ask(&session, "settings_set", strip);
    let save = json!({ "project": id, "path": good, "accept": true });
    ask(&session, "project_save", save);
    // The same file with two corners changed about.
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&good).unwrap()).unwrap();
    let crossed = dir.path().join("crossed.3mf");
    let mut out = zip::ZipWriter::new(std::fs::File::create(&crossed).unwrap());
    let mut changed = 0;
    for at in 0..archive.len() {
        let mut entry = archive.by_index(at).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        let name = entry.name().unwrap().into_owned();
        if name.ends_with("project_settings.config") {
            let mut own: Value = serde_json::from_slice(&bytes).unwrap();
            own["bed_exclude_area"] = json!(["0x0", "6x0", "1x100", "6x100"]);
            bytes = serde_json::to_vec(&own).unwrap();
            changed += 1;
        }
        let plain = zip::write::SimpleFileOptions::default();
        out.start_file(name, plain).unwrap();
        std::io::Write::write_all(&mut out, &bytes).unwrap();
    }
    out.finish().unwrap();
    assert_eq!(changed, 1);

    let open = |path: &Path| {
        let copy = path.with_extension("copy.3mf");
        std::fs::copy(path, &copy).unwrap();
        ask(&session, "project_open", json!({ "path": copy }))
    };
    let area = |opened: &Value| {
        let asked = json!({ "project": opened["id"], "kind": "printer" });
        let page = ask(&session, "settings", asked);
        let set = page["set"]["bed_exclude_area"].clone();
        if set.is_null() {
            page["values"]["bed_exclude_area"].clone()
        } else {
            set
        }
    };
    let opened = open(&good);
    assert_eq!(opened["notice"], Value::Null);
    assert_eq!(area(&opened), "0x0,6x0,6x100,0x100");
    let opened = open(&crossed);
    let said = opened["notice"]["text"].as_str().unwrap();
    assert!(
        said.starts_with("The excluded bed area is invalid."),
        "{said}"
    );
    assert!(said.contains("The invalid area has been removed"), "{said}");
    assert_eq!(area(&opened), "0x0");
}

/// The lines that lay plastic or travel.
fn moves(gcode: &str) -> Vec<String> {
    (gcode.lines())
        .filter(|line| line.starts_with("G1 "))
        .map(str::to_owned)
        .collect()
}

/// A G-code the engine would stop at is kept, with the reason, and may be
/// mended or emptied.
#[test]
fn a_gcode_is_kept_as_it_is_typed() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = |value: Value| {
        ask(
            &session,
            "settings_set",
            json!({ "project": id, "kind": "printer", "key": "machine_start_gcode", "value": value }),
        )
    };
    let wrong = set("G28 ; {temprature}".into());
    assert_eq!(wrong["set"]["machine_start_gcode"], "G28 ; {temprature}");
    let why = wrong["refused"].as_str().unwrap();
    assert!(why.contains("temprature"), "{why}");
    let mended = set("G28 ; {layer_height}".into());
    assert_eq!(mended["refused"], Value::Null);
    let empty = set("".into());
    assert_eq!(empty["set"]["machine_start_gcode"], "");
    assert_eq!(
        settled(&session).text("machine_start_gcode"),
        Some(""),
        "an empty G-code stands over the preset's"
    );
    let own = set(Value::Null);
    assert_eq!(own["set"], json!({}));
}

/// What is typed on a filament's or a printer's page is looked at before
/// it is kept: a notice first, then the value with what it brings.
#[test]
fn a_filaments_value_is_looked_at_as_it_is_typed() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = |key: &str, value: &str, answers: Value| {
        let args = json!({
            "project": id, "kind": "filament", "filament": 1, "key": key, "value": value,
            "answers": answers,
        });
        ask(&session, "settings_set", args)
    };
    let shown = |key: &str| {
        let args = json!({ "project": id, "kind": "filament", "filament": 1 });
        ask(&session, "settings", args)["set"][key].clone()
    };
    let told = set("nozzle_temperature", "350", json!([]));
    assert!(told["question"]["no"].is_null(), "{told}");
    assert!(shown("nozzle_temperature").is_null(), "nothing yet");
    set("nozzle_temperature", "350", json!(["yes"]));
    assert_eq!(shown("nozzle_temperature"), "350");
    // The same value once more says nothing.
    assert!(set("nozzle_temperature", "350", json!([]))["question"].is_null());
    set("filament_max_volumetric_speed", "0.1", json!(["yes"]));
    assert_eq!(shown("filament_max_volumetric_speed"), "0.5");
    let told = set(
        "adaptive_pressure_advance_model",
        "0.04,3,3000\n0.03,3",
        json!([]),
    );
    let text = told["question"]["text"].as_str().unwrap();
    assert!(text.contains("Line 2: must contain exactly 3"), "{text}");
}

/// Another tool to level the bed with is nothing while the start G-code
/// levels with the first one: the person is asked, and Yes puts the
/// vendors' in its place.
#[test]
fn a_tool_that_levels_the_bed_offers_the_start_gcode_it_needs() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let set = |key: &str, value: Value, answers: Value| {
        let args = json!({
            "project": id, "kind": "printer", "key": key, "value": value, "answers": answers,
        });
        ask(&session, "settings_set", args)
    };
    let shown = || {
        let args = json!({ "project": id, "kind": "printer" });
        ask(&session, "settings", args)["set"].clone()
    };
    // The installed start G-code uses the tool.
    assert!(set("bed_leveling_tool", "2".into(), json!([]))["question"].is_null());
    set("bed_leveling_tool", Value::Null, json!([]));
    set("machine_start_gcode", "G28 ; mine".into(), json!([]));
    let asked = set("bed_leveling_tool", "2".into(), json!([]));
    let text = asked["question"]["text"].as_str().unwrap();
    assert!(text.contains(MACHINE) && text.contains("your edits to it are lost"));
    assert!(shown()["bed_leveling_tool"].is_null(), "nothing yet");
    set("bed_leveling_tool", "2".into(), json!(["no"]));
    assert_eq!(shown()["machine_start_gcode"], "G28 ; mine");
    assert_eq!(shown()["bed_leveling_tool"], "2");
    set("bed_leveling_tool", "3".into(), json!(["yes"]));
    assert!(shown()["machine_start_gcode"].is_null(), "the vendors'");
    assert_eq!(shown()["bed_leveling_tool"], "3");
}

/// The prime tower of a Bambu Lab printer is put to Bambu Studio's
/// defaults in one go, the changes named first.
#[test]
fn a_prime_tower_takes_bambu_studios_defaults() {
    let session = Arc::new(Session::new(None));
    let id = on_presets(&session);
    let pages = || ask(&session, "process", json!({ "project": id }));
    assert_eq!(pages()["bambu_tower"], false, "a Snapmaker");
    let machine = "Bambu Lab P1S 0.4 nozzle";
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": "BBL", "machine": machine }),
    );
    let (process, filament) = (&presets["processes"][0], &presets["filaments"][0]);
    ask(
        &session,
        "project_set",
        json!({
            "project": id, "source": "presets", "vendor": "BBL", "machine": machine,
            "process": process, "filaments": [filament, filament], "initial": true,
        }),
    );
    let set = |key: &str, value: Value| {
        let args = json!({ "project": id, "key": key, "value": value, "answers": ["yes", "yes"] });
        ask(&session, "process_set", args)
    };
    set("enable_prime_tower", true.into());
    set("prime_tower_width", 50.into());
    set("wipe_tower_wall_type", "rectangle".into());
    assert_eq!(pages()["bambu_tower"], true);
    let defaults = |answers: Value| {
        ask(
            &session,
            "tower_defaults",
            json!({ "project": id, "answers": answers }),
        )
    };
    let asked = defaults(json!([]));
    let text = asked["question"]["text"].as_str().unwrap();
    assert!(text.contains(process.as_str().unwrap()), "{text}");
    assert!(text.contains("- Width: 50 mm -> "), "{text}");
    assert!(text.contains("- Wall type: Rectangle -> Rib"), "{text}");
    assert!(text.contains("Wall type becomes Rib"), "{text}");
    defaults(json!(["no"]));
    assert_eq!(pages()["set"]["prime_tower_width"], "50");
    defaults(json!(["yes"]));
    let now = pages();
    assert!(now["set"]["prime_tower_width"].is_null(), "the preset's");
    assert_eq!(now["values"]["wipe_tower_wall_type"], "rib");
    assert!(now["set"]["wipe_tower_wall_type"].is_null());
    let said = defaults(json!([]))["told"]["text"].clone();
    assert_eq!(said, "The prime tower already uses Bambu's defaults.");
}
