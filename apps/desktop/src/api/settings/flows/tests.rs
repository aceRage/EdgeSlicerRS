//! Which place of a process's lists a nozzle flow is, for the layouts the
//! reference ships, and the values set, kept, given back and saved apart.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use edge_config::Settings;
use serde_json::{Value, json};

use super::{Flow, Layout, Place};
use crate::api::Session;

fn layout(json: Value) -> (Layout, Settings) {
    let settings = Settings::from_json(&json.to_string()).unwrap();
    (Layout::of(&settings), settings)
}

fn at(layout: &Layout, size: usize, nozzle: usize, flow: Flow) -> Option<usize> {
    layout.at(size, Place { nozzle, flow })
}

#[test]
fn a_place_is_the_references_by_flow_and_nozzle() {
    use Flow::{High, Standard};
    // The U1's: named outright.
    let (u1, _) = layout(json!({ "process_flow_support": ["standard", "high_flow"] }));
    assert!(u1.holds("outer_wall_speed"));
    assert!(!u1.holds("slow_down_layers"), "read once for the print");
    assert!(!u1.holds("wall_loops"));
    assert_eq!(at(&u1, 2, 0, Standard), Some(0));
    assert_eq!(at(&u1, 2, 0, High), Some(1));
    assert_eq!(at(&u1, 2, 1, Standard), None);
    // In the order the process names them.
    let (turned, _) = layout(json!({ "process_flow_support": ["high_flow", "standard"] }));
    assert_eq!(at(&turned, 2, 0, High), Some(0));
    assert_eq!(at(&turned, 2, 0, Standard), Some(1));

    // The H2D's seven: the first two, whichever nozzle prints.
    let h2d = json!({
        "print_extruder_id": ["1", "1", "1", "2", "2", "2", "2"],
        "print_extruder_variant": [
            "Direct Drive Standard", "Direct Drive High Flow", "Direct Drive E3D High Flow",
            "Direct Drive Standard", "Direct Drive High Flow", "Direct Drive TPU High Flow",
            "Direct Drive E3D High Flow",
        ],
    });
    let (shared, _) = layout(h2d.clone());
    assert_eq!(shared.nozzles(), 0);
    assert_eq!(at(&shared, 7, 0, Standard), Some(0));
    assert_eq!(at(&shared, 7, 0, High), Some(1));
    // With values for each nozzle, its own.
    let mut split = h2d;
    split["process_extruder_values"] = json!("1");
    let (split, _) = layout(split);
    assert_eq!(split.nozzles(), 2);
    let places = |size| {
        [(0, Standard), (0, High), (1, Standard), (1, High)]
            .map(|(nozzle, flow)| at(&split, size, nozzle, flow))
    };
    assert_eq!(places(7), [Some(0), Some(1), Some(3), Some(4)]);
    // A list of another length has a value for each flow alone.
    assert_eq!(places(2), [Some(0), Some(1), None, None]);

    // The X2D's second extruder is a Bowden one.
    let (x2d, _) = layout(json!({
        "process_extruder_values": "1",
        "print_extruder_id": ["1", "1", "2", "2"],
        "print_extruder_variant": [
            "Direct Drive Standard", "Direct Drive High Flow", "Bowden Standard", "Bowden High Flow",
        ],
    }));
    assert_eq!(at(&x2d, 4, 1, High), Some(3));

    // One flow: nothing to tell apart (an A2L's second place is TPU's).
    for one in [
        json!({}),
        json!({ "process_flow_support": ["standard"] }),
        json!({ "print_extruder_variant": ["Direct Drive Standard", "Direct Drive TPU285"] }),
        json!({ "print_extruder_variant": ["Direct Drive Standard", "Direct Drive E3D High Flow"] }),
    ] {
        assert!(!layout(one.clone()).0.apart(), "{one}");
    }
    // The default says nothing: the names do.
    let (named, _) = layout(json!({
        "process_flow_support": ["standard"],
        "print_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow"],
    }));
    assert_eq!(at(&named, 2, 0, High), Some(1));
}

#[test]
fn every_place_is_the_one_the_engine_reads() {
    // The pages' place against the engine's, filament by filament.
    let variants = [
        "Direct Drive Standard",
        "Direct Drive High Flow",
        "Direct Drive E3D High Flow",
        "Direct Drive Standard",
        "Direct Drive High Flow",
        "Direct Drive TPU High Flow",
        "Direct Drive E3D High Flow",
    ];
    for split in ["0", "1"] {
        let (layout, settings) = layout(json!({
            "process_flow_support": ["standard", "high_flow"],
            "process_extruder_values": split,
            "print_extruder_id": ["1", "1", "1", "2", "2", "2", "2"],
            "print_extruder_variant": variants,
            "nozzle_diameter": ["0.4", "0.4"],
            "extruder_variant_list": vec!["Direct Drive Standard,Direct Drive High Flow"; 2],
            "filament_diameter": ["1.75", "1.75", "1.75", "1.75"],
            "filament_map": ["1", "2", "1", "2"],
            "filament_volume_type": ["standard", "standard", "high_flow", "high_flow"],
        }));
        for filament in 0..4 {
            let nozzle = if split == "1" { filament % 2 } else { 0 };
            let flow = if filament < 2 {
                Flow::Standard
            } else {
                Flow::High
            };
            assert_eq!(
                at(&layout, 7, nozzle, flow),
                Some(super::process_entry(&settings, 7, filament)),
                "filament {filament}, split {split}"
            );
        }
    }
}

// ---- through the session ----

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    session
        .call(name, &args)
        .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

const U1: (&str, &str) = ("Snapmaker", "Snapmaker U1");
const H2D: (&str, &str) = ("BBL", "Bambu Lab H2D");
const X1C: (&str, &str) = ("BBL", "Bambu Lab X1 Carbon");
const A1: (&str, &str) = ("BBL", "Bambu Lab A1");

fn session(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    ask(
        &session,
        "set_profiles",
        json!({ "dir": reference("resources/profiles") }),
    );
    let models: Vec<Value> = [U1, H2D, X1C, A1]
        .iter()
        .map(|(vendor, model)| json!({ "vendor": vendor, "model": model }))
        .collect();
    ask(&session, "printers_save", json!({ "models": models }));
    session
}

fn on(session: &Arc<Session>, (vendor, model): (&str, &str)) -> u64 {
    let id = ask(session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    select(session, id, (vendor, model));
    id
}

fn select(session: &Arc<Session>, id: u64, (vendor, model): (&str, &str)) {
    ask(
        session,
        "printer_select",
        json!({ "project": id, "vendor": vendor, "model": model }),
    );
}

fn set(session: &Arc<Session>, id: u64, flow: &str, key: &str, value: Value) -> Value {
    ask(
        session,
        "process_set",
        json!({ "project": id, "flow": flow, "key": key, "value": value }),
    )
}

/// What a slice is given for a process setting.
fn sliced_with(session: &Arc<Session>, id: u64, key: &str) -> Vec<String> {
    let (choices, file) = {
        let state = crate::api::lock(&session.state);
        let project = &state.projects[state.target(&json!({ "project": id })).unwrap()];
        (project.choices.clone(), project.file.clone())
    };
    let basis = session.basis(&choices, file.as_deref()).unwrap();
    let over = super::super::overrides(&choices, &basis);
    let settled = edge_engine::settled(&basis.chosen, &over, basis.project.as_deref()).unwrap();
    settled.texts(key).unwrap().to_vec()
}

#[test]
fn a_value_for_one_flow_leaves_the_others_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    let view = |flow: &str| ask(&session, "process", json!({ "project": id, "flow": flow }));
    let was = sliced_with(&session, id, "outer_wall_speed");
    assert_eq!(&was[..2], ["200", "500"]);
    assert_eq!(view("standard")["values"]["outer_wall_speed"], "200");
    assert_eq!(view("high_flow")["values"]["outer_wall_speed"], "500");

    let high = set(&session, id, "high_flow", "outer_wall_speed", json!(321));
    assert_eq!(high["set"], json!({ "outer_wall_speed": "321" }));
    assert_eq!(
        (&high["changed"], &high["counts"]["Speed"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(high["flows"]["flows"][0]["changed"], false);
    assert_eq!(high["flows"]["flows"][1]["changed"], true);
    let mut now = was.clone();
    now[1] = "321".into();
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), now);
    // The other flow's view: nothing set there, but the page is counted.
    let standard = view("standard");
    assert_eq!(standard["set"], json!({}));
    assert_eq!(standard["counts"]["Speed"], 1);

    // Both at once, then one given back alone.
    set(&session, id, "both", "outer_wall_speed", json!(111));
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        ["111", "111"]
    );
    set(&session, id, "standard", "outer_wall_speed", Value::Null);
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        ["200", "111"]
    );
    // Set to the preset's own value, it is the preset's.
    let back = set(&session, id, "high_flow", "outer_wall_speed", json!(500));
    assert_eq!((&back["set"], &back["changed"]), (&json!({}), &json!(0)));
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), was);

    // What is read once for the print is one value, whichever is shown.
    let slow = set(&session, id, "high_flow", "slow_down_layers", json!(3));
    assert_eq!(slow["set"]["slow_down_layers"], "3");
    assert_eq!(view("standard")["set"]["slow_down_layers"], "3");
    assert_eq!(sliced_with(&session, id, "slow_down_layers")[0], "3");
}

#[test]
fn which_filaments_read_a_flow_follows_the_nozzles() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    let readers = || {
        let answer = ask(&session, "process", json!({ "project": id }));
        let of = |flow: usize| answer["flows"]["flows"][flow]["filaments"].clone();
        (of(0), of(1))
    };
    let nozzle = |args: Value| {
        let mut all = json!({ "project": id, "nozzle": 1 });
        for (key, value) in args.as_object().unwrap() {
            all[key] = value.clone();
        }
        ask(&session, "nozzle_set", all);
    };
    // Asked before and after each change: an answer kept from before it
    // would name the wrong flow.
    assert_eq!(readers(), (json!([1]), json!([])));
    nozzle(json!({ "flow": "High Flow" }));
    assert_eq!(readers(), (json!([]), json!([1])));
    // On a nozzle of another size the process is that size's, not this.
    nozzle(json!({ "size": 0.6 }));
    assert_eq!(readers(), (json!([]), json!([])));
    nozzle(json!({ "size": 0.4, "flow": "Standard" }));
    assert_eq!(readers(), (json!([1]), json!([])));
}

/// A Bambu process names its flows by its slots only; a slice with the
/// preset derives them, and so does what the page says.
#[test]
fn a_bambu_filament_at_high_flow_reads_the_high_flow_values() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, H2D);
    let readers = || {
        let answer = ask(&session, "process", json!({ "project": id }));
        let of = |flow: usize| answer["flows"]["flows"][flow]["filaments"].clone();
        (of(0), of(1))
    };
    for (nozzle, flow) in [(1, "Standard"), (2, "Standard")] {
        let args = json!({ "project": id, "nozzle": nozzle, "flow": flow });
        ask(&session, "nozzle_set", args);
    }
    assert_eq!(readers(), (json!([1]), json!([])));
    for nozzle in [1, 2] {
        let args = json!({ "project": id, "nozzle": nozzle, "flow": "High Flow" });
        ask(&session, "nozzle_set", args);
    }
    assert_eq!(readers(), (json!([]), json!([1])));
}

/// The saved project says the flows itself, so it is sliced the same when
/// it is opened again, by its own settings.
#[test]
fn a_saved_project_keeps_the_flow_its_filaments_print_with() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let model = reference("resources/handy_models/OrcaToleranceTest.stl");
    let id = ask(&session, "project_open", json!({ "path": model }))["id"]
        .as_u64()
        .unwrap();
    select(&session, id, H2D);
    for nozzle in [1, 2] {
        let args = json!({ "project": id, "nozzle": nozzle, "flow": "High Flow" });
        ask(&session, "nozzle_set", args);
    }
    set(&session, id, "high_flow", "outer_wall_speed", json!(61));
    let path = dir.path().join("flows.3mf");
    let saved = ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path }),
    );
    assert_eq!(saved["saved"], true, "{saved}");
    let again = Arc::new(Session::with_settings(None, None));
    let id = ask(&again, "project_open", json!({ "path": path }))["id"].clone();
    let view = ask(
        &again,
        "process",
        json!({ "project": id, "flow": "high_flow" }),
    );
    assert_eq!(view["values"]["outer_wall_speed"], "61");
    assert_eq!(view["flows"]["flows"][1]["filaments"], json!([1]));
}

#[test]
fn copying_makes_the_flows_alike() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    let fresh = ask(&session, "process", json!({ "project": id }));
    assert_eq!(fresh["flows"]["differ"], true);
    let copied = ask(
        &session,
        "process_set",
        json!({ "project": id, "flow": "both", "copy": "standard" }),
    );
    assert_eq!(copied["flows"]["differ"], false);
    assert_eq!(copied["flows"]["flow"], "both");
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        ["200", "200"]
    );
    // One value given back to the preset sets the flows apart: they are no
    // longer shown as one.
    set(&session, id, "both", "outer_wall_speed", json!(111));
    let apart = set(&session, id, "both", "outer_wall_speed", Value::Null);
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        ["200", "500"]
    );
    assert_eq!(apart["flows"]["differ"], true);
    assert_eq!(apart["flows"]["flow"], "standard");
    assert_eq!(apart["values"]["outer_wall_speed"], "200");
    let reset = ask(
        &session,
        "process_set",
        json!({ "project": id, "reset": true }),
    );
    assert_eq!(reset["flows"]["differ"], true);
}

#[test]
fn a_rule_goes_by_the_flow_shown() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    set(&session, id, "high_flow", "default_acceleration", json!(0));
    let off = |flow: &str| {
        let answer = ask(&session, "process", json!({ "project": id, "flow": flow }));
        let off = answer["off"].as_array().unwrap().clone();
        off.contains(&json!("outer_wall_acceleration"))
    };
    assert!(off("high_flow"));
    assert!(!off("standard"));
}

#[test]
fn what_is_set_goes_with_the_project_to_another_printer_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, H2D);
    let was = sliced_with(&session, id, "outer_wall_speed");
    assert_eq!(was.len(), 7);
    set(&session, id, "high_flow", "outer_wall_speed", json!(333));
    let mut now = was.clone();
    now[1] = "333".into();
    // The High flow place, not the E3D's nor the right extruder's.
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), now);
    select(&session, id, U1);
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        ["200", "333"]
    );
    // A printer without the flow: left out, and not counted.
    select(&session, id, A1);
    let plain = ask(&session, "process", json!({ "project": id }));
    if plain["flows"].is_null() {
        assert_eq!((&plain["set"], &plain["changed"]), (&json!({}), &json!(0)));
        assert!(!sliced_with(&session, id, "outer_wall_speed").contains(&"333".to_owned()));
    }
}

#[test]
fn a_saved_preset_and_project_hold_each_value_in_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    set(&session, id, "high_flow", "inner_wall_speed", json!(222));
    let listed = ask(
        &session,
        "preset_changes",
        json!({ "project": id, "kind": "process" }),
    );
    let row = &listed["pages"][0]["groups"][0]["rows"][0];
    assert_eq!(
        (&row["flow"], &row["new"], &listed["count"]),
        (&json!("High flow"), &json!("222"), &json!(1))
    );
    let now = sliced_with(&session, id, "inner_wall_speed");
    ask(
        &session,
        "preset_save",
        json!({ "project": id, "kind": "process", "name": "Flows" }),
    );
    let after = ask(
        &session,
        "process",
        json!({ "project": id, "flow": "high_flow" }),
    );
    assert_eq!(
        (&after["name"], &after["changed"]),
        (&json!("Flows"), &json!(0))
    );
    assert_eq!(after["values"]["inner_wall_speed"], "222");
    assert_eq!(sliced_with(&session, id, "inner_wall_speed"), now);
}
