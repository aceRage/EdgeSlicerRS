//! The nozzles set in a project: kept with the printer, saved with the
//! project, and what the G-code is laid with.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};

use super::{Held, Session, nozzle_text, summary};
use edge_config::variants::offers_high_flow;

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

fn session(dir: &Path) -> Arc<Session> {
    let session = Arc::new(Session::with_settings(None, Some(dir.to_owned())));
    ask(
        &session,
        "set_profiles",
        json!({ "dir": reference("resources/profiles") }),
    );
    let models: Vec<Value> = [U1, H2D, X1C]
        .iter()
        .map(|(vendor, model)| json!({ "vendor": vendor, "model": model }))
        .collect();
    ask(&session, "printers_save", json!({ "models": models }));
    session
}

fn select(session: &Arc<Session>, id: u64, (vendor, model): (&str, &str)) {
    ask(
        session,
        "printer_select",
        json!({ "project": id, "vendor": vendor, "model": model }),
    );
}

fn new_project(session: &Arc<Session>) -> u64 {
    ask(session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap()
}

fn shown(session: &Arc<Session>, id: u64) -> Value {
    ask(session, "settled", json!({ "project": id }))["nozzles"].clone()
}

/// One thing said of each tile.
fn tiles(session: &Arc<Session>, id: u64, key: &str) -> Vec<String> {
    (shown(session, id)["tiles"].as_array().unwrap().iter())
        .map(|tile| match &tile[key] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .collect()
}

fn set(session: &Arc<Session>, id: u64, nozzle: usize, size: &str, flow: &str) {
    ask(
        session,
        "nozzle_set",
        json!({ "project": id, "nozzle": nozzle, "size": size, "flow": flow }),
    );
}

/// The reference's own cases (tests/libslic3r/test_printer_section_layout.cpp
/// "Folded nozzle section: one line that tells the nozzles apart").
#[test]
fn the_nozzles_are_summed_up_in_one_line() {
    let one = |size: f64| Held::One(nozzle_text(size, "Standard"));
    let rack = |nozzles: &[(f64, &str)]| {
        let each = nozzles.iter().map(|(size, flow)| nozzle_text(*size, flow));
        Held::Rack(each.collect())
    };
    let std = |size: f64, count: usize| vec![(size, "Standard"); count];
    let sides = ["L", "R"].map(str::to_owned);
    let h2c = |nozzles: &[(f64, &str)]| summary(&sides, false, &[one(0.4), rack(nozzles)]);
    assert_eq!(h2c(&std(0.4, 6)), "L 0.4 · R 6 × 0.4");
    let mixed = [std(0.4, 5), vec![(0.6, "High Flow")]].concat();
    assert_eq!(h2c(&mixed), "L 0.4 · R 5 × 0.4, 1 × 0.6 HF");
    assert_eq!(h2c(&[]), "L 0.4 · R -");
    let h2d = [one(0.4), Held::One(nozzle_text(0.4, "High Flow"))];
    assert_eq!(summary(&sides, false, &h2d), "L 0.4 · R 0.4 HF");
    // Two sides alike are not run together.
    assert_eq!(
        summary(&sides, false, &[one(0.4), one(0.4)]),
        "L 0.4 · R 0.4"
    );

    let tools: Vec<String> = (1..=4).map(|tool| format!("T{tool}")).collect();
    let u1 = |sizes: [f64; 4]| summary(&tools, true, &sizes.map(one));
    assert_eq!(u1([0.4; 4]), "T1-T4 0.4");
    assert_eq!(u1([0.4, 0.4, 0.4, 0.6]), "T1-T3 0.4 · T4 0.6");
    assert_eq!(u1([0.4, 0.6, 0.4, 0.4]), "T1, T3-T4 0.4 · T2 0.6");
    let racked = [one(0.4), rack(&[(0.4, "Standard"), (0.6, "Standard")])];
    assert_eq!(
        summary(&tools[..2], true, &racked),
        "T1 0.4 · T2 1 × 0.4, 1 × 0.6"
    );

    // One extruder with a rack has no name to show.
    let alone = [std(0.4, 2), vec![(0.4, "TPU285")]].concat();
    assert_eq!(
        summary(&[], true, &[rack(&alone)]),
        "2 × 0.4, 1 × 0.4 TPU285"
    );
}

#[test]
fn a_size_and_flow_for_one_nozzle_are_kept_with_the_printer() {
    let dir = tempfile::tempdir().unwrap();
    {
        let session = session(dir.path());
        let id = new_project(&session);
        select(&session, id, U1);
        assert_eq!(tiles(&session, id, "label"), ["T1", "T2", "T3", "T4"]);
        assert_eq!(tiles(&session, id, "size"), ["0.4"; 4]);
        assert_eq!(tiles(&session, id, "flow"), ["Standard"; 4]);
        let offered = shown(&session, id);
        assert_eq!(offered["sizes"], json!(["0.2", "0.4", "0.6", "0.8"]));
        assert_eq!(offered["flows"], json!(["Standard", "High Flow"]));
        set(&session, id, 3, "0.6", "High Flow");
        assert_eq!(tiles(&session, id, "size"), ["0.4", "0.4", "0.6", "0.4"]);
        assert_eq!(
            tiles(&session, id, "own"),
            ["false", "false", "true", "false"]
        );
        assert_eq!(tiles(&session, id, "flow")[2], "High Flow");
        // The preset stays, and another printer has its own nozzles.
        let printer = &ask(&session, "settled", json!({ "project": id }))["printer"];
        assert_eq!(printer["name"], "Snapmaker U1 (0.4 nozzle)");
        select(&session, id, H2D);
        assert_eq!(tiles(&session, id, "label"), ["L", "R"]);
        assert_eq!(tiles(&session, id, "size"), ["0.4"; 2]);
        select(&session, id, X1C);
        assert_eq!(shown(&session, id), Value::Null);
        assert!(
            session
                .call(
                    "nozzle_set",
                    &json!({ "project": id, "nozzle": 1, "size": 0.6 })
                )
                .is_err()
        );
        select(&session, id, U1);
        assert_eq!(tiles(&session, id, "size")[2], "0.6");
    }
    // Across a restart; back on the preset's own it is let go of.
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    assert_eq!(tiles(&session, id, "size")[2], "0.6");
    set(&session, id, 3, "0.4", "Standard");
    assert_eq!(tiles(&session, id, "own"), ["false"; 4]);
    let kept = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(!kept.contains("nozzle_diameter_override"), "{kept}");
    assert!(!kept.contains("nozzle_volume_type"), "{kept}");
}

#[test]
fn nozzles_of_one_size_take_the_printers_preset_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, H2D);
    set(&session, id, 2, "0.6", "High Flow");
    let name = || ask(&session, "settled", json!({ "project": id }))["printer"]["name"].clone();
    assert_eq!(name(), "Bambu Lab H2D 0.4 nozzle");
    set(&session, id, 1, "0.6", "Standard");
    assert_eq!(name(), "Bambu Lab H2D 0.6 nozzle");
    assert_eq!(tiles(&session, id, "size"), ["0.6"; 2]);
    assert_eq!(tiles(&session, id, "own"), ["false"; 2]);
    assert_eq!(tiles(&session, id, "flow"), ["Standard", "High Flow"]);
}

/// "Extruder settings": every toolhead at once. One at a time, T1 to T3 on
/// 0.6 and then T4 off it, or all alike on the way, picks another preset.
#[test]
fn every_toolhead_is_set_at_once_and_kept_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    let name = || ask(&session, "settled", json!({ "project": id }))["printer"]["name"].clone();
    let all = |sizes: [&str; 4], flows: [&str; 4]| {
        let nozzles: Vec<Value> = (sizes.iter().zip(flows))
            .map(|(size, flow)| json!({ "size": size, "flow": flow }))
            .collect();
        session.call("nozzle_set", &json!({ "project": id, "nozzles": nozzles }))
    };
    let flows = ["Standard", "High Flow", "Standard", "Standard"];
    all(["0.2", "0.4", "0.6", "0.8"], flows).unwrap();
    assert_eq!(tiles(&session, id, "size"), ["0.2", "0.4", "0.6", "0.8"]);
    assert_eq!(tiles(&session, id, "flow"), flows);
    assert_eq!(name(), "Snapmaker U1 (0.4 nozzle)");
    // Through a file and back.
    let path = dir.path().join("unlike.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let again = ask(&session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(tiles(&session, again, "size"), ["0.2", "0.4", "0.6", "0.8"]);
    assert_eq!(tiles(&session, again, "flow"), flows);
    // One that cannot be leaves all as they were.
    assert!(all(["0.4", "0.4", "0.4", "9"], flows).is_err());
    let short = json!({ "project": id, "nozzles": [{ "size": "0.6" }] });
    assert!(session.call("nozzle_set", &short).is_err());
    assert_eq!(tiles(&session, id, "size"), ["0.2", "0.4", "0.6", "0.8"]);
    // From 0.6 but one to the other three off it: never all alike.
    all(["0.6", "0.6", "0.6", "0.4"], flows).unwrap();
    all(["0.4", "0.4", "0.4", "0.6"], flows).unwrap();
    assert_eq!(tiles(&session, id, "size"), ["0.4", "0.4", "0.4", "0.6"]);
    assert_eq!(name(), "Snapmaker U1 (0.4 nozzle)");
    // All alike: the preset of that size.
    all(["0.6"; 4], flows).unwrap();
    assert_eq!(name(), "Snapmaker U1 (0.6 nozzle)");
    assert_eq!(tiles(&session, id, "own"), ["false"; 4]);
}

#[test]
fn what_a_nozzle_cannot_be_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    for args in [
        json!({ "project": id, "nozzle": 5, "size": 0.6 }),
        json!({ "project": id, "nozzle": 0, "size": 0.6 }),
        json!({ "project": id, "nozzle": 1, "size": 6 }),
        json!({ "project": id, "nozzle": 1, "flow": "TPU High Flow" }),
    ] {
        assert!(session.call("nozzle_set", &args).is_err(), "{args}");
    }
    assert_eq!(tiles(&session, id, "own"), ["false"; 4]);
}

/// What a printer's presets say of its extruders' nozzles.
#[test]
fn high_flow_is_offered_beside_standard_only() {
    let lists =
        |lists: &[&str]| -> Vec<String> { lists.iter().map(|list| (*list).into()).collect() };
    let both = "Direct Drive Standard,Direct Drive High Flow";
    assert!(offers_high_flow(&lists(&[both, both])));
    assert!(!offers_high_flow(&lists(&["Direct Drive High Flow"])));
    assert!(!offers_high_flow(&lists(&[
        both,
        "Bowden Standard,Bowden High Flow"
    ])));
}

/// The width of each tool's outer walls and the fastest they are laid,
/// in mm/s, read off the G-code from the second layer on.
fn outer_walls(gcode: &str, tool: &str) -> (String, f64) {
    let (mut on, mut outer, mut width, mut speed) = (String::from("T0"), false, String::new(), 0.0);
    let mut fastest = (String::new(), 0.0_f64);
    let mut layer = 0;
    for line in gcode.lines() {
        if line.starts_with('T') && line[1..].parse::<u32>().is_ok() {
            line.clone_into(&mut on);
        } else if line == ";LAYER_CHANGE" {
            layer += 1;
        } else if let Some(kind) = line.strip_prefix(";TYPE:") {
            outer = kind == "Outer wall";
        } else if let Some(wide) = line.strip_prefix(";WIDTH:") {
            wide.clone_into(&mut width);
        } else if line.starts_with("G1 ") {
            let word = |letter: char| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            speed = word('F').map_or(speed, |feed| feed / 60.0);
            let lays = word('E').is_some_and(|e| e > 0.0) && word('X').is_some();
            if layer > 1 && outer && lays && on == tool && speed > fastest.1 {
                fastest = (width.clone(), speed);
            }
        }
    }
    fastest
}

/// A project of three filaments on a U1, with a part in the third.
fn part_in_third(session: &Arc<Session>) -> u64 {
    let id = new_project(session);
    select(session, id, U1);
    ask(
        session,
        "scene_edit",
        json!({ "project": id, "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") }),
    );
    let scene = ask(session, "scene", json!({ "project": id }));
    let object = &scene["objects"][0]["id"];
    filaments(session, id, 3);
    ask(
        session,
        "scene_edit",
        json!({ "project": id, "op": "filament", "object": object, "filament": 3 }),
    );
    id
}

/// A part in filament 3 on a U1 whose tool 3 is set to 0.6 mm: sliced,
/// saved and read again.
#[test]
fn the_g_code_is_laid_with_the_nozzle_shown() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    assert_eq!(
        tiles(&session, id, "filaments"),
        ["[1]", "[2]", "[3]", "[]"]
    );
    // So that the speeds are the process's, not what the filament takes.
    ask(
        &session,
        "settings_set",
        json!({ "project": id, "kind": "filament", "filament": 3, "key": "filament_max_volumetric_speed", "value": 60 }),
    );
    let sliced = |id: u64, name: &str| -> String {
        ask(&session, "slice", json!({ "project": id }));
        loop {
            let status = ask(&session, "status", json!({ "project": id }));
            if status["state"] != "slicing" {
                assert_eq!(status["state"], "done", "{status}");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let path = dir.path().join(name);
        ask(&session, "export", json!({ "project": id, "path": path }));
        std::fs::read_to_string(path).unwrap()
    };
    let (width, standard) = outer_walls(&sliced(id, "standard.gcode"), "T2");
    assert!(width.starts_with("0.42"), "{width}");
    set(&session, id, 3, "0.4", "High Flow");
    let (_, high) = outer_walls(&sliced(id, "high.gcode"), "T2");
    assert!(high > standard, "{high} {standard}");
    set(&session, id, 3, "0.6", "Standard");
    let (width, _) = outer_walls(&sliced(id, "wide.gcode"), "T2");
    assert!(width.starts_with("0.62"), "{width}");
    // The preset's sizes and the project's are both in the file.
    let path = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(tiles(&fresh, read, "size"), ["0.4", "0.4", "0.6", "0.4"]);
    assert_eq!(
        tiles(&fresh, read, "own"),
        ["false", "false", "true", "false"]
    );
}

/// Its list, one for each nozzle at first, taken down to `count`.
fn filaments(session: &Arc<Session>, id: u64, count: usize) {
    loop {
        let flush = ask(session, "flush_volumes", json!({ "project": id }));
        if flush["count"] == count {
            return;
        }
        ask(
            session,
            "filament_edit",
            json!({ "project": id, "op": "remove_last" }),
        );
    }
}

fn put(session: &Arc<Session>, id: u64, filament: usize, nozzle: usize) {
    ask(
        session,
        "filament_edit",
        json!({ "project": id, "op": "nozzle", "filament": filament, "nozzle": nozzle }),
    );
}

/// "Print on nozzle": the third filament on tool 2, which is 0.6 mm, is
/// sliced for it and named as it in the G-code; the page still knows it as
/// filament 3; undone and saved like any filament edit.
#[test]
fn a_filament_put_on_another_tool_prints_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    set(&session, id, 2, "0.6", "Standard");
    put(&session, id, 3, 2);
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 0, 2]));
    assert_eq!(
        tiles(&session, id, "filaments"),
        ["[1]", "[2,3]", "[]", "[]"]
    );
    ask(&session, "slice", json!({ "project": id }));
    let summary = loop {
        let status = ask(&session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break ask(&session, "summary", json!({ "project": id }));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(summary["filaments"], json!([2]));
    assert_eq!(summary["filament_numbers"], json!([3]));
    let path = dir.path().join("placed.gcode");
    ask(&session, "export", json!({ "project": id, "path": path }));
    let gcode = std::fs::read_to_string(path).unwrap();
    let (width, _) = outer_walls(&gcode, "T1");
    assert!(width.starts_with("0.62"), "{width}");
    assert!(!gcode.lines().any(|line| line == "T2"));
    // Saved and read again, and taken back.
    let path = dir.path().join("placed.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(shown(&fresh, read)["by_hand"], json!([0, 0, 2]));
    // The file's own settings, changed and saved over: taken off again.
    ask(
        &fresh,
        "filament_edit",
        json!({ "project": read, "op": "nozzle", "filament": 3, "nozzle": 0 }),
    );
    let path = dir.path().join("taken_off.3mf");
    ask(
        &fresh,
        "project_save",
        json!({ "project": read, "path": path, "accept": true }),
    );
    let again = ask(&fresh, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(shown(&fresh, again)["by_hand"], json!([0, 0, 0]));
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 0, 0]));
    // Its own tool is no choice to keep.
    put(&session, id, 3, 3);
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 0, 0]));
}

/// The layer slider offers the project's filaments, not the tools' of a
/// slice: with the third of three on tool 4 there is no filament 4.
#[test]
fn the_layer_slider_offers_the_projects_filaments() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    let colours = || ask(&session, "layer_codes", json!({ "project": id }))["colours"].clone();
    for (filament, colour) in [(1, "#FF0000"), (2, "#00FF00"), (3, "#0000FF")] {
        ask(
            &session,
            "filament_edit",
            json!({ "project": id, "op": "colour", "filament": filament, "colour": colour }),
        );
    }
    put(&session, id, 3, 4);
    ask(&session, "slice", json!({ "project": id }));
    loop {
        let status = ask(&session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(colours(), json!(["#FF0000", "#00FF00", "#0000FF"]));
}

/// "Print on": left, right or automatic, and the flow of the side.
#[test]
fn a_filament_is_kept_on_a_side_of_an_h2d() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, H2D);
    filaments(&session, id, 2);
    let now = shown(&session, id);
    assert_eq!(
        (&now["sides"], &now["automatic"]),
        (&json!(true), &json!(true))
    );
    put(&session, id, 2, 1);
    let now = shown(&session, id);
    assert_eq!(now["by_hand"], json!([0, 1]));
    assert_eq!(now["automatic"], true);
    assert_eq!(tiles(&session, id, "filaments"), ["[2]", "[]"]);
    put(&session, id, 1, 2);
    let now = shown(&session, id);
    assert_eq!(now["by_hand"], json!([2, 1]));
    assert_eq!(now["automatic"], false);
    put(&session, id, 1, 0);
    assert_eq!(shown(&session, id)["automatic"], true);
    // The same printer with other nozzles keeps it; one with others, or
    // coming back from it, does not.
    set(&session, id, 1, "0.6", "Standard");
    set(&session, id, 2, "0.6", "Standard");
    let settled = ask(&session, "settled", json!({ "project": id }));
    assert_eq!(settled["printer"]["name"], "Bambu Lab H2D 0.6 nozzle");
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 1]));
    select(&session, id, U1);
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 0, 0, 0]));
    select(&session, id, H2D);
    assert_eq!(shown(&session, id)["by_hand"], json!([0, 0, 0, 0]));
    // One nozzle: nothing to choose.
    select(&session, id, X1C);
    let refused = session.call(
        "filament_edit",
        &json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 1 }),
    );
    assert!(refused.is_err());
}

/// One High Flow nozzle of an H2D and an automatic map: the slice gives a
/// filament the flow of the nozzle it lands on.
#[test]
fn a_filament_shared_out_takes_its_nozzles_flow() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    select(&session, id, H2D);
    let path = dir.path().join("h2d.gcode");
    let mut seen = Vec::new();
    for high in [1, 2] {
        for nozzle in [1, 2] {
            let flow = if nozzle == high {
                "High Flow"
            } else {
                "Standard"
            };
            set(&session, id, nozzle, "0.4", flow);
        }
        let gcode = slice(&session, id, &path);
        let stated = |key: &str| -> String {
            (gcode.lines())
                .find_map(|line| line.strip_prefix(&format!("; {key} = ")))
                .unwrap()
                .split(',')
                .nth(2)
                .unwrap()
                .to_owned()
        };
        let on_high = stated("filament_map") == high.to_string();
        let flow = if on_high { "high_flow" } else { "standard" };
        assert_eq!(stated("filament_volume_type"), flow);
        seen.push(on_high);
    }
    seen.sort_unstable();
    assert_eq!(seen, [false, true]);
}

/// The U1 with 0.2 mm nozzles, its third a 0.4 one, at 0.2 mm: the one
/// place its presets leave a choice. (The plate's process is one for the
/// finest nozzle.)
fn mixed_u1(session: &Arc<Session>) -> u64 {
    let id = part_in_third(session);
    ask(
        session,
        "printer_select",
        json!({ "project": id, "variant": "0.2" }),
    );
    // None of the process the project was on before.
    ask(
        session,
        "process_set",
        json!({ "project": id, "reset": true }),
    );
    set(session, id, 3, "0.4", "Standard");
    height(session, id, Some("0.2"));
    // So that the speeds are the process's, not what the filament takes.
    ask(
        session,
        "settings_set",
        json!({ "project": id, "kind": "filament", "filament": 3, "key": "filament_max_volumetric_speed", "value": 60 }),
    );
    id
}

fn height(session: &Arc<Session>, id: u64, height: Option<&str>) {
    // More than the finest nozzle's limit, kept as it is.
    let args = json!({ "project": id, "key": "layer_height", "value": height, "answers": ["no"] });
    let answer = ask(session, "process_set", args);
    assert_eq!(answer["question"], Value::Null);
}

fn process(session: &Arc<Session>, id: u64, nozzle: usize) -> Value {
    shown(session, id)["tiles"][nozzle - 1]["process"].clone()
}

fn choose(session: &Arc<Session>, id: u64, nozzle: usize, name: &str) -> Result<Value, String> {
    session.call(
        "nozzle_set",
        &json!({ "project": id, "nozzle": nozzle, "process": name }),
    )
}

const STANDARD: &str = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
const QUALITY: &str = "0.20mm High Quality @Snapmaker U1 (0.4 nozzle)";
const LAYERS_016: &str = "0.16mm Standard @Snapmaker U1 (0.4 nozzle)";

fn slice(session: &Arc<Session>, id: u64, path: &Path) -> String {
    ask(session, "slice", json!({ "project": id }));
    loop {
        let status = ask(session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ask(session, "export", json!({ "project": id, "path": path }));
    std::fs::read_to_string(path).unwrap()
}

/// A process chosen for a nozzle: offered, laid, undone, saved and read.
#[test]
fn a_process_chosen_for_a_nozzle_prints_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = mixed_u1(&session);
    let first = process(&session, id, 1);
    assert_eq!(first["plate"], true);
    let fine = "0.12mm Standard @Snapmaker U1 (0.2 nozzle)";
    assert!(first["choices"].as_array().unwrap().contains(&json!(fine)));
    // Every one made for its size, whatever its layer height.
    let picked = process(&session, id, 3);
    assert_eq!(picked["name"], QUALITY);
    assert_eq!(
        [&picked["plate"], &picked["chosen"], &picked["picked"]],
        [&json!(false), &json!(false), &json!(QUALITY)]
    );
    let choices = picked["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 8, "{choices:?}");
    for name in [QUALITY, STANDARD, LAYERS_016] {
        assert!(choices.contains(&json!(name)), "{name}");
    }
    // The settings page finds out what a slice does with these nozzles, so
    // it has the profiles too.
    let page = ask(&session, "settings", json!({ "project": id }));
    assert_eq!(page["refused"], Value::Null);
    // Only what a slice follows is taken.
    for (nozzle, name) in [(1, STANDARD), (3, fine), (3, "no such process")] {
        assert!(choose(&session, id, nozzle, name).is_err(), "{name}");
    }
    let (width, quality) = outer_walls(&slice(&session, id, &dir.path().join("a.gcode")), "T2");
    assert!(width.starts_with("0.42"), "{width}");
    let project = choose(&session, id, 3, STANDARD).unwrap();
    assert_eq!(project["edit"]["undo"], "Process per nozzle");
    let chosen = process(&session, id, 3);
    assert_eq!(
        (&chosen["name"], &chosen["chosen"]),
        (&json!(STANDARD), &json!(true))
    );
    let (_, standard) = outer_walls(&slice(&session, id, &dir.path().join("b.gcode")), "T2");
    // The picked one's outer walls are laid at 60 mm/s.
    assert!(quality < 61.0 && standard > 61.0, "{quality} {standard}");
    // Taken back, made again, reset.
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(process(&session, id, 3), picked);
    ask(&session, "redo", json!({ "project": id }));
    assert_eq!(process(&session, id, 3)["name"], STANDARD);
    ask(&session, "nozzle_processes_reset", json!({ "project": id }));
    assert_eq!(process(&session, id, 3), picked);
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(process(&session, id, 3)["name"], STANDARD);
    // In the file, and kept with the printer.
    let path = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let new = new_project(&session);
    assert_eq!(shown(&session, new)["dropped"], json!([]));
    assert_eq!(process(&session, new, 3)["name"], STANDARD);
    assert_eq!(process(&session, id, 3)["name"], STANDARD);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(process(&fresh, read, 3)["name"], STANDARD);
    let (_, again) = outer_walls(&slice(&fresh, read, &dir.path().join("c.gcode")), "T2");
    assert!((again - standard).abs() < 1e-6, "{again} {standard}");
    // Let go of there, it is gone from that file too.
    choose(&fresh, read, 3, "").unwrap();
    assert_eq!(process(&fresh, read, 3), picked);
    ask(
        &fresh,
        "project_save",
        json!({ "project": read, "path": path, "accept": true }),
    );
    let read = ask(&fresh, "project_open", json!({ "path": path }))["id"].clone();
    assert_eq!(process(&fresh, read.as_u64().unwrap(), 3), picked);
}

/// A choice that no longer fits is taken off, and said until the nozzles
/// are set again.
#[test]
fn a_process_that_no_longer_fits_its_nozzle_is_taken_off() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = mixed_u1(&session);
    let gone = json!([{ "nozzle": "T3", "process": QUALITY }]);
    let set_here = |id: u64| {
        ask(&session, "project", json!({ "project": id }))["choices"]["nozzle_processes"].clone()
    };
    // The plate's layer height is not asked about.
    choose(&session, id, 3, QUALITY).unwrap();
    height(&session, id, Some("0.18"));
    assert_eq!(shown(&session, id)["dropped"], json!([]));
    assert_eq!(process(&session, id, 3)["chosen"], true);
    // The nozzle's size: another, then the plate's own.
    for size in ["0.8", "0.2"] {
        set(&session, id, 3, "0.4", "Standard");
        choose(&session, id, 3, QUALITY).unwrap();
        assert_eq!(shown(&session, id)["dropped"], json!([]));
        set(&session, id, 3, size, "Standard");
        assert_eq!(shown(&session, id)["dropped"], gone, "{size}");
        assert_eq!(set_here(id), json!([]));
    }
    assert_eq!(process(&session, id, 3)["plate"], true);
    // Another printer has its own, and the U1's comes back with it.
    set(&session, id, 3, "0.4", "Standard");
    choose(&session, id, 3, QUALITY).unwrap();
    select(&session, id, H2D);
    assert_eq!(shown(&session, id)["dropped"], json!([]));
    assert_eq!(process(&session, id, 1)["plate"], true);
    assert_eq!(set_here(id), json!([]));
    // A step made on the U1 does nothing here.
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(set_here(id), json!([]));
}

/// So it is where a slice is asked for before the nozzles are looked at.
#[test]
fn a_slice_takes_off_a_process_that_no_longer_fits() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = mixed_u1(&session);
    choose(&session, id, 3, QUALITY).unwrap();
    set(&session, id, 3, "0.8", "Standard");
    let (width, _) = outer_walls(&slice(&session, id, &dir.path().join("a.gcode")), "T2");
    assert!(width.starts_with("0.8"), "{width}");
    assert_eq!(
        shown(&session, id)["dropped"],
        json!([{ "nozzle": "T3", "process": QUALITY }])
    );
}

/// An H2D with two sizes shares the filaments out by itself or prints them
/// where they are put.
#[test]
fn an_h2d_with_two_sizes_needs_no_filaments_put_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    select(&session, id, H2D);
    assert_eq!(shown(&session, id)["by_hand_only"], false);
    set(&session, id, 2, "0.6", "Standard");
    assert_eq!(shown(&session, id)["by_hand_only"], false);
    let right = process(&session, id, 2);
    assert_eq!(right["name"], "0.30mm Standard @BBL H2D 0.6 nozzle");
    let strong = "0.24mm Balanced Strength @BBL H2D 0.6 nozzle";
    assert_eq!(
        right["choices"],
        json!([
            "0.18mm Balanced Quality @BBL H2D 0.6 nozzle",
            strong,
            "0.30mm Standard @BBL H2D 0.6 nozzle"
        ])
    );
    choose(&session, id, 2, strong).unwrap();
    assert_eq!(process(&session, id, 2)["name"], strong);
    for filament in 1..=3 {
        put(&session, id, filament, if filament == 3 { 2 } else { 1 });
    }
    assert_eq!(shown(&session, id)["by_hand_only"], false);
    assert_eq!(process(&session, id, 2)["name"], strong);
    // The settings page's trial slice, all of it from the larger nozzle.
    put(&session, id, 1, 2);
    let page = ask(&session, "settings", json!({ "project": id }));
    assert_eq!(page["refused"], Value::Null);
}

/// A process page, the plate's (`tool` null) or a nozzle's.
fn page(session: &Arc<Session>, id: u64, tool: Value) -> Value {
    ask(session, "settings", json!({ "project": id, "tool": tool }))
}

fn change(session: &Arc<Session>, id: u64, tool: usize, key: &str, value: Value) -> Value {
    ask(
        session,
        "settings_set",
        json!({ "project": id, "tool": tool, "key": key, "value": value }),
    )
}

/// One setting changed for one nozzle: shown there alone, printed, saved,
/// read back, and let go of.
#[test]
fn a_setting_changed_for_one_nozzle_prints_from_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    let plate = page(&session, id, Value::Null);
    assert_eq!(plate["tool"], Value::Null);
    let third = page(&session, id, json!(3));
    assert_eq!(third["values"], plate["values"]);
    assert_eq!(third["set"], json!({}));
    assert_eq!(third["tool"]["nozzle"], 3);
    assert_eq!(third["tool"]["name"], Value::Null);
    let shared = third["tool"]["shared"].as_array().unwrap();
    assert!(shared.contains(&json!("layer_height")));
    assert!(!shared.contains(&json!("wall_loops")));
    let (_, before) = outer_walls(&slice(&session, id, &dir.path().join("a.gcode")), "T2");
    assert!(before > 61.0, "{before}");

    let third = change(&session, id, 3, "outer_wall_speed", json!("60"));
    assert_eq!(third["set"], json!({ "outer_wall_speed": "60" }));
    assert_eq!(third["changed"], 1);
    change(&session, id, 3, "wall_loops", json!("4"));
    assert_eq!(page(&session, id, json!(2))["set"], json!({}));
    assert_eq!(page(&session, id, Value::Null)["set"], json!({}));
    assert_eq!(
        tiles(&session, id, "edited"),
        ["false", "false", "true", "false"]
    );
    let (_, own) = outer_walls(&slice(&session, id, &dir.path().join("b.gcode")), "T2");
    assert!(own < 61.0, "{own}");

    // One the whole plate shares is the plate's, and marked there too.
    let third = change(&session, id, 3, "layer_height", json!("0.16"));
    assert_eq!(third["set"]["layer_height"], "0.16");
    assert_eq!(third["changed"], 2);
    let plate = page(&session, id, Value::Null);
    assert_eq!(plate["set"], json!({ "layer_height": "0.16" }));

    // Set to the plate's own it is the plate's again; so given back.
    change(
        &session,
        id,
        3,
        "wall_loops",
        plate["values"]["wall_loops"].clone(),
    );
    assert_eq!(page(&session, id, json!(3))["changed"], 1);
    change(&session, id, 3, "outer_wall_speed", Value::Null);
    assert_eq!(tiles(&session, id, "edited"), ["false"; 4]);
    change(&session, id, 3, "outer_wall_speed", json!("60"));

    // In the file, not kept with the printer.
    let path = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let new = new_project(&session);
    assert_eq!(tiles(&session, new, "edited"), ["false"; 4]);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(
        page(&fresh, read, json!(3))["set"]["outer_wall_speed"],
        "60"
    );
    let (_, again) = outer_walls(&slice(&fresh, read, &dir.path().join("c.gcode")), "T2");
    assert!((again - own).abs() < 1e-6, "{again} {own}");

    // "Use one process", and taken back.
    ask(&fresh, "nozzle_processes_reset", json!({ "project": read }));
    assert_eq!(tiles(&fresh, read, "edited"), ["false"; 4]);
    let (_, one) = outer_walls(&slice(&fresh, read, &dir.path().join("d.gcode")), "T2");
    assert!(one > 61.0, "{one}");
    ask(&fresh, "undo", json!({ "project": read }));
    assert_eq!(
        page(&fresh, read, json!(3))["set"]["outer_wall_speed"],
        "60"
    );

    // A nozzle there is not, and none.
    for tool in [json!(5), json!(0), json!("a")] {
        let args = json!({ "project": id, "tool": tool, "key": "wall_loops", "value": "3" });
        assert!(session.call("settings_set", &args).is_err(), "{args}");
    }
}

/// Changes lie over the process of the nozzle's size, and go when another
/// is chosen for it.
#[test]
fn a_nozzles_changes_go_with_the_process_they_were_made_to() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = mixed_u1(&session);
    let third = page(&session, id, json!(3));
    assert_eq!(third["tool"]["name"], QUALITY);
    assert_eq!(third["values"]["outer_wall_line_width"], "0.42");
    // The height is the plate's.
    let height = json!({ "layer_height": "0.2" });
    assert_eq!((&third["set"], &third["changed"]), (&height, &json!(0)));
    change(&session, id, 3, "wall_loops", json!("5"));
    change(&session, id, 1, "wall_loops", json!("6"));
    assert_eq!(process(&session, id, 3)["name"], QUALITY);
    choose(&session, id, 3, STANDARD).unwrap();
    assert_eq!(
        tiles(&session, id, "edited"),
        ["true", "false", "false", "false"]
    );
    change(&session, id, 1, "wall_loops", json!("7"));
    // Only what the choice let go of comes back with it.
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(page(&session, id, json!(3))["set"]["wall_loops"], "5");
    assert_eq!(page(&session, id, json!(1))["set"]["wall_loops"], "7");
    ask(&session, "redo", json!({ "project": id }));
    assert_eq!(page(&session, id, json!(3))["set"], height);
    // Reset takes all of a nozzle's back.
    ask(
        &session,
        "settings_set",
        json!({ "project": id, "tool": 1, "reset": true }),
    );
    assert_eq!(tiles(&session, id, "edited"), ["false"; 4]);
}

/// The plate's process replaced for a finer nozzle lets go of the plate's
/// changes, not of those of a nozzle (PresetBundle.cpp
/// `replace_incompatible_plate_process`), which then lie over the process
/// of its size.
#[test]
fn a_nozzles_changes_stay_when_the_plates_process_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    change(&session, id, 3, "outer_wall_speed", json!("40"));
    set(&session, id, 1, "0.2", "Standard");
    assert_ne!(shown(&session, id)["replaced"], Value::Null);
    let third = page(&session, id, json!(3));
    assert!(
        third["tool"]["name"]
            .as_str()
            .unwrap()
            .ends_with("(0.4 nozzle)")
    );
    assert_eq!(third["set"]["outer_wall_speed"], "40");
    height(&session, id, Some("0.2"));
    let (_, speed) = outer_walls(&slice(&session, id, &dir.path().join("a.gcode")), "T2");
    assert!(speed < 41.0, "{speed}");
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(
        tiles(&session, id, "edited"),
        ["false", "false", "true", "false"]
    );
}

/// Another printer: the changes come along, for the nozzles it has.
#[test]
fn a_nozzles_changes_come_along_to_another_printer() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    change(&session, id, 2, "wall_loops", json!("5"));
    change(&session, id, 2, "outer_wall_speed", json!("61"));
    select(&session, id, H2D);
    assert_eq!(tiles(&session, id, "edited"), ["false", "true"]);
    let right = page(&session, id, json!(2));
    assert_eq!(right["set"]["wall_loops"], "5");
    assert_eq!(right["set"]["outer_wall_speed"], "61");
    // Sliced with it though the filaments are shared out while slicing.
    assert_eq!(right["tool"]["shared_out"], false);
    // One nozzle has no process of its own to show.
    select(&session, id, X1C);
    let one = page(&session, id, json!(2));
    assert_eq!(one["tool"], Value::Null);
    assert_ne!(one["set"]["wall_loops"], "5");
    assert_ne!(one["set"]["outer_wall_speed"], "61");
}

/// The plate's process is one for the finest nozzle: another takes its
/// place as soon as a nozzle is finer, and it comes back with the nozzle.
#[test]
fn the_plates_process_goes_with_the_finest_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    let plate = |id: u64| {
        let settled = ask(&session, "settled", json!({ "project": id }));
        settled["process"]["name"].clone()
    };
    let chosen = |project: &Value| project["choices"]["process"].clone();
    assert_eq!(plate(id), STANDARD);
    ask(
        &session,
        "project_set",
        json!({ "project": id, "wall_loops": 5 }),
    );
    // A larger one leaves it.
    set(&session, id, 2, "0.6", "Standard");
    assert_eq!(plate(id), STANDARD);
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
    let finer = json!({ "project": id, "nozzle": 1, "size": "0.2" });
    let project = ask(&session, "nozzle_set", finer);
    let fine = "0.10mm High Quality @Snapmaker U1 (0.2 nozzle)";
    assert_eq!(chosen(&project), fine);
    assert_eq!(plate(id), fine);
    let nozzles = shown(&session, id);
    assert_eq!(nozzles["plate"], 0.2);
    assert_eq!(
        nozzles["replaced"],
        format!(
            "Plate process \"{STANDARD}\" was replaced by \"{fine}\": made for a 0.4 mm \
             nozzle, not the 0.2 mm nozzle it prints with. The project's changes to it were dropped."
        )
    );
    let loops = |id: u64| {
        ask(&session, "project", json!({ "project": id }))["choices"]["wall_loops"].clone()
    };
    assert_eq!(loops(id), Value::Null);
    // The list offers what is made for the finest nozzle.
    let offered = |nozzle: Value| {
        let machine = "Snapmaker U1 (0.4 nozzle)";
        ask(
            &session,
            "presets",
            json!({ "project": id, "vendor": "Snapmaker", "machine": machine, "nozzle": nozzle }),
        )
    };
    let lists = offered(json!(0.2));
    let names = lists["processes"].as_array().unwrap();
    assert_eq!(names.len(), 3);
    assert!((names.iter()).all(|name| name.as_str().unwrap().ends_with("(0.2 nozzle)")));
    assert_eq!(
        offered(Value::Null)["filaments"],
        lists["filaments"],
        "the filaments are the printer's"
    );
    // Sliced at its layer height, 0.2 mm being too much for the nozzle.
    let gcode = slice(&session, id, &dir.path().join("a.gcode"));
    assert!(gcode.contains("\n; layer_height = 0.1\n"));
    // Another of the size chosen by hand stays, and there is no more to say.
    let own = "0.12mm Standard @Snapmaker U1 (0.2 nozzle)";
    ask(
        &session,
        "project_set",
        json!({ "project": id, "process": own }),
    );
    assert_eq!(plate(id), own);
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
    ask(
        &session,
        "project_set",
        json!({ "project": id, "process": fine }),
    );
    assert_ne!(shown(&session, id)["replaced"], Value::Null);
    // The nozzle back: so is the process, with what was set over it, with
    // another nozzle still larger and with all as the preset has them.
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(plate(id), STANDARD);
    assert_eq!(loops(id), 5);
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
    set(&session, id, 2, "0.4", "Standard");
    assert_eq!(plate(id), STANDARD);
    set(&session, id, 1, "0.2", "Standard");
    assert_eq!(plate(id), fine);
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(shown(&session, id)["plate"], Value::Null);
    assert_eq!(plate(id), STANDARD);
    assert_eq!(loops(id), 5);
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
    // Changed meanwhile, those changes go, which is said.
    set(&session, id, 1, "0.2", "Standard");
    ask(
        &session,
        "project_set",
        json!({ "project": id, "wall_loops": 6 }),
    );
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!((plate(id), loops(id)), (json!(STANDARD), json!(5)));
    let said = shown(&session, id)["replaced"].as_str().unwrap().to_owned();
    assert!(
        said.contains("made for a 0.2 mm nozzle, not the 0.4 mm"),
        "{said}"
    );
}

/// A project sliced with its own settings keeps them, and the engine lays a
/// process for its nozzles over them.
#[test]
fn a_projects_own_process_is_said_to_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let path = reference("tests/mcbrim_test.3mf");
    let id = ask(&session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
    set(&session, id, 1, "0.2", "Standard");
    let said = shown(&session, id)["replaced"].as_str().unwrap().to_owned();
    assert!(said.contains("@Snapmaker U1 (0.2 nozzle)"), "{said}");
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(shown(&session, id)["replaced"], Value::Null);
}

/// What is set over the process that stands aside names filaments too: it is
/// renumbered with them, and put back with them.
#[test]
fn a_process_that_stands_aside_goes_with_the_filaments_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    for (key, value) in [("support_filament", 3), ("wall_filament", 2)] {
        let set = json!({ "project": id, "key": key, "value": value });
        ask(&session, "process_set", set);
    }
    let over = || {
        let project = ask(&session, "project", json!({ "project": id }));
        let over = project["choices"]["over"].clone();
        [
            over["support_filament"].clone(),
            over["wall_filament"].clone(),
        ]
    };
    let step = |name: &str| ask(&session, name, json!({ "project": id }));
    let delete = || {
        let edit = json!({ "project": id, "op": "delete", "filament": 1 });
        ask(&session, "filament_edit", edit);
    };
    let (before, after) = ([json!("3"), json!("2")], [json!("2"), json!("1")]);
    let none = [Value::Null, Value::Null];
    assert_eq!(over(), before);
    set(&session, id, 1, "0.2", "Standard");
    assert_eq!(over(), none);
    delete();
    assert_eq!(over(), none);
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(over(), after);
    // Taken back with the process in its place again, and made again.
    step("undo");
    assert_eq!(over(), before);
    step("redo");
    assert_eq!(over(), after);
    step("undo");
    // Deleted with the process in its place, taken back while it stands
    // aside.
    delete();
    assert_eq!(over(), after);
    set(&session, id, 1, "0.2", "Standard");
    step("undo");
    assert_eq!(over(), none);
    set(&session, id, 1, "0.4", "Standard");
    assert_eq!(over(), before);
}

/// One of the person's own processes, on nozzles of one size, where the
/// plate's layers are everyone's, and on a nozzle beside a finer one, which
/// lays layers of its process's own height.
#[test]
fn a_process_of_ones_own_prints_from_the_nozzle_it_is_chosen_for() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = part_in_third(&session);
    let system = ask(&session, "project", json!({ "project": id }))["choices"]["process"].clone();
    for (key, value) in [("outer_wall_speed", "44"), ("layer_height", "0.16")] {
        ask(
            &session,
            "process_set",
            json!({ "project": id, "key": key, "value": value }),
        );
    }
    ask(
        &session,
        "preset_save",
        json!({ "project": id, "kind": "process", "name": "Mine" }),
    );
    ask(
        &session,
        "project_set",
        json!({ "project": id, "process": system }),
    );
    let third = process(&session, id, 3);
    assert_eq!(third["user"], json!(["Mine"]));
    assert_eq!(third["plate"], true);
    assert_eq!(shown(&session, id)["mixed"], false);
    choose(&session, id, 3, "Mine").unwrap();
    let third = process(&session, id, 3);
    assert_eq!(
        (&third["name"], &third["plate"]),
        (&json!("Mine"), &json!(false))
    );
    assert_eq!(
        (&third["layers"], &third["lays"]),
        (&json!(0.16), &json!(false))
    );
    // Its pages are the process's.
    let own = page(&session, id, json!(3));
    assert_eq!(own["tool"]["name"], "Mine");
    let lays = |gcode: &str, height: f64| {
        (gcode.lines())
            .filter_map(|line| line.strip_prefix(";HEIGHT:")?.parse::<f64>().ok())
            .any(|own| (own - height).abs() < 1e-6)
    };
    let gcode = slice(&session, id, &dir.path().join("one.gcode"));
    assert!((outer_walls(&gcode, "T2").1 - 44.0).abs() < 0.1);
    assert!(lays(&gcode, 0.2) && !lays(&gcode, 0.16));
    // Saved, it is found again by its name.
    let path = dir.path().join("saved.3mf");
    ask(
        &session,
        "project_save",
        json!({ "project": id, "path": path, "accept": true }),
    );
    let read = ask(&session, "project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(process(&session, read, 3)["name"], "Mine");
    let again = slice(&session, read, &dir.path().join("read.gcode"));
    assert!((outer_walls(&again, "T2").1 - 44.0).abs() < 0.1);

    // Beside nozzles of 0.2 mm on layers of 0.08 mm: two at a time.
    let id = mixed_u1(&session);
    height(&session, id, Some("0.08"));
    ask(
        &session,
        "scene_edit",
        json!({ "project": id, "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") }),
    );
    ask(
        &session,
        "scene_edit",
        json!({ "project": id, "op": "arrange" }),
    );
    choose(&session, id, 3, "Mine").unwrap();
    let third = process(&session, id, 3);
    assert_eq!(
        (&third["layers"], &third["lays"]),
        (&json!(0.16), &json!(true))
    );
    let gcode = slice(&session, id, &dir.path().join("two.gcode"));
    assert!((outer_walls(&gcode, "T2").1 - 44.0).abs() < 0.1);
    assert!(lays(&gcode, 0.08) && lays(&gcode, 0.16));
    // Deleted, it is taken off.
    ask(
        &session,
        "preset_delete",
        json!({ "project": id, "kind": "process", "preset": "Mine", "confirm": true }),
    );
    assert_eq!(shown(&session, id)["dropped"][0]["process"], "Mine");
}

const H2C: (&str, &str) = ("BBL", "Bambu Lab H2C");

/// The rack on the main page: what it holds, set by slot, kept with the
/// printer, saved with the project and pinned to by the filaments.
#[test]
fn a_racks_nozzles_are_set_and_filaments_pinned_to_them() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let models = json!([{ "vendor": H2C.0, "model": H2C.1 }, { "vendor": X1C.0, "model": X1C.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, H2C);
    let line = || ask(&session, "settled", json!({ "project": id }))["nozzles"]["summary"].clone();
    assert_eq!(line(), "L 0.4 · R 6 × 0.4");
    let rack = |session: &Arc<Session>| shown(session, id)["tiles"][1]["rack"].clone();
    // The left one has none; the right one's are of the printer's size.
    assert_eq!(shown(&session, id)["tiles"][0]["rack"], Value::Null);
    assert_eq!(
        rack(&session),
        json!({ "holds": 6, "sizes": vec!["0.4"; 6], "kinds": vec!["Standard"; 6], "takes": ["Standard", "High Flow"], "filaments": [[], [], [], [], [], []] })
    );
    let set = |args: Value| {
        let mut args = args;
        args["project"] = json!(id);
        session.call("nozzle_set", &args)
    };
    for wrong in [
        json!({ "nozzle": 1, "rack": [0.4] }),
        json!({ "nozzle": 2, "rack": [] }),
        json!({ "nozzle": 2, "rack": [0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4] }),
        json!({ "nozzle": 2, "rack": [40] }),
    ] {
        assert!(set(wrong.clone()).is_err(), "{wrong}");
    }
    set(json!({ "nozzle": 2, "rack": ["0.4", "0.4", null, "0.6"] })).unwrap();
    assert_eq!(rack(&session)["sizes"], json!(["0.4", "0.4", "0.6"]));
    assert_eq!(shown(&session, id)["tiles"][1]["size"], "0.4");

    // A filament goes on a size or a slot the rack has.
    let pin = |place: Value| {
        let mut args = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 2 });
        for (key, value) in place.as_object().unwrap() {
            args[key] = value.clone();
        }
        session.call("filament_edit", &args)
    };
    assert!(pin(json!({ "size": 0.8 })).is_err());
    assert!(pin(json!({ "slot": 4 })).is_err());
    pin(json!({ "size": 0.6 })).unwrap();
    // Both go with the project.
    let file = dir.path().join("rack.3mf");
    let args = json!({ "project": id, "path": file, "accept": true });
    ask(&session, "project_save", args);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": file }))["id"].as_u64();
    let read = shown(&fresh, read.unwrap());
    let sizes = json!(["0.4", "0.4", "0.6"]);
    assert_eq!(read["tiles"][1]["rack"]["sizes"], sizes);
    assert_eq!(
        read["pins"][0],
        json!({ "size": "0.6", "slot": 0, "kind": "" })
    );
    assert_eq!(
        shown(&session, id)["pins"][0],
        json!({ "size": "0.6", "slot": 0, "kind": "" })
    );
    pin(json!({ "slot": 2 })).unwrap();
    assert_eq!(
        shown(&session, id)["pins"][0],
        json!({ "size": "", "slot": 2, "kind": "" })
    );
    pin(json!({})).unwrap();
    assert_eq!(
        shown(&session, id)["pins"][0],
        json!({ "size": "", "slot": 0, "kind": "" })
    );

    // Without the extruder's size in it the first is the extruder's.
    set(json!({ "nozzle": 2, "rack": [0.6, 0.8] })).unwrap();
    assert_eq!(shown(&session, id)["tiles"][1]["size"], "0.6");
    // Another size for the extruder: in the places of the one before.
    set(json!({ "nozzle": 2, "size": 0.4 })).unwrap();
    assert_eq!(rack(&session)["sizes"], json!(["0.4", "0.8"]));
    // The printer's own is not written.
    set(json!({ "nozzle": 2, "rack": [0.4, 0.4, 0.4, 0.4, 0.4, 0.4] })).unwrap();
    let kept = std::fs::read_to_string(dir.path().join("settings.json")).unwrap_or_default();
    assert!(!kept.contains("extruder_rack_nozzle_override"), "{kept}");

    // Kept with the printer: there again when it is chosen again.
    set(json!({ "nozzle": 2, "rack": [0.4, 0.6] })).unwrap();
    select(&session, id, X1C);
    assert_eq!(shown(&session, id), Value::Null);
    select(&session, id, H2C);
    assert_eq!(rack(&session)["sizes"], json!(["0.4", "0.6"]));
}

/// "Extruder settings" gives the heads and the rack's slots at once; an
/// entry with nothing in it leaves its extruder as it is, and one that
/// cannot be leaves them all.
#[test]
fn heads_and_rack_slots_are_set_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let models = json!([{ "vendor": H2C.0, "model": H2C.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, H2C);
    let set = |nozzles: Value| {
        let args = json!({ "project": id, "nozzles": nozzles });
        session.call("nozzle_set", &args)
    };
    let now = || {
        let shown = shown(&session, id);
        let tiles = &shown["tiles"];
        (
            tiles[0]["size"].clone(),
            tiles[1]["size"].clone(),
            tiles[1]["rack"]["sizes"].clone(),
        )
    };
    set(json!([{ "size": "0.6", "flow": "Standard" }, { "rack": ["0.4", "0.4", "0.6"] }])).unwrap();
    let both = (json!("0.6"), json!("0.4"), json!(["0.4", "0.4", "0.6"]));
    assert_eq!(now(), both);
    set(json!([{}, {}])).unwrap();
    assert_eq!(now(), both);
    // The left one has no rack, and a rack needs a nozzle.
    for wrong in [
        json!([{ "rack": ["0.4"] }, {}]),
        json!([{ "size": "0.4" }, { "rack": [] }]),
        json!([{ "size": "0.4" }]),
    ] {
        assert!(set(wrong.clone()).is_err(), "{wrong}");
        assert_eq!(now(), both, "{wrong}");
    }
    // Without the extruder's own size in it the first is the extruder's.
    set(json!([{ "size": "0.4" }, { "rack": ["0.6", "0.8"] }])).unwrap();
    let other = (json!("0.4"), json!("0.6"), json!(["0.6", "0.8"]));
    assert_eq!(now(), other);
}

/// A rack of Standard and High Flow nozzles: each place has its flow, a
/// filament may be kept to one, and prints at that of its place. All of it
/// is saved with the project under the reference's names.
#[test]
fn a_rack_of_two_flows_is_set_and_filaments_kept_to_one() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let models = json!([{ "vendor": H2C.0, "model": H2C.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, H2C);
    let part = json!({ "project": id, "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") });
    ask(&session, "scene_edit", part);
    let args = json!({ "project": id, "nozzle": 2, "rack": ["0.4", "0.4", "0.4:High Flow"] });
    ask(&session, "nozzle_set", args);
    let kinds = json!(["Standard", "Standard", "High Flow"]);
    assert_eq!(shown(&session, id)["tiles"][1]["rack"]["kinds"], kinds);
    let pin = |place: Value| {
        let mut args = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 2 });
        for (key, value) in place.as_object().unwrap() {
            args[key] = value.clone();
        }
        session.call("filament_edit", &args)
    };
    assert!(pin(json!({ "kind": "TPU285" })).is_err());
    assert!(pin(json!({ "kind": "High Flow", "size": 0.6 })).is_err());
    let told = |place: Value, name: &str| {
        pin(place).unwrap();
        slice(&session, id, &dir.path().join(name))
    };
    let high = told(json!({ "kind": "High Flow" }), "high.gcode");
    assert!(high.contains("; filament_volume_type = high_flow"));
    let kept = json!({ "size": "", "slot": 0, "kind": "High Flow" });
    assert_eq!(shown(&session, id)["pins"][0], kept);
    let on = |session: &Arc<Session>| shown(session, id)["tiles"][1]["rack"]["filaments"].clone();
    assert_eq!(on(&session), json!([[], [], [1]]));

    let file = dir.path().join("rack.3mf");
    let args = json!({ "project": id, "path": file, "accept": true });
    ask(&session, "project_save", args);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": file }))["id"].as_u64();
    let read = shown(&fresh, read.unwrap());
    assert_eq!(read["tiles"][1]["rack"]["kinds"], kinds);
    assert_eq!(read["pins"][0], kept);

    let usual = told(json!({ "kind": "Standard" }), "usual.gcode");
    assert!(usual.contains("; filament_volume_type = standard"));
    // Which of the two is for the slice to say.
    assert_eq!(on(&session), json!([[], [], []]));
    let slot = told(json!({ "slot": 3 }), "slot.gcode");
    assert!(slot.contains("; filament_volume_type = high_flow"));
    assert_eq!(on(&session), json!([[], [], [1]]));
    assert_eq!(shown(&session, id)["pins"][0]["kind"], "");

    // The extruder's own flow is that of its first nozzle of its size.
    let args =
        json!({ "project": id, "nozzle": 2, "rack": ["0.6", "0.4:High Flow", "0.4:Standard"] });
    ask(&session, "nozzle_set", args);
    let tile = shown(&session, id)["tiles"][1].clone();
    assert_eq!(tile["flow"], "High Flow");
    assert_eq!(
        tile["rack"]["kinds"],
        json!(["Standard", "High Flow", "Standard"])
    );
    let again = json!({ "project": id, "nozzle": 2, "rack": ["0.4"] });
    ask(&session, "nozzle_set", again);
    assert_eq!(
        shown(&session, id)["tiles"][1]["rack"]["kinds"],
        json!(["High Flow"])
    );
}

/// One extruder with a rack, the H3C's: its places are shown and set, the
/// one for 2.85 mm filament stays one, a filament goes on a size or a place
/// of it, and it is saved and sliced so.
#[test]
fn one_extruders_rack_is_set_and_filaments_go_on_its_places() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let h3c = ("BBL", "Bambu Lab H3C");
    let models = json!([{ "vendor": h3c.0, "model": h3c.1 }, { "vendor": X1C.0, "model": X1C.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, X1C);
    let part = json!({ "project": id, "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") });
    ask(&session, "scene_edit", part);
    assert_eq!(shown(&session, id), Value::Null);
    let rack_of = |args: Value| {
        let mut args = args;
        args["project"] = json!(id);
        session.call("nozzle_set", &args)
    };
    // A printer without one has none to set.
    assert!(rack_of(json!({ "nozzle": 1, "rack": [0.4] })).is_err());
    select(&session, id, h3c);
    let now = shown(&session, id);
    assert_eq!((&now["alone"], &now["thick"]), (&json!(true), &json!(true)));
    let mut kinds = vec!["Standard"; 9];
    kinds[7] = "TPU285";
    let takes = json!(["Standard", "High Flow"]);
    let none = vec![Vec::<usize>::new(); 9];
    let usual = json!({ "holds": 9, "sizes": vec!["0.4"; 9], "kinds": kinds, "takes": takes, "filaments": none });
    assert_eq!(now["tiles"][0]["rack"], usual);

    for wrong in [
        json!({ "nozzle": 1, "rack": ["0.4:TPU285"] }),
        json!({ "nozzle": 1, "rack": ["0.4", "0.4:e3d_high_flow"] }),
        json!({ "nozzle": 1, "rack": ["0.6"] }),
        json!({ "nozzle": 1, "size": 0.6 }),
    ] {
        assert!(rack_of(wrong.clone()).is_err(), "{wrong}");
    }
    rack_of(json!({ "nozzle": 1, "rack": ["0.4", "0.6", "0.4:TPU285"] })).unwrap();
    // The filaments print from the one place of the printer's size.
    let mut set = json!({ "holds": 9, "sizes": ["0.4", "0.6", "0.4"], "kinds": ["Standard", "Standard", "TPU285"], "takes": takes, "filaments": [[1, 2, 3, 4], [], []] });
    assert_eq!(shown(&session, id)["tiles"][0]["rack"], set);

    let pin = |place: Value| {
        let mut args = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 1 });
        for (key, value) in place.as_object().unwrap() {
            args[key] = value.clone();
        }
        session.call("filament_edit", &args)
    };
    assert!(pin(json!({ "size": 0.8 })).is_err());
    assert!(pin(json!({ "slot": 4 })).is_err());
    pin(json!({ "size": 0.6 })).unwrap();
    let pinned = json!({ "size": "0.6", "slot": 0, "kind": "" });
    assert_eq!(shown(&session, id)["pins"][0], pinned);
    // The place for 2.85 mm filament goes to the slice as one.
    let gcode = slice(&session, id, &dir.path().join("size.gcode"));
    assert!(
        gcode.contains("; extruder_rack_nozzle_override = \"0.4,0.6,0.4:tpu285\"")
            || gcode.contains("; extruder_rack_nozzle_override = 0.4,0.6,0.4:tpu285")
    );
    // It is laid at the widths of the process for 0.6 mm nozzles.
    assert!(gcode.contains("; LINE_WIDTH: 0.62"));

    // Saved and read again, it is all there.
    let file = dir.path().join("rack.3mf");
    let args = json!({ "project": id, "path": file, "accept": true });
    ask(&session, "project_save", args);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": file }))["id"].as_u64();
    let read = shown(&fresh, read.unwrap());
    set["filaments"] = json!([[2, 3, 4], [1], []]);
    assert_eq!(read["tiles"][0]["rack"], set);
    assert_eq!(read["pins"][0], pinned);

    // On the place for 2.85 mm filament this one is refused, in words.
    pin(json!({ "slot": 3 })).unwrap();
    ask(&session, "slice", json!({ "project": id }));
    let status = loop {
        let status = ask(&session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let why = "The TPU285 nozzle can not print filament 1 (1.75 mm)";
    assert!(status.to_string().contains(why), "{status}");
    pin(json!({ "slot": 1 })).unwrap();
    slice(&session, id, &dir.path().join("slot.gcode"));

    // As the printer has it, it is not written; kept with the printer.
    let all: Vec<Value> = (0..9)
        .map(|at| json!(if at == 7 { "0.4:TPU285" } else { "0.4" }))
        .collect();
    rack_of(json!({ "nozzle": 1, "rack": all })).unwrap();
    let kept = || std::fs::read_to_string(dir.path().join("settings.json")).unwrap_or_default();
    assert!(!kept().contains("extruder_rack_nozzle_override"));
    rack_of(json!({ "nozzle": 1, "rack": ["0.4", "0.4:TPU285"] })).unwrap();
    select(&session, id, X1C);
    assert_eq!(shown(&session, id), Value::Null);
    select(&session, id, h3c);
    let sizes = json!(["0.4", "0.4"]);
    assert_eq!(shown(&session, id)["tiles"][0]["rack"]["sizes"], sizes);
}

/// The other sizes of a rack print with processes of their own: shown, one
/// chosen, taken back, saved, sliced and taken off with their nozzles
/// (PresetBundle.cpp `set_nozzle_process`, a rack slot's).
#[test]
fn a_size_of_a_rack_has_a_process_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let h3c = ("BBL", "Bambu Lab H3C");
    let models = json!([{ "vendor": h3c.0, "model": h3c.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, h3c);
    let part = json!({ "project": id, "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") });
    ask(&session, "scene_edit", part);
    let set = |mut args: Value| {
        args["project"] = json!(id);
        session.call("nozzle_set", &args)
    };
    let row = || shown(&session, id)["rack_sizes"][0].clone();
    assert_eq!(shown(&session, id)["rack_sizes"], json!([]));
    set(json!({ "nozzle": 1, "rack": ["0.4", "0.6"] })).unwrap();
    let pin = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 1, "size": 0.6 });
    ask(&session, "filament_edit", pin);

    let (usual, thin) = (
        "0.30mm Standard @BBL H3C 0.6 nozzle",
        "0.18mm Balanced Quality @BBL H3C 0.6 nozzle",
    );
    let now = row();
    assert_eq!((&now["nozzle"], &now["size"]), (&json!(1), &json!("0.6")));
    assert_eq!(now["process"]["name"], usual);
    assert_eq!(now["process"]["chosen"], false);
    // A process of another size, and a size the rack has not got.
    let four = "0.20mm Standard @BBL H3C";
    assert!(set(json!({ "nozzle": 1, "size": 0.6, "process": four })).is_err());
    assert!(set(json!({ "nozzle": 1, "size": 0.8, "process": thin })).is_err());
    set(json!({ "nozzle": 1, "size": 0.6, "process": thin })).unwrap();
    let chosen = |at: &Value| {
        (
            at["process"]["name"].clone(),
            at["process"]["chosen"].clone(),
        )
    };
    assert_eq!(chosen(&row()), (json!(thin), json!(true)));
    // The extruder's own process is not touched.
    assert_eq!(shown(&session, id)["tiles"][0]["process"]["chosen"], false);
    ask(&session, "undo", json!({ "project": id }));
    assert_eq!(chosen(&row()), (json!(usual), json!(false)));
    ask(&session, "redo", json!({ "project": id }));
    assert_eq!(chosen(&row()), (json!(thin), json!(true)));

    let gcode = slice(&session, id, &dir.path().join("thin.gcode"));
    assert!(gcode.contains("0.18mm Balanced Quality @BBL H3C 0.6 nozzle"));
    assert!(!gcode.contains(usual));
    let file = dir.path().join("rack.3mf");
    let args = json!({ "project": id, "path": file, "accept": true });
    ask(&session, "project_save", args);
    let fresh = self::session(&dir.path().join("other"));
    let read = ask(&fresh, "project_open", json!({ "path": file }))["id"].as_u64();
    let read = shown(&fresh, read.unwrap());
    assert_eq!(chosen(&read["rack_sizes"][0]), (json!(thin), json!(true)));

    // Without a 0.6 mm nozzle in the rack it goes, and that is said.
    let all = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 0 });
    ask(&session, "filament_edit", all);
    set(json!({ "nozzle": 1, "rack": ["0.4", "0.8"] })).unwrap();
    // One extruder's rack has a row for what prints from it.
    assert_eq!(shown(&session, id)["rack_sizes"], json!([]));
    let pin = json!({ "project": id, "op": "nozzle", "filament": 1, "nozzle": 1, "size": 0.8 });
    ask(&session, "filament_edit", pin);
    let now = shown(&session, id);
    assert_eq!(now["rack_sizes"][0]["size"], "0.8");
    assert_eq!(
        now["dropped"],
        json!([{ "nozzle": "T1:0.6", "process": thin }])
    );
}

/// One nozzle's flow: chosen where the printer takes High Flow nozzles, and
/// every filament prints at it.
#[test]
fn a_single_nozzles_flow_is_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let h2s = ("BBL", "Bambu Lab H2S");
    let models = [U1, X1C, h2s].map(|(vendor, model)| json!({ "vendor": vendor, "model": model }));
    ask(&session, "printers_save", json!({ "models": models }));
    let id = new_project(&session);
    select(&session, id, X1C);
    let flow = || ask(&session, "settled", json!({ "project": id }))["nozzle_flow"].clone();
    // One that takes Standard nozzles only.
    assert_eq!(
        flow(),
        json!({ "flow": "Standard", "flows": ["Standard"], "summary": "0.4" })
    );
    select(&session, id, h2s);
    let both = json!({ "flow": "Standard", "flows": ["Standard", "High Flow"], "summary": "0.4" });
    assert_eq!(flow(), both);
    let set = |flow: &str| {
        let args = json!({ "project": id, "nozzle": 1, "flow": flow });
        session.call("nozzle_set", &args)
    };
    assert!(set("TPU285").is_err());
    set("High Flow").unwrap();
    assert_eq!(flow()["flow"], "High Flow");
    let size = json!({ "project": id, "nozzle": 1, "size": 0.6 });
    assert!(session.call("nozzle_set", &size).is_err());
    // A printer with several has it on its tiles.
    select(&session, id, U1);
    assert_eq!(flow(), Value::Null);
    select(&session, id, h2s);
    assert_eq!(flow()["flow"], "High Flow");
}

/// On a High Flow nozzle a filament prints with its values for that flow:
/// they are the ones shown, and what is set over them is told by them.
#[test]
fn a_filaments_values_are_those_of_the_flow_it_prints_with() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    let presets = json!({ "project": id, "filaments": ["Snapmaker ASA @U1 0.4 nozzle", "Snapmaker ASA @U1 0.4 nozzle"] });
    ask(&session, "project_set", presets);
    let shown = |filament: usize| {
        let asked = json!({ "project": id, "kind": "filament", "filament": filament });
        let answer = ask(&session, "settings", asked);
        let heat = answer["values"]["nozzle_temperature"].clone();
        (heat, answer["reads"].clone(), answer["changed"].clone())
    };
    let standard = (json!("270"), Value::Null, json!(0));
    assert_eq!(shown(1), standard);
    set(&session, id, 1, "0.4", "High Flow");
    let high = (json!("280"), json!("High flow"), json!(0));
    assert_eq!([shown(1), shown(2)], [high.clone(), standard]);
    let to = |value: Value| {
        json!({ "project": id, "kind": "filament", "filament": 1,
                "key": "nozzle_temperature", "value": value })
    };
    ask(&session, "settings_set", to(json!(275)));
    assert_eq!(shown(1).0, "280", "the preset's own");
    assert_eq!(shown(1).2, 1);
    ask(&session, "settings_set", to(Value::Null));
    assert_eq!(shown(1), high);
}

/// A value typed for one flow or one nozzle size holds for those nozzles:
/// shown there, told apart from the rest, and given back.
#[test]
fn a_filaments_value_is_set_for_one_flow_or_size() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = new_project(&session);
    select(&session, id, U1);
    let presets = json!({ "project": id, "filaments": ["Snapmaker ASA @U1 0.4 nozzle"] });
    ask(&session, "project_set", presets);
    let key = "nozzle_temperature";
    let asked = |flow: &str, size: Value| json!({ "project": id, "kind": "filament", "filament": 1, "flow": flow, "size": size });
    let shown = |flow: &str, size: Value| {
        let answer = ask(&session, "settings", asked(flow, size));
        let of = |map: &str| answer[map][key].as_str().map(str::to_owned);
        (of("set"), of("values").unwrap())
    };
    let put = |flow: &str, size: Value, value: Value| {
        let mut call = asked(flow, size);
        call["key"] = key.into();
        call["value"] = value;
        ask(&session, "settings_set", call)
    };
    let one = |set: Option<&str>, under: &str| (set.map(str::to_owned), under.to_owned());
    assert_eq!(shown("standard", Value::Null), one(None, "270"));
    assert_eq!(shown("high_flow", Value::Null), one(None, "280"));
    // Looked at as any other: over the filament's range it is asked about.
    assert!(put("high_flow", Value::Null, json!(285))["question"].is_object());
    assert_eq!(shown("high_flow", Value::Null), one(None, "280"));
    put("high_flow", Value::Null, json!(275));
    put("both", json!(0.6), json!(262));
    assert_eq!(shown("high_flow", Value::Null), one(Some("275"), "280"));
    assert_eq!(shown("standard", Value::Null), one(None, "270"));
    assert_eq!(shown("both", json!(0.6)), one(Some("262"), "270"));
    assert_eq!(shown("both", json!(0.8)), one(None, "270"));
    assert_eq!(shown("both", Value::Null), one(None, "270"));
    // On a High Flow nozzle it is what the pages show with both flows.
    set(&session, id, 1, "0.4", "High Flow");
    assert_eq!(shown("both", Value::Null), one(Some("275"), "280"));
    // Set for every nozzle, the flow's own goes and the size's stays.
    put("both", Value::Null, json!(265));
    assert_eq!(shown("high_flow", Value::Null), one(None, "265"));
    assert_eq!(shown("both", json!(0.6)), one(Some("262"), "265"));
    // What holds without it is not kept.
    put("both", json!(0.6), json!(265));
    assert_eq!(shown("both", json!(0.6)), one(None, "265"));
    // The bed's temperature is one for every nozzle.
    let mut call = asked("both", json!(0.6));
    call["key"] = "hot_plate_temp".into();
    call["value"] = json!(60);
    let refused = session.call("settings_set", &call).unwrap_err();
    assert!(refused.contains("one value for all nozzles"), "{refused}");
}

/// A session on a U1 of 0.4 mm that is connected to a mock with these
/// nozzles.
fn connected(
    dir: &Path,
    nozzles: [(f64, &'static str); 4],
) -> (Arc<Session>, crate::hosts::mock::Printer) {
    let (printer, _) = crate::hosts::mock::u1(crate::hosts::mock::U1Setup {
        nozzles,
        ..Default::default()
    });
    let session = session(dir);
    let u1 = json!({ "vendor": U1.0, "model": U1.1, "variant": "0.4" });
    ask(&session, "printer_select", u1);
    ask(
        &session,
        "print_host_set",
        json!({ "host_type": "octoprint", "print_host": printer.address() }),
    );
    (session, printer)
}

/// The preset a project is on, and each nozzle's size and flow.
fn on(session: &Arc<Session>) -> (String, Vec<(f64, String)>) {
    let project = ask(session, "project", json!({}));
    let settled = ask(session, "settled", json!({}));
    let tiles = settled["nozzles"]["tiles"].as_array().unwrap();
    let tile = |tile: &Value| {
        let size = &tile["size"];
        let size = size.as_f64().or_else(|| size.as_str()?.parse().ok());
        (size.unwrap(), tile["flow"].as_str().unwrap().to_owned())
    };
    (
        project["choices"]["machine"].as_str().unwrap().to_owned(),
        tiles.iter().map(tile).collect(),
    )
}

fn sizes_of(session: &Arc<Session>) -> Vec<f64> {
    on(session).1.into_iter().map(|(size, _)| size).collect()
}

#[test]
fn a_u1s_nozzles_of_one_size_choose_its_preset() {
    let dir = tempfile::tempdir().unwrap();
    // The one it says nothing of is taken to be like the others.
    let (session, printer) = connected(
        dir.path(),
        [(0.6, "high_flow"), (0.6, "standard"), (0.0, ""), (0.6, "")],
    );
    let before = on(&session);
    let done = ask(&session, "nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(
        done["said"],
        json!([
            "Nozzle settings synchronized successfully",
            "Nozzle sizes in this project: 0.6, 0.6, 0.6, 0.6 mm."
        ])
    );
    let (machine, nozzles) = on(&session);
    assert_eq!(machine, "Snapmaker U1 (0.6 nozzle)");
    assert!(nozzles.iter().all(|(size, _)| *size == 0.6), "{nozzles:?}");
    let flows: Vec<&str> = nozzles.iter().map(|(_, flow)| flow.as_str()).collect();
    assert_eq!(flows, ["High Flow", "Standard", "Standard", "Standard"]);
    // Only asked, and one step of the history.
    assert!(
        printer
            .got
            .lock()
            .unwrap()
            .iter()
            .all(|got| got.method == "GET")
    );
    assert_eq!(ask(&session, "nozzle_sync", json!({}))["changed"], false);
    ask(&session, "undo", json!({}));
    assert_eq!(on(&session), before);
}

#[test]
fn a_u1s_mixed_nozzles_go_on_their_toolheads() {
    // A mix the model has a preset for.
    let dir = tempfile::tempdir().unwrap();
    let mix = [(0.4, ""), (0.4, ""), (0.6, ""), (0.6, "")];
    let (session, _printer) = connected(dir.path(), mix);
    let done = ask(&session, "nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(on(&session).0, "Snapmaker U1 (0.4+0.6 nozzle)");
    assert_eq!(sizes_of(&session), [0.4, 0.4, 0.6, 0.6]);

    // One it has none for: the person says what the preset is of.
    let dir = tempfile::tempdir().unwrap();
    let mix = [(0.6, ""), (0.4, ""), (0.8, ""), (0.4, "")];
    let (session, _printer) = connected(dir.path(), mix);
    let before = on(&session);
    let asked = ask(&session, "nozzle_sync", json!({}));
    assert_eq!(asked["pick"]["title"], "Set Nozzle Diameter");
    assert_eq!(asked["pick"]["sizes"], json!(["0.4", "0.6", "0.8"]));
    assert_eq!(on(&session), before);
    // A size the printer has not got is asked about again.
    let other = ask(&session, "nozzle_sync", json!({ "base": "0.2" }));
    assert!(other["pick"].is_object(), "{other}");
    let done = ask(&session, "nozzle_sync", json!({ "base": "0.6" }));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(on(&session).0, "Snapmaker U1 (0.6 nozzle)");
    assert_eq!(sizes_of(&session), [0.6, 0.4, 0.8, 0.4]);
    ask(&session, "undo", json!({}));
    assert_eq!(on(&session), before);
}

#[test]
fn a_u1_that_says_no_nozzles_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let alone = session(dir.path());
    let u1 = json!({ "vendor": U1.0, "model": U1.1, "variant": "0.4" });
    ask(&alone, "printer_select", u1);
    let said = ask(&alone, "nozzle_sync", json!({}))["problem"].to_string();
    assert!(said.contains("Printer not connected."), "{said}");

    let dir = tempfile::tempdir().unwrap();
    let (session, printer) = connected(dir.path(), [(0.0, ""); 4]);
    let before = on(&session);
    let said = ask(&session, "nozzle_sync", json!({}))["problem"].to_string();
    assert!(said.contains("No nozzle information detected."), "{said}");
    let asked = printer.got.lock().unwrap().last().unwrap().url.clone();
    assert!(asked.contains("machine/system_info"), "{asked}");
    assert_eq!(on(&session), before);
}
