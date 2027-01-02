//! Which place of a process's lists a nozzle flow is, for the layouts the
//! reference ships, and the values set, kept, given back and saved apart.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use edge_config::Settings;
use serde_json::{Value, json};

use super::{Flow, Layout, Place, Whose};
use crate::api::Session;

fn layout(json: Value) -> (Layout, Settings) {
    let settings = Settings::from_json(&json.to_string()).unwrap();
    (Layout::of(&settings), settings)
}

fn at(layout: &Layout, size: usize, nozzle: usize, flow: Flow) -> Option<usize> {
    let nozzle = Whose::Nozzle(nozzle);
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

/// A project of one filament on a printer (one starts with a filament for
/// each nozzle).
fn on(session: &Arc<Session>, (vendor, model): (&str, &str)) -> u64 {
    let id = ask(session, "project_new", json!({}))["id"]
        .as_u64()
        .unwrap();
    select(session, id, (vendor, model));
    one_filament(session, id);
    id
}

fn one_filament(session: &Arc<Session>, id: u64) {
    while ask(session, "flush_volumes", json!({ "project": id }))["count"] != 1 {
        let last = json!({ "project": id, "op": "remove_last" });
        ask(session, "filament_edit", last);
    }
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
    // Nozzles that differ, and no map by hand: the slice decides.
    let known = || ask(&session, "process", json!({ "project": id }))["flows"]["known"].clone();
    assert_eq!(known(), true);
    let args = json!({ "project": id, "nozzle": 1, "flow": "Standard" });
    ask(&session, "nozzle_set", args);
    assert_eq!(readers(), (json!([]), json!([])));
    assert_eq!(known(), false);
}

/// "Avoid nozzle reach zones": offered where one nozzle alone reaches some
/// of the bed, kept for when such a printer comes back, and the scene is
/// told what the bed is marked with.
#[test]
fn arranging_clear_of_what_one_nozzle_reaches_is_offered_where_it_matters() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, H2D);
    let options = |session: &Arc<Session>| {
        let options = ask(session, "arrange_options", json!({ "project": id }));
        (
            options["reach_zones"] == true,
            options["avoid_reach"] == true,
        )
    };
    let marks = || {
        let bed = ask(&session, "scene", json!({ "project": id }))["bed"].clone();
        let pieces = |of: &Value| of.as_array().unwrap().len();
        (pieces(&bed["excluded"]), pieces(&bed["one_nozzle"]))
    };
    assert_eq!(options(&session), (true, false));
    assert_eq!(marks().1, 2);
    let args = json!({ "project": id, "avoid_reach": true });
    ask(&session, "arrange_options_set", args);
    assert_eq!(options(&session), (true, true));
    select(&session, id, X1C);
    assert_eq!(options(&session), (false, false));
    assert_eq!(marks(), (1, 0));
    select(&session, id, H2D);
    assert_eq!(options(&session), (true, true));
    ask(&session, "arrange_options_reset", json!({ "project": id }));
    assert_eq!(options(&session), (true, false));
}

/// A part of the bed kept clear that is typed over the printer's own is
/// drawn as the slice has it, on every make of printer, and the page is told
/// that the bed is another.
#[test]
fn an_excluded_area_typed_in_is_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, X1C);
    let drawn = || {
        let excluded = ask(&session, "scene", json!({ "project": id }))["bed"]["excluded"].clone();
        let corners = (excluded.as_array().unwrap().iter())
            .flat_map(|piece| piece.as_array().unwrap())
            .map(|at| [at[0].as_f64().unwrap(), at[1].as_f64().unwrap()]);
        corners.fold(None, |all: Option<[f64; 4]>, [x, y]| {
            let [a, b, c, d] = all.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        })
    };
    let told = || ask(&session, "settled", json!({ "project": id }))["printer"]["excluded"].clone();
    let printers = [X1C, H2D, U1, ("Elegoo", "Elegoo Centauri Carbon")];
    let models: Vec<Value> = (printers.iter())
        .map(|(vendor, model)| json!({ "vendor": vendor, "model": model }))
        .collect();
    ask(&session, "printers_save", json!({ "models": models }));
    for printer in printers {
        select(&session, id, printer);
        let name = printer.1;
        let own = (drawn(), told());
        let set = json!({ "project": id, "kind": "printer", "key": "bed_exclude_area",
            "value": "30x40,60x40,60x90,30x90" });
        ask(&session, "settings_set", set);
        assert_eq!(drawn(), Some([30.0, 40.0, 60.0, 90.0]), "{name}");
        assert_ne!(told(), own.1, "{name}");
        // None at all over the printer's own.
        let set = json!({ "project": id, "kind": "printer", "key": "bed_exclude_area",
            "value": "0x0" });
        ask(&session, "settings_set", set);
        assert_eq!(drawn(), None, "{name}");
        let reset = json!({ "project": id, "kind": "printer", "key": "bed_exclude_area",
            "value": null });
        ask(&session, "settings_set", reset);
        assert_eq!((drawn(), told()), own, "{name}");
    }
}

/// Where a project is printed in Copy or Mirror mode (the Sovol M1D), the
/// copy's part of the bed is drawn as kept clear and nothing is arranged on
/// it (Plater.cpp `set_bed_shape`).
#[test]
fn the_part_of_the_bed_a_copy_is_laid_on_is_kept_clear() {
    const M1D: (&str, &str) = ("Sovol", "Sovol M1D");
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let models = json!([{ "vendor": M1D.0, "model": M1D.1 }, { "vendor": U1.0, "model": U1.1 }]);
    ask(&session, "printers_save", json!({ "models": models }));
    let path = dir.path().join("plain.3mf");
    let plain = dir.path().join("plain.stl");
    // In the middle of the bed, half of it on the copy's part.
    let stl = crate::api::edit::tests::boxes(&plain, &[([160.0, 140.0, 0.0], [40.0, 20.0, 4.0])]);
    let id = (ask(&session, "project_open", json!({ "path": stl }))["id"].as_u64()).unwrap();
    select(&session, id, M1D);
    let save = json!({ "project": id, "path": path, "accept": true });
    ask(&session, "project_save", save);

    let in_mode = |mode: &str| {
        let out = dir.path().join(format!("{mode}.3mf"));
        let mut from = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut to = zip::ZipWriter::new(std::fs::File::create(&out).unwrap());
        for at in 0..from.len() {
            let mut entry = from.by_index(at).unwrap();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
            let name = entry.name().unwrap().into_owned();
            if name.ends_with("project_settings.config") {
                let mut own: Value = serde_json::from_slice(&bytes).unwrap();
                own["print_mode"] = json!(mode);
                bytes = serde_json::to_vec(&own).unwrap();
            }
            to.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut to, &bytes).unwrap();
        }
        to.finish().unwrap();
        (ask(&session, "project_open", json!({ "path": out }))["id"].as_u64()).unwrap()
    };
    let kept_from = |id: u64| {
        let bed = ask(&session, "scene", json!({ "project": id }))["bed"]["excluded"].clone();
        (bed.as_array().unwrap().iter())
            .flat_map(|piece| piece.as_array().unwrap())
            .map(|at| at[0].as_f64().unwrap())
            .reduce(f64::min)
    };
    let right_end = |id: u64| {
        let args = json!({ "project": id, "op": "arrange", "all": true });
        let scene = ask(&session, "scene_edit", args)["scene"].clone();
        let reach = &scene["placings"][0]["box"][1];
        reach[0].as_f64().unwrap()
    };
    for (mode, from) in [("copy", 178.0), ("mirror", 138.0)] {
        let id = in_mode(mode);
        assert_eq!(kept_from(id), Some(from), "{mode}");
        let told = ask(&session, "settled", json!({ "project": id }))["printer"].clone();
        let corner = format!("{from}x0");
        assert!(told["excluded"].as_str().unwrap().starts_with(&corner));
        assert!(right_end(id) <= from, "{mode}: {}", right_end(id));
        // Another printer has no such mode.
        select(&session, id, U1);
        assert_eq!(kept_from(id), None, "{mode}");
    }
    for mode in ["multi", "single"] {
        let id = in_mode(mode);
        assert_eq!(kept_from(id), None, "{mode}");
        assert!(right_end(id) > 178.0, "{mode}");
    }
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
    one_filament(&session, id);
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

/// A project of Bambu Studio's says only which nozzles are fitted; opened
/// with its own settings it prints, and is shown, at their flow.
#[test]
fn an_opened_bambu_project_shows_the_flow_of_its_nozzles() {
    let dir = tempfile::tempdir().unwrap();
    let opened = |nozzles: Value, flow: &str| {
        let path = dir.path().join("bambu.3mf");
        let from = reference("tests/data/bambu_compat_3mf/auto_pa_line_dual.3mf");
        let mut from = zip::ZipArchive::new(std::fs::File::open(from).unwrap()).unwrap();
        let mut to = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for at in 0..from.len() {
            let mut entry = from.by_index(at).unwrap();
            let name = entry.name().unwrap().into_owned();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
            if name == "Metadata/project_settings.config" {
                let mut held: Value = serde_json::from_slice(&bytes).unwrap();
                held["nozzle_volume_type"] = nozzles.clone();
                held["outer_wall_speed"] = json!(["200", "500", "200", "500"]);
                bytes = serde_json::to_vec(&held).unwrap();
            }
            to.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut to, &bytes).unwrap();
        }
        to.finish().unwrap();
        let session = Arc::new(Session::with_settings(None, None));
        let id = ask(&session, "project_open", json!({ "path": path }))["id"].clone();
        let view = ask(&session, "process", json!({ "project": id, "flow": flow }));
        let readers = |flow: usize| {
            let filaments = view["flows"]["flows"][flow]["filaments"].as_array();
            filaments.map_or(0, Vec::len)
        };
        let wall = view["values"]["outer_wall_speed"].clone();
        (wall, readers(0), readers(1))
    };
    let high = json!(["High Flow", "High Flow"]);
    assert_eq!(opened(high, "high_flow"), (json!("500"), 0, 8));
    let plain = json!(["Standard", "Standard"]);
    let (_, standard, high) = opened(plain, "standard");
    assert_eq!((standard, high), (8, 0));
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
    // Its first extruder's two flows, by their names.
    select(&session, id, U1);
    assert_eq!(
        &sliced_with(&session, id, "outer_wall_speed")[..2],
        [was[0].as_str(), "333"]
    );
    // A printer without the flow: left out, and not counted.
    select(&session, id, A1);
    let plain = ask(&session, "process", json!({ "project": id }));
    if plain["flows"].is_null() {
        let names = plain["set"].as_object().unwrap();
        assert!(names.keys().all(|name| !name.contains('#')), "{names:?}");
        assert_eq!(plain["changed"], names.len());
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

/// The outer wall's speeds (mm/s) by the tool that prints it, below and
/// above `z` mm.
fn walls(gcode: &str, z: f64) -> [std::collections::BTreeMap<usize, Vec<u32>>; 2] {
    let mut found: [std::collections::BTreeMap<usize, Vec<u32>>; 2] = Default::default();
    let (mut tool, mut feed, mut height, mut wall) = (0, 0.0, 0.0, false);
    for line in gcode.lines() {
        let number = |word: char| -> Option<f64> {
            (line.split(';').next()?.split_whitespace())
                .find_map(|part| part.strip_prefix(word))
                .and_then(|number| number.parse().ok())
        };
        if let Some(new) = line.strip_prefix('T').and_then(|n| n.trim().parse().ok()) {
            tool = new;
        } else if let Some(kind) = line.strip_prefix(";TYPE:") {
            wall = kind == "Outer wall";
        } else if let Some(top) = line.strip_prefix(";Z:") {
            height = top.trim().parse().unwrap();
        } else if line.starts_with("G1 ") || line.starts_with("G2 ") || line.starts_with("G3 ") {
            feed = number('F').unwrap_or(feed);
            if wall && number('X').is_some() && number('E').is_some_and(|e| e > 0.0) {
                let speeds = found[usize::from(height > z)].entry(tool).or_default();
                let speed = (feed / 60.0).round() as u32;
                if !speeds.contains(&speed) {
                    speeds.push(speed);
                }
            }
        }
    }
    found
}

fn gcode(session: &Arc<Session>, id: u64) -> String {
    ask(session, "slice", json!({ "project": id }));
    loop {
        let status = ask(session, "status", json!({ "project": id }));
        if status["state"] != "slicing" {
            assert_eq!(status["state"], "done", "{status}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (done, _) = session.done(&json!({ "project": id })).unwrap();
    String::from_utf8_lossy(&done.gcode.as_ref().unwrap().text).into_owned()
}

/// Two objects in two filaments, the second filament put by hand on the
/// third tool, the only one with a High Flow nozzle: what is set for High
/// flow, for the process, the object, a height range or a part, is printed
/// by that tool alone, and by the project saved and opened again.
#[test]
fn a_high_flow_value_reaches_only_what_a_high_flow_nozzle_prints() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let model = reference("tests/data/support_corpus/twopart_groups.3mf");
    let id = (ask(&session, "project_open", json!({ "path": model }))["id"].as_u64()).unwrap();
    select(&session, id, U1);
    let edit = |args: Value| {
        let mut all = json!({ "project": id });
        for (key, value) in args.as_object().unwrap() {
            all[key] = value.clone();
        }
        let call = if all["op"] == "nozzle" {
            "filament_edit"
        } else {
            "scene_edit"
        };
        ask(&session, call, all)
    };
    ask(
        &session,
        "nozzle_set",
        json!({ "project": id, "nozzle": 3, "flow": "High Flow" }),
    );
    edit(json!({ "op": "nozzle", "filament": 2, "nozzle": 3 }));
    for (key, value) in [
        ("enable_overhang_speed", json!(false)),
        ("enable_prime_tower", json!(false)),
        ("only_one_wall_top", json!(false)),
        ("initial_layer_speed", json!(33)),
        ("small_perimeter_speed", json!("100%")),
    ] {
        set(&session, id, "both", key, value);
    }
    for filament in [1, 2] {
        ask(
            &session,
            "settings_set",
            json!({ "project": id, "kind": "filament", "filament": filament, "key": "slow_down_for_layer_cooling", "value": false }),
        );
    }
    set(&session, id, "standard", "outer_wall_speed", json!(71));
    set(&session, id, "high_flow", "outer_wall_speed", json!(61));
    let scene = ask(&session, "scene", json!({ "project": id }));
    let object = scene["objects"][0]["id"].clone();
    let parts: Vec<Value> = (scene["objects"][0]["part_list"].as_array().unwrap().iter())
        .map(|part| part["id"].clone())
        .collect();
    edit(json!({ "op": "part_filament", "object": object, "parts": parts, "filament": 2 }));
    edit(json!({ "op": "add", "path": reference("resources/handy_models/OrcaToleranceTest.stl") }));
    let own = |more: Value, speed: u32| {
        let mut args = json!({ "op": "item_set", "object": object, "flow": "high_flow",
            "key": "outer_wall_speed", "value": speed });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        edit(args);
    };
    // Up to the layer that ends past 2 mm, and above it, by tool: only the
    // third's change.
    let laid = |low: &[u32], high: &[u32]| {
        let text = gcode(&session, id);
        let found = walls(&text, 2.1).map(|by| {
            (by.into_iter())
                .map(|(tool, mut speeds)| {
                    speeds.sort_unstable();
                    (tool, speeds)
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(
            found,
            [
                vec![(0, vec![33, 71]), (2, low.to_vec())],
                vec![(0, vec![71]), (2, high.to_vec())],
            ]
        );
        text
    };
    laid(&[33, 61], &[61]);
    own(json!({}), 52);
    laid(&[33, 52], &[52]);
    edit(json!({ "op": "range_add", "object": object }));
    own(json!({ "range": 0 }), 38);
    laid(&[33, 38], &[52]);
    // The part on the bed, 10 mm high, under two others; a range goes over
    // a part's own (PrintObject.cpp `region_config_from_model_volume`).
    own(json!({ "part": parts[0] }), 43);
    let made = laid(&[33, 38], &[43, 52]);

    let path = dir.path().join("flows.3mf");
    let args = json!({ "project": id, "path": path, "accept": true });
    assert_eq!(ask(&session, "project_save", args)["saved"], true);
    let again = Arc::new(Session::with_settings(None, None));
    let read = (ask(&again, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    // The commands: the file's comments say when it was made.
    let commands = |text: &str| -> Vec<String> {
        (text.lines())
            .filter(|line| !line.is_empty() && !line.starts_with(';'))
            .map(str::to_owned)
            .collect()
    };
    let (made, read) = (commands(&made), commands(&gcode(&again, read)));
    let unlike = made.iter().zip(&read).find(|(made, read)| made != read);
    assert_eq!((made.len(), unlike), (read.len(), None));
}

fn separate(session: &Arc<Session>, id: u64, args: Value) -> Value {
    let mut all = json!({ "project": id });
    for (key, value) in args.as_object().unwrap() {
        all[key] = value.clone();
    }
    ask(session, "process_set", all)
}

fn set_for(session: &Arc<Session>, id: u64, nozzle: usize, key: &str, value: Value) -> Value {
    let args = json!({ "nozzle": nozzle, "flow": "standard", "key": key, "value": value });
    separate(session, id, args)
}

/// "Edit nozzles separately" and "Link nozzles" on a U1, whose processes
/// have a value for each flow alone.
#[test]
fn a_u1s_toolheads_are_given_speeds_of_their_own_and_linked_again() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    let outer = || sliced_with(&session, id, "outer_wall_speed");
    let shown = ask(&session, "process", json!({ "project": id }));
    assert_eq!(shown["separate"]["on"], false);
    assert_eq!(shown["flows"]["nozzles"], json!([]));
    set(&session, id, "standard", "outer_wall_speed", json!(123));

    // Each starts from what it prints with.
    let apart = separate(&session, id, json!({ "separate": true }));
    assert_eq!(apart["separate"]["on"], true, "{apart}");
    let labels: Vec<&Value> = (apart["flows"]["nozzles"].as_array().unwrap().iter())
        .map(|nozzle| &nozzle["label"])
        .collect();
    assert_eq!(labels, ["T1", "T2", "T3", "T4"]);
    let same = ["123", "500", "123", "500", "123", "500", "123", "500"];
    assert_eq!(outer(), same);
    // Of a setting the preset does not name as well.
    assert_eq!(sliced_with(&session, id, "ironing_speed").len(), 8);
    let second = set_for(&session, id, 2, "outer_wall_speed", json!(77));
    assert_eq!(second["set"]["outer_wall_speed"], "77");
    let mut now = same;
    now[2] = "77";
    assert_eq!(outer(), now);
    let args = json!({ "project": id, "nozzle": 3 });
    let third = ask(&session, "process", args);
    assert_eq!(third["set"]["outer_wall_speed"], "123");

    // Linked: asked first, as the others lose theirs.
    let link = json!({ "separate": false, "nozzle": 2 });
    let question = &separate(&session, id, link.clone())["question"];
    assert_eq!(
        question["text"],
        "Use the T2 values for all nozzles? The other nozzles' own values will be discarded."
    );
    assert_eq!(outer(), now);
    let mut no = link.clone();
    no["answers"] = json!(["no"]);
    assert_eq!(separate(&session, id, no)["separate"]["on"], true);
    let mut yes = link.clone();
    yes["answers"] = json!(["yes"]);
    let linked = separate(&session, id, yes);
    assert_eq!(linked["separate"]["on"], false);
    assert_eq!(
        (&linked["set"], &linked["changed"]),
        (&json!({ "outer_wall_speed": "77" }), &json!(1))
    );
    assert_eq!(outer(), ["77", "500"]);

    // Nothing lost, nothing asked; and the preset as it was.
    set(&session, id, "standard", "outer_wall_speed", Value::Null);
    separate(&session, id, json!({ "separate": true }));
    let back = separate(&session, id, json!({ "separate": false }));
    assert_eq!((&back["set"], &back["changed"]), (&json!({}), &json!(0)));

    // Given back to the preset, all of it goes.
    separate(&session, id, json!({ "separate": true }));
    set_for(&session, id, 4, "outer_wall_speed", json!(55));
    let reset = separate(&session, id, json!({ "reset": true }));
    assert_eq!(reset["separate"]["on"], false);
    assert_eq!(outer(), ["200", "500"]);

    // One nozzle: nothing to tell apart.
    select(&session, id, A1);
    let args = json!({ "project": id });
    assert_eq!(ask(&session, "process", args)["separate"], Value::Null);
}

/// What is set for one nozzle stays its own in a preset, a project saved
/// and opened again, and on another printer with several.
#[test]
fn a_nozzles_own_speeds_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let model = reference("resources/handy_models/OrcaToleranceTest.stl");
    let id = (ask(&session, "project_open", json!({ "path": model }))["id"].as_u64()).unwrap();
    select(&session, id, U1);
    separate(&session, id, json!({ "separate": true }));
    set_for(&session, id, 2, "outer_wall_speed", json!(77));
    let now = sliced_with(&session, id, "outer_wall_speed");
    assert_eq!((now.len(), now[2].as_str()), (8, "77"));

    let path = dir.path().join("apart.3mf");
    let args = json!({ "project": id, "path": path });
    assert_eq!(ask(&session, "project_save", args)["saved"], true);
    let again = Arc::new(Session::with_settings(None, None));
    let read = (ask(&again, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    assert_eq!(sliced_with(&again, read, "outer_wall_speed"), now);
    let args = json!({ "project": read, "nozzle": 2 });
    let shown = ask(&again, "process", args);
    assert_eq!(shown["separate"]["on"], true);
    assert_eq!(shown["values"]["outer_wall_speed"], "77");
    // A file's own, linked over it and saved so.
    let args = json!({ "separate": false, "nozzle": 2, "answers": ["yes"] });
    assert_eq!(separate(&again, read, args)["separate"]["on"], false);
    assert_eq!(sliced_with(&again, read, "process_extruder_values"), ["0"]);
    let path = dir.path().join("linked.3mf");
    let args = json!({ "project": read, "path": path });
    assert_eq!(ask(&again, "project_save", args)["saved"], true);
    let third = Arc::new(Session::with_settings(None, None));
    let read = (ask(&third, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    let shown = ask(&third, "process", json!({ "project": read }));
    assert_eq!(shown["separate"]["on"], false);
    assert_eq!(shown["values"]["outer_wall_speed"], "77");

    // The right nozzle of an H2D is its second.
    select(&session, id, H2D);
    let args = json!({ "project": id, "nozzle": 2 });
    let shown = ask(&session, "process", args);
    assert_eq!(shown["separate"]["on"], true);
    assert_eq!(shown["set"]["outer_wall_speed"], "77");
    select(&session, id, U1);
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), now);

    let args = json!({ "project": id, "kind": "process", "name": "Apart" });
    ask(&session, "preset_save", args);
    let args = json!({ "project": id, "nozzle": 2 });
    let shown = ask(&session, "process", args);
    assert_eq!(
        (&shown["name"], &shown["changed"]),
        (&json!("Apart"), &json!(0))
    );
    assert_eq!(shown["separate"]["on"], true);
    assert_eq!(shown["values"]["outer_wall_speed"], "77");
    // Linked over a preset that has them apart, and apart again.
    let args = json!({ "separate": false, "nozzle": 2, "answers": ["yes"] });
    separate(&session, id, args);
    let linked = sliced_with(&session, id, "outer_wall_speed");
    assert_eq!(linked[0], "77");
    separate(&session, id, json!({ "separate": true }));
    let apart = sliced_with(&session, id, "outer_wall_speed");
    assert!(
        apart.iter().step_by(2).all(|speed| speed == "77"),
        "{apart:?}"
    );
}

/// Two filaments on two toolheads, each at its own toolhead's speed.
#[test]
fn a_toolhead_prints_at_its_own_speed() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let model = reference("tests/data/support_corpus/twopart_groups.3mf");
    let id = (ask(&session, "project_open", json!({ "path": model }))["id"].as_u64()).unwrap();
    select(&session, id, U1);
    for (key, value) in [
        ("enable_overhang_speed", json!(false)),
        ("enable_prime_tower", json!(false)),
        ("only_one_wall_top", json!(false)),
        ("initial_layer_speed", json!(33)),
        ("small_perimeter_speed", json!("100%")),
    ] {
        set(&session, id, "both", key, value);
    }
    for filament in [1, 2] {
        ask(
            &session,
            "settings_set",
            json!({ "project": id, "kind": "filament", "filament": filament, "key": "slow_down_for_layer_cooling", "value": false }),
        );
    }
    let scene = ask(&session, "scene", json!({ "project": id }));
    let object = scene["objects"][0]["id"].clone();
    let part = scene["objects"][0]["part_list"][0]["id"].clone();
    ask(
        &session,
        "scene_edit",
        json!({ "project": id, "op": "part_filament", "object": object, "parts": [part], "filament": 2 }),
    );
    separate(&session, id, json!({ "separate": true }));
    set_for(&session, id, 1, "outer_wall_speed", json!(71));
    set_for(&session, id, 2, "outer_wall_speed", json!(61));
    let [_, above] = walls(&gcode(&session, id), 0.5);
    let above: Vec<_> = above.into_iter().collect();
    assert_eq!(above, [(0, vec![71]), (1, vec![61])]);
}

#[test]
fn a_place_by_nozzle_size_is_the_one_the_engine_reads() {
    let (layout, settings) = layout(json!({
        "process_flow_support": ["standard", "high_flow"],
        "print_extruder_id": ["0", "0", "0", "0"],
        "print_extruder_variant": [
            "Direct Drive Standard", "Direct Drive High Flow",
            "Direct Drive Standard", "Direct Drive High Flow",
        ],
        "print_extruder_nozzle_diameter": ["0.4", "0.4", "0.6", "0.6"],
        "nozzle_diameter": ["0.4", "0.6", "0.4", "0.6"],
        "filament_diameter": vec!["1.75"; 4],
        "filament_map": ["1", "2", "3", "4"],
        "filament_volume_type": ["standard", "standard", "high_flow", "high_flow"],
    }));
    assert_eq!(layout.sizes(), ["0.4", "0.6"]);
    let places = [
        (Whose::Size(400), Flow::Standard, "a#standard@0.4mm"),
        (Whose::Size(600), Flow::Standard, "a#standard@0.6mm"),
        (Whose::Size(400), Flow::High, "a#high_flow@0.4mm"),
        (Whose::Size(600), Flow::High, "a#high_flow@0.6mm"),
    ];
    for (filament, (nozzle, flow, name)) in places.into_iter().enumerate() {
        let place = Place { nozzle, flow };
        assert_eq!(
            layout.at(4, place),
            Some(super::process_entry(&settings, 4, filament)),
            "filament {filament}"
        );
        assert_eq!(place.name("a"), name);
        assert_eq!(super::split(name), ("a", Some(place)));
    }
    // A nozzle's own by its number is not one of them.
    assert_eq!(at(&layout, 4, 1, Flow::Standard), None);
}

fn size_of(session: &Arc<Session>, id: u64, nozzle: usize, size: f64) {
    let args = json!({ "project": id, "nozzle": nozzle, "size": size });
    ask(session, "nozzle_set", args);
}

/// "Edit by nozzle size" and "Link nozzle sizes" on a U1 with a toolhead of
/// another size.
#[test]
fn a_process_is_given_speeds_for_each_nozzle_size_and_linked_again() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let id = on(&session, U1);
    let outer = || sliced_with(&session, id, "outer_wall_speed");
    let shown = || ask(&session, "process", json!({ "project": id }));
    // One size: nothing to pick from.
    assert_eq!(shown()["by_size"], Value::Null);
    let args = json!({ "project": id, "by_size": true });
    assert!(session.call("process_set", &args).is_err());
    size_of(&session, id, 2, 0.6);
    assert_eq!(shown()["by_size"]["on"], false);
    set(&session, id, "standard", "outer_wall_speed", json!(123));

    let apart = separate(&session, id, json!({ "by_size": true }));
    assert_eq!(apart["by_size"]["on"], true, "{apart}");
    assert_eq!(apart["flows"]["by_size"], true);
    let labels: Vec<&Value> = (apart["flows"]["nozzles"].as_array().unwrap().iter())
        .map(|nozzle| &nozzle["label"])
        .collect();
    assert_eq!(labels, ["0.4 mm", "0.6 mm"]);
    assert_eq!(outer(), ["123", "500", "123", "500"]);
    // The nozzles cannot be told apart as well.
    assert!(apart["separate"]["refused"].is_string());
    let args = json!({ "project": id, "separate": true });
    assert!(session.call("process_set", &args).is_err());

    let second = set_for(&session, id, 2, "outer_wall_speed", json!(77));
    assert_eq!(second["set"]["outer_wall_speed"], "77");
    assert_eq!(outer(), ["123", "500", "77", "500"]);
    // T2 prints with the process of its size until it is given this one:
    // the page says so.
    let notes = second["by_size"]["notes"].to_string();
    assert!(notes.contains("the 0.6 mm nozzles'"), "{notes}");
    assert!(notes.contains("T2 prints with"), "{notes}");
    // A size there are no values for.
    size_of(&session, id, 3, 0.8);
    let notes = shown()["by_size"]["notes"].to_string();
    assert!(notes.contains("no values for 0.8 mm"), "{notes}");
    // What it says is what the engine does.
    size_of(&session, id, 3, 0.4);

    // The list of what is changed names the size.
    let args = json!({ "project": id, "kind": "process" });
    let changes = ask(&session, "preset_changes", args).to_string();
    assert!(
        changes.contains("outer_wall_speed#standard@0.6mm"),
        "{changes}"
    );
    assert!(changes.contains(r#""size":"0.6""#), "{changes}");

    // Linked: asked first, as the other loses its own.
    let link = json!({ "by_size": false, "nozzle": 2 });
    let question = &separate(&session, id, link.clone())["question"];
    assert_eq!(
        question["text"],
        "Use the 0.6 mm values for all nozzle sizes? The other sizes' own values will be discarded."
    );
    let mut no = link.clone();
    no["answers"] = json!(["no"]);
    assert_eq!(separate(&session, id, no)["by_size"]["on"], true);
    let mut yes = link;
    yes["answers"] = json!(["yes"]);
    let linked = separate(&session, id, yes);
    assert_eq!(linked["by_size"]["on"], false);
    assert_eq!(linked["set"], json!({ "outer_wall_speed": "77" }));
    assert_eq!(outer(), ["77", "500"]);

    // Edited by nozzle, not by size as well; and all of it given back.
    separate(&session, id, json!({ "separate": true }));
    assert!(shown()["by_size"]["refused"].is_string());
    let args = json!({ "project": id, "by_size": true });
    assert!(session.call("process_set", &args).is_err());
    let reset = separate(&session, id, json!({ "reset": true }));
    assert_eq!(reset["separate"]["on"], false);
    assert_eq!(outer(), ["200", "500"]);
}

/// What is set for one size stays that size's in the project file, in a
/// preset and on another printer.
#[test]
fn a_nozzle_sizes_own_speeds_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let session = session(dir.path());
    let model = reference("resources/handy_models/OrcaToleranceTest.stl");
    let id = (ask(&session, "project_open", json!({ "path": model }))["id"].as_u64()).unwrap();
    select(&session, id, U1);
    size_of(&session, id, 2, 0.6);
    separate(&session, id, json!({ "by_size": true }));
    set_for(&session, id, 2, "outer_wall_speed", json!(77));
    let now = sliced_with(&session, id, "outer_wall_speed");
    assert_eq!(now, ["200", "500", "77", "500"]);
    let sizes = |session: &Arc<Session>, id: u64| {
        let args = json!({ "project": id, "nozzle": 2 });
        let shown = ask(session, "process", args);
        assert_eq!(shown["by_size"]["on"], true, "{}", shown["by_size"]);
        // Set over what is under the pages, or there already.
        let of = |from: &str| shown[from]["outer_wall_speed"].as_str().map(str::to_owned);
        assert_eq!(of("set").or(of("values")).as_deref(), Some("77"));
        shown
    };

    let path = dir.path().join("sizes.3mf");
    let args = json!({ "project": id, "path": path });
    assert_eq!(ask(&session, "project_save", args)["saved"], true);
    // Without the presets it was saved with, and with them.
    let bare = Arc::new(Session::with_settings(None, None));
    let read = (ask(&bare, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    assert_eq!(sliced_with(&bare, read, "outer_wall_speed"), now);
    assert_eq!(sizes(&bare, read)["source"], "project");
    let on = (ask(&session, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    assert_eq!(sliced_with(&session, on, "outer_wall_speed"), now);
    let shown = sizes(&session, on);
    assert_eq!(shown["source"], "presets");
    assert_eq!(shown["set"]["outer_wall_speed"], "77");
    // A file's own, linked over it and saved so.
    let args = json!({ "by_size": false, "nozzle": 2, "answers": ["yes"] });
    assert_eq!(separate(&bare, read, args)["by_size"]["on"], false);
    let path = dir.path().join("linked.3mf");
    let args = json!({ "project": read, "path": path });
    assert_eq!(ask(&bare, "project_save", args)["saved"], true);
    let third = Arc::new(Session::with_settings(None, None));
    let read = (ask(&third, "project_open", json!({ "path": path }))["id"].as_u64()).unwrap();
    let shown = ask(&third, "process", json!({ "project": read }));
    assert_eq!(shown["by_size"]["on"], false);
    assert_eq!(shown["values"]["outer_wall_speed"], "77");
    let view = json!({ "project": read, "flow": "high_flow" });
    assert_eq!(
        ask(&third, "process", view)["values"]["outer_wall_speed"],
        "500"
    );

    // Another printer, and back.
    select(&session, id, H2D);
    assert_eq!(sizes(&session, id)["set"]["outer_wall_speed"], "77");
    select(&session, id, U1);
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), now);

    // A preset, and one compared with the system's.
    let args = json!({ "project": id, "kind": "process", "name": "Sizes" });
    ask(&session, "preset_save", args);
    let shown = sizes(&session, id);
    assert_eq!(
        (&shown["name"], &shown["changed"]),
        (&json!("Sizes"), &json!(0))
    );
    // Against the one it is laid over: the 0.6 mm nozzles' speed alone.
    let system = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
    for (left, right, old, new) in [
        (system, "Sizes", "200", "77"),
        ("Sizes", system, "77", "200"),
    ] {
        let args = json!({ "project": id, "kind": "process", "left": left, "right": right });
        let compared = ask(&session, "preset_compare", args);
        assert_eq!(compared["count"], 1, "{}", compared["pages"]);
        let row = &compared["pages"][0]["groups"][0]["rows"][0];
        assert_eq!(row["key"], "outer_wall_speed#standard@0.6mm");
        assert_eq!((&row["old"], &row["new"]), (&json!(old), &json!(new)));
    }
    // Linked over a preset that has them by size, and by size again.
    let args = json!({ "by_size": false, "nozzle": 2, "answers": ["yes"] });
    separate(&session, id, args);
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), ["77", "500"]);
    let args = json!({ "project": id, "kind": "process", "name": "Linked" });
    ask(&session, "preset_save", args);
    let shown = ask(&session, "process", json!({ "project": id }));
    assert_eq!(
        (&shown["name"], &shown["changed"]),
        (&json!("Linked"), &json!(0))
    );
    assert_eq!(shown["by_size"]["on"], false);
    assert_eq!(sliced_with(&session, id, "outer_wall_speed"), ["77", "500"]);
}
