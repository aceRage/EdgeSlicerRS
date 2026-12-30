//! "Read from multiACE" through the session, against a printer that is a mock
//! on 127.0.0.1: what the dialog shows, and what its OK does to a project.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::super::Session;
use super::*;
use crate::hosts::mock::Printer;
use crate::hosts::multiace::loadout::tests::{DASHBOARD, LIVE, printer};

const MULTIACE: &str = "Snapmaker U1 (0.4 nozzle) multiACE";

fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
    (session.call(name, &args)).unwrap_or_else(|error| panic!("{name} {args}: {error}"))
}

/// A project of two filaments for a U1 with multiACE, with parts on its
/// plates or none, and the printer it reads.
fn project(bare: bool) -> (Arc<Session>, Printer) {
    let printer = printer(&[
        ("multiace/api/version", 200, r#"{"version": "1.97b"}"#),
        ("multiace/api/preflight/livedata", 200, LIVE),
        ("multiace/api/state", 200, DASHBOARD),
    ]);
    let session = Arc::new(Session::new(None));
    if bare {
        ask(&session, "project_new", json!({}));
    } else {
        let part = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data/support_corpus/twopart_groups.3mf");
        ask(&session, "project_open", json!({ "path": part }));
    }
    let presets = ask(
        &session,
        "presets",
        json!({ "vendor": "Snapmaker", "machine": MULTIACE }),
    );
    ask(
        &session,
        "project_set",
        json!({
            "source": "presets", "vendor": "Snapmaker", "machine": MULTIACE,
            "process": presets["processes"][0],
            "filaments": vec![presets["filaments"][0].clone(); 2], "initial": true,
        }),
    );
    (session, printer)
}

fn read(session: &Arc<Session>, printer: &Printer) -> Value {
    ask(
        session,
        "multiace_sync",
        json!({ "address": printer.address() }),
    )
}

/// What the page sends for the tools `ticked`.
fn take(told: &Value, ticked: &[usize]) -> Value {
    let taken: Vec<Value> = (ticked.iter())
        .map(|at| {
            let tool = &told["tools"][at];
            json!({ "tool": tool["tool"], "preset": tool["preset"], "colour": tool["colour"] })
        })
        .collect();
    json!({ "op": "sync", "multiace": taken })
}

fn filaments(session: &Arc<Session>) -> (Vec<String>, Vec<String>) {
    let project = ask(session, "project", json!({}));
    let texts = |list: &Value| -> Vec<String> {
        (list.as_array().unwrap().iter())
            .map(|one| one.as_str().unwrap().to_owned())
            .collect()
    };
    (
        texts(&project["colours"]),
        texts(&project["choices"]["filaments"]),
    )
}

#[test]
fn the_dialog_shows_what_each_tool_holds_and_comes_to() {
    let (session, printer) = project(false);
    let told = read(&session, &printer);
    let tools = told["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 20);
    let row = |at: usize| {
        ["where", "name", "colour", "standing"]
            .map(|key| tools[at][key].as_str().unwrap_or("-").to_owned())
    };
    assert_eq!(
        row(0),
        ["Head 1", "", "-", "fed by multiACE, kept as in the project"]
    );
    assert_eq!(row(2), ["Head 3", "TPU", "#000000", "hand-fed head"]);
    assert_eq!(
        row(4),
        ["MMU 1, slot 1", "Anycubic PLA Silk", "#FF8800", "RFID tag"]
    );
    assert_eq!(
        row(5),
        ["MMU 1, slot 2", "ABS", "#FFFFFF", "hint: earlier print"]
    );
    assert_eq!(row(7), ["MMU 1, slot 4", "", "-", "empty"]);
    // There is no Anycubic preset for it, so the Generic one of its type.
    let preset = |at: usize| tools[at]["preset"].as_str().unwrap_or("-").to_owned();
    assert!(preset(4).starts_with("Generic PLA @"), "{}", preset(4));
    assert!(preset(6).starts_with("Generic PETG @"), "{}", preset(6));
    let with = |key: &str| -> Vec<usize> {
        (0..tools.len())
            .filter(|at| tools[*at][key] == true)
            .collect()
    };
    // The hints can be ticked, and are not.
    assert_eq!(with("ticked"), [2, 4, 6, 11]);
    assert_eq!(with("loaded"), [2, 4, 5, 6, 8, 11]);
    assert_eq!(told["version"], "1.97b");
    let notes = told["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].as_str().unwrap().starts_with("Hints are labels"));
}

#[test]
fn a_project_with_parts_grows_to_the_highest_tool_in_one_step() {
    let (session, printer) = project(false);
    let before = filaments(&session);
    let told = read(&session, &printer);
    // Reading changes nothing.
    assert_eq!(filaments(&session), before);
    ask(&session, "filament_edit", take(&told, &[4, 6]));
    let (colours, presets) = filaments(&session);
    assert_eq!((colours.len(), presets.len()), (7, 7));
    // Those not ticked stay, the new ones among them as any new filament.
    assert_eq!(colours[..2], before.0[..]);
    assert_eq!(presets[..2], before.1[..]);
    assert_eq!(presets[5], before.1[1]);
    assert_eq!((&*colours[4], &*colours[6]), ("#FF8800", "#1188FF"));
    assert_eq!(presets[4], told["tools"][4]["preset"]);
    assert_eq!(presets[6], told["tools"][6]["preset"]);
    // Fewer tools take none away.
    ask(&session, "filament_edit", take(&told, &[2]));
    let (colours, _) = filaments(&session);
    assert_eq!((colours.len(), &*colours[2]), (7, "#000000"));
    ask(&session, "undo", json!({}));
    ask(&session, "undo", json!({}));
    assert_eq!(filaments(&session), before);
    // The printer was only read.
    assert!(printer.got().iter().all(|got| got.method == "GET"));
}

#[test]
fn an_empty_plate_gets_exactly_the_tools_taken() {
    let (session, printer) = project(true);
    let told = read(&session, &printer);
    ask(&session, "filament_edit", take(&told, &[4, 11]));
    assert_eq!(filaments(&session).0.len(), 12);
    ask(&session, "filament_edit", take(&told, &[2]));
    assert_eq!(filaments(&session).0.len(), 3);
}

/// The reference refuses this; here the mix goes on being one of the same
/// two filaments, under another number.
#[test]
fn a_mixed_filament_stays_when_the_list_grows() {
    let (session, printer) = project(false);
    ask(
        &session,
        "filament_edit",
        json!({ "op": "mix_add", "way": "ratio", "a": 1, "b": 2, "mix": 25 }),
    );
    assert_eq!(ask(&session, "multiace_sync", json!({}))["mixes"], true);
    let told = read(&session, &printer);
    let mixed = |session: &Arc<Session>| {
        let file = session.stage_of(&json!({})).unwrap().file.unwrap();
        let rows = file.model.mixed().rows().to_vec();
        (rows.len(), format!("{rows:?}"))
    };
    let before = mixed(&session);
    assert_eq!(before.0, 1);
    ask(&session, "filament_edit", take(&told, &[4]));
    // Five, and the mix after them.
    let (colours, presets) = filaments(&session);
    assert_eq!((colours.len(), presets.len()), (6, 5));
    assert_eq!(mixed(&session), before);
}

#[test]
fn what_cannot_be_read_or_taken_is_said() {
    let (session, printer) = project(false);
    let typed = json!({ "address": "http://" });
    let said = ask(&session, "multiace_sync", typed)["problem"].clone();
    let not_one = "This is not an address EdgeSlicer can read from.";
    assert!(said.as_str().unwrap().starts_with(not_one), "{said}");
    let before = filaments(&session);
    for odd in [
        json!([]),
        json!([{ "tool": 20, "colour": "#FF0000" }]),
        json!([{ "tool": 1, "colour": "red" }]),
        json!([{ "tool": 1 }, { "tool": 1 }]),
    ] {
        let args = json!({ "op": "sync", "multiace": odd });
        assert!(session.call("filament_edit", &args).is_err(), "{args}");
    }
    assert_eq!(filaments(&session), before);
    assert!(printer.got().is_empty());
}

#[test]
fn the_addresses_are_hosts_but_the_one_typed() {
    let known = |list: &[&str]| list.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        addresses(
            "127.0.0.1:8765",
            known(&[
                "10.1.2.3:7125",
                "http://10.1.2.3/",
                "",
                "U1.local",
                "u1.local",
                "x.snapmaker.com",
                "[fe80::1]:7125",
            ])
        ),
        ["127.0.0.1:8765", "10.1.2.3", "U1.local", "[fe80::1]"]
    );
    assert_eq!(
        addresses("10.1.2.3:7125", known(&["10.1.2.3"])),
        ["10.1.2.3"]
    );
    assert_eq!(addresses("https://u1", known(&[])), ["https://u1"]);
}

/// What there is of a spool decides what it gives, not how it is known.
#[test]
fn a_spool_takes_the_preset_of_its_brand_or_its_material() {
    let (session, _printer) = project(false);
    let choices = {
        let state = lock(&session.state);
        state.projects[state.target(&json!({})).unwrap()]
            .choices
            .clone()
    };
    let candidates = session.candidates(&choices).unwrap();
    let of = |brand: &str, material: &str, subtype: &str| {
        let tool = Tool {
            brand: brand.into(),
            material: material.into(),
            subtype: subtype.into(),
            colour: "#00ff00".into(),
            ..Tool::default()
        };
        preset_for(&candidates, &tool).unwrap_or_default()
    };
    assert!(of("", "PETG", "").starts_with("Generic PETG @"));
    assert!(of("", "PETG", "Basic").starts_with("Generic PETG @"));
    for c in &candidates {
        eprintln!("{}", c.name);
    }
    assert!(of("", "PETG", "HF").starts_with("Generic PETG HF @"));
    assert!(of("NoSuchBrand", "PETG", "Shiny").starts_with("Generic PETG @"));
    assert!(of("Snapmaker", "PLA", "").starts_with("Snapmaker PLA"));
    assert_eq!(of("", "NOSUCH", ""), "");
    assert_eq!(of("Snapmaker", "", ""), "");
}
