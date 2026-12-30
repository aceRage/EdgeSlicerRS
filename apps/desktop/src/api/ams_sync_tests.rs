//! "Synchronize filament list from AMS" against the mock bridge.

use serde_json::{Value, json};

use super::super::{ams_sync, lock};
use super::tests::{CODE, Probe};
use crate::ultranet::{
    machine::Machine,
    mock::{Mock, Setup},
    samples,
};

const H2D: &str = "Bambu Lab H2D 0.4 nozzle";
const H3C: &str = "Bambu Lab H3C 0.4 nozzle";
const P1S: &str = "Bambu Lab P1S 0.4 nozzle";
const PLA: &str = "Bambu PLA Basic";

/// A printer of `model` added and connected, that has pushed `report`.
pub(super) fn with(model: &str, report: Value) -> (Mock, Probe) {
    let mock = Mock::new(Setup::default());
    let probe = Probe::new(Some(&mock));
    probe.ask(
        "bambu_printer_add",
        json!({ "name": "Desk", "ip": "192.168.1.20", "access_code": CODE, "serial": "01P09C470100142", "model": model }),
    );
    probe.connected();
    push(&mock, &probe, report);
    (mock, probe)
}

/// Pushes a report and waits until it is read.
pub(super) fn push(mock: &Mock, probe: &Probe, mut report: Value) {
    static MARK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mark = MARK.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    report["subtask_name"] = json!(format!("mark {mark}"));
    mock.report(report);
    probe.until("the report", || {
        let state = probe.ask("bambu_state", json!({}));
        (state["machine"]["file"] == format!("mark {mark}")).then_some(())
    });
}

fn slot(id: &str, setting: &str, kind: &str, colour: &str) -> Value {
    json!({ "id": id, "tray_info_idx": setting, "tray_type": kind, "tray_color": colour })
}

fn one_ams(trays: Value) -> Value {
    json!({ "ams": { "ams_exist_bits": "1", "tray_exist_bits": "f", "ams": [{ "id": "0", "info": "1", "tray": trays }] } })
}

fn look(probe: &Probe) -> Value {
    probe.ask("ams_sync", json!({}))
}

fn names(list: &Value, key: &str) -> Vec<String> {
    (list.as_array().unwrap().iter())
        .map(|one| one[key].as_str().unwrap_or("-").to_owned())
        .collect()
}

/// What the page does with an answer: "Resync" (`all`) or "Sync".
fn take(probe: &Probe, answer: &Value, all: bool) -> Value {
    let slots = answer["slots"].as_array().unwrap();
    let filaments: Vec<Value> = (slots.iter())
        .map(|one| {
            let preset = match &one["kept"] {
                Value::String(kept) if !all => kept.clone(),
                _ => one["preset"].as_str().unwrap().to_owned(),
            };
            json!({ "preset": preset, "colour": one["colour"], "colours": one["colours"] })
        })
        .collect();
    probe.ask(
        "filament_edit",
        json!({ "op": "sync", "override": true, "filaments": filaments, "ams": { "dev_id": answer["dev_id"], "slots": slots } }),
    );
    probe.ask("project", json!({}))
}

#[test]
fn an_h2ds_slots_become_the_projects_filaments() {
    let (mock, probe) = with("O1D", samples::h2d());
    probe.sliced_for(H2D, PLA);
    let sent = mock.requests("send_message_to_printer").len();
    let before = probe.ask("project", json!({}));
    let answer = look(&probe);
    // The AMS HT after both units, the empty slot left out and said
    // (BambuExtruderMap `ams_list_entry`).
    assert_eq!(
        names(&answer["slots"], "name"),
        ["A2", "A3", "A4", "B1", "B2", "B3", "B4", "HT-A"],
        "{answer}"
    );
    assert_eq!(names(&answer["left"], "name"), ["A1"]);
    assert_eq!(answer["left"][0]["why"], "Empty");
    assert_eq!(answer["again"], false);
    let presets = names(&answer["slots"], "preset");
    assert!(presets[0].starts_with("Bambu PLA Basic"), "{presets:?}");
    assert!(presets[5].starts_with("Bambu ABS"), "{presets:?}");
    assert_eq!(answer["slots"][0]["colour"], "#00AE42");
    let after = take(&probe, &answer, true);
    assert_eq!(after["choices"]["filaments"], json!(presets));
    assert_eq!(after["colours"][7], "#E0201D");
    // One step back is the project as it was.
    probe.ask("undo", json!({}));
    let back = probe.ask("project", json!({}));
    assert_eq!(back["colours"], before["colours"]);
    assert_eq!(back["choices"]["filaments"], before["choices"]["filaments"]);
    // Nothing was asked of the printer.
    assert_eq!(mock.requests("send_message_to_printer").len(), sent);
}

#[test]
fn a_racks_slots_are_named_by_their_numbers() {
    let (_mock, probe) = with("N10", samples::h3c());
    probe.sliced_for(H3C, PLA);
    let answer = look(&probe);
    assert_eq!(answer["slots"][0]["name"], "1", "{answer}");
    assert_eq!(answer["slots"][0]["unit"], "AMS 3H");
    let slots = answer["slots"].as_array().unwrap().len();
    assert_eq!(slots + answer["left"].as_array().unwrap().len(), 9);
}

#[test]
fn unknown_filaments_are_said() {
    let mut report = one_ams(json!([
        slot("0", "GFA00", "PLA", "FF0000FF"),
        slot("1", "P1234567", "PETG", "00FF00FF"),
        slot("2", "P7654321", "NOSUCH", "0000FFFF"),
        { "id": "3" },
    ]));
    report["vt_tray"] = slot("254", "GFA00", "PLA", "102030FF");
    let (mock, probe) = with("C12", report.clone());
    probe.sliced_for(P1S, PLA);
    let answer = look(&probe);
    // The spool holder comes last, by the reference's name for it.
    assert_eq!(
        names(&answer["slots"], "name"),
        ["A1", "A2", "Ext"],
        "{answer}"
    );
    assert_eq!(answer["slots"][1]["generic"], true);
    let generic = answer["slots"][1]["preset"].as_str().unwrap();
    assert!(generic.starts_with("Generic PETG"), "{generic}");
    assert_eq!(answer["unknowns"], 1);
    // Nothing fits the third and there is no third filament to keep; the
    // fourth holds a spool the printer cannot name.
    assert_eq!(names(&answer["left"], "name"), ["A3", "A4"]);
    assert_eq!(
        answer["left"][1]["why"],
        "Unknown filament: name it on the printer first"
    );
    // Nor is it taken for the holder's PLA once that is the third.
    take(&probe, &answer, true);
    let again = look(&probe);
    assert_eq!(names(&again["left"], "name"), ["A3", "A4"], "{again}");
    // Without anything it can take, nothing is done.
    push(&mock, &probe, one_ams(json!([{ "id": "0" }])));
    let none = look(&probe);
    assert_eq!(none["problem"], ams_sync::NOTHING_FITS, "{none}");
}

#[test]
fn a_second_sync_keeps_what_did_not_change() {
    let full = one_ams(json!([
        slot("0", "GFA00", "PLA", "FF0000FF"),
        slot("1", "GFG00", "PETG", "00FF00FF"),
        slot("2", "GFA00", "PLA", "0000FFFF"),
    ]));
    let (mock, probe) = with("C12", full);
    probe.sliced_for(P1S, PLA);
    let first = look(&probe);
    let project = take(&probe, &first, true);
    // Another PLA is chosen for the third by hand.
    let listed = probe.ask("presets", json!({ "vendor": "BBL", "machine": P1S }));
    let matte = (listed["filaments"].as_array().unwrap().iter())
        .find(|one| one.as_str().unwrap().starts_with("Bambu PLA Matte"))
        .unwrap()
        .clone();
    let mut filaments = project["choices"]["filaments"].clone();
    filaments[2] = matte.clone();
    probe.ask("project_set", json!({ "filaments": filaments }));
    // The second slot is emptied: the third is the second filament now, and
    // keeps its own preset, not its neighbour's.
    push(
        &mock,
        &probe,
        json!({ "ams": { "ams_exist_bits": "1", "tray_exist_bits": "5", "ams": [{ "id": "0", "info": "1", "tray": [
            slot("0", "GFA00", "PLA", "FF0000FF"), { "id": "1" }, slot("2", "GFA00", "PLA", "0000FFFF"),
        ] }] } }),
    );
    let again = look(&probe);
    assert_eq!(again["again"], true);
    assert_eq!(names(&again["slots"], "name"), ["A1", "A3"], "{again}");
    assert_eq!(again["slots"][1]["kept"], matte);
    let project = take(&probe, &again, false);
    assert_eq!(project["choices"]["filaments"][1], matte);
    assert_eq!(project["colours"], json!(["#FF0000", "#0000FF"]));
    // "Resync" takes the slot's own.
    let again = look(&probe);
    let project = take(&probe, &again, true);
    assert_eq!(
        project["choices"]["filaments"][1],
        again["slots"][1]["preset"]
    );
}

#[test]
fn a_spool_of_several_colours_keeps_them() {
    let mut tray = slot("0", "GFA00", "PLA", "FF0000FF");
    tray["cols"] = json!(["FF0000FF", "00FF00FF"]);
    let (_mock, probe) = with(
        "C12",
        one_ams(json!([tray, slot("1", "GFA00", "PLA", "0000FFFF")])),
    );
    let id = probe.sliced_for(P1S, PLA);
    let answer = look(&probe);
    assert_eq!(answer["slots"][0]["colours"], json!(["#FF0000", "#00FF00"]));
    assert_eq!(answer["slots"][1]["colours"], json!([]));
    take(&probe, &answer, true);
    let state = lock(&probe.session.state);
    let at = state.index_of(u32::try_from(id).unwrap()).unwrap();
    let file = state.projects[at].file.as_ref().unwrap();
    let settings = file.model.underlying().unwrap();
    assert_eq!(
        settings.texts("filament_multi_colors").unwrap(),
        ["#FF0000 #00FF00", "#0000FF"]
    );
}

#[test]
fn without_a_printer_of_the_project_nothing_is_done() {
    // None connected.
    let mock = Mock::new(Setup::default());
    let probe = Probe::new(Some(&mock));
    probe.sliced_for(P1S, PLA);
    assert_eq!(look(&probe)["problem"], ams_sync::NO_LIST);
    // Another model than the project's.
    let (_mock, probe) = with("O1D", samples::h2d());
    probe.sliced_for(P1S, PLA);
    let said = look(&probe)["problem"].as_str().unwrap().to_owned();
    assert!(said.contains("(Desk) is not a Bambu Lab P1S"), "{said}");
}

#[test]
fn the_list_goes_by_unit_and_slot() {
    let mut machine = Machine::default();
    let ams = |id: &str, info: &str| json!({ "id": id, "info": info, "tray": [slot("0", "GFA00", "PLA", "FFFFFFFF")] });
    let print = json!({ "print": { "command": "push_status",
        "ams": { "ams": [ams("128", "4"), ams("1", "3"), ams("0", "1")] },
        "vt_tray": slot("254", "GFA00", "PLA", "FFFFFFFF") } });
    assert!(machine.read(&print.to_string()));
    let names: Vec<String> = ams_sync::slots(&machine)
        .into_iter()
        .map(|slot| slot.name)
        .collect();
    assert_eq!(names, ["A1", "B1", "Ext", "HT-A"]);
    // A report of the AMS without the holder: it has none.
    machine.read(
        &json!({ "print": { "command": "push_status", "ams": { "ams": [ams("0", "1")] } } })
            .to_string(),
    );
    assert!(machine.external.is_none());
}

/// The tiles of the project's nozzles: (size, flow, rack).
fn tiles(probe: &Probe) -> Vec<(f64, String, Value)> {
    let settled = probe.ask("settled", json!({}));
    (settled["nozzles"]["tiles"].as_array().unwrap().iter())
        .map(|tile| {
            let rack = &tile["rack"];
            let rack = json!([rack["sizes"], rack["kinds"]]);
            let size = &tile["size"];
            let size = size.as_f64().or_else(|| size.as_str()?.parse().ok());
            (
                size.unwrap(),
                tile["flow"].as_str().unwrap().to_owned(),
                rack,
            )
        })
        .collect()
}

#[test]
fn an_h2ds_nozzles_go_to_their_sides() {
    let mut report = samples::h2d();
    // The printer counts the right one 0, the project the left one first.
    report["device"]["nozzle"]["info"] = json!([
        { "id": 0, "type": "HS00", "diameter": 0.6, "stat": 0, "wear": 0 },
        { "id": 1, "type": "HH01", "diameter": 0.4, "stat": 0, "wear": 0 },
    ]);
    let (mock, probe) = with("O1D", report);
    probe.sliced_for(H2D, PLA);
    let before = tiles(&probe);
    let choices = probe.ask("project", json!({}))["choices"].clone();
    let sent = mock.requests("send_message_to_printer").len();
    let done = probe.ask("nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(
        done["said"],
        json!(["Nozzle sizes in this project: 0.4, 0.6 mm."])
    );
    let now = tiles(&probe);
    assert_eq!((now[0].0, now[0].1.as_str()), (0.4, "High Flow"));
    assert_eq!((now[1].0, now[1].1.as_str()), (0.6, "Standard"));
    // The same report again changes nothing and makes no step.
    assert_eq!(probe.ask("nozzle_sync", json!({}))["changed"], false);
    probe.ask("undo", json!({}));
    assert_eq!(tiles(&probe), before);
    assert_eq!(probe.ask("project", json!({}))["choices"], choices);
    probe.ask("redo", json!({}));
    assert_eq!(tiles(&probe), now);
    assert_eq!(mock.requests("send_message_to_printer").len(), sent);
}

#[test]
fn an_h3cs_rack_keeps_its_places() {
    let mut report = samples::h3c();
    let list = report["device"]["nozzle"]["info"].as_array_mut().unwrap();
    for one in list.iter_mut() {
        match one["addr_id"].as_i64() {
            Some(1) => one["diameter"] = json!(0.6),
            Some(3) => one["type"] = json!("HH01"),
            _ => {}
        }
    }
    // The printer calls the nozzle at place 5 unfit.
    list.iter_mut().find(|one| one["addr_id"] == 4).unwrap()["stat"] = json!(2);
    let (_mock, probe) = with("N10", report);
    probe.sliced_for(H3C, PLA);
    let done = probe.ask("nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    let rack = &tiles(&probe)[0].2;
    let text = rack.to_string();
    assert!(text.contains("0.6") && text.contains("High Flow"), "{text}");
    assert_eq!(rack[0].as_array().unwrap().len(), 9, "{text}");
    assert_eq!(rack[1][3], "High Flow", "{text}");
    assert!(
        done["said"][1]
            .as_str()
            .unwrap()
            .contains("slots in rack order"),
        "{done}"
    );
    probe.ask("undo", json!({}));
    assert_ne!(tiles(&probe)[0].2.to_string(), text);
}

#[test]
fn an_h2cs_rack_starts_with_the_nozzle_in_the_extruder() {
    let mut report = samples::h2c();
    let list = report["device"]["nozzle"]["info"].as_array_mut().unwrap();
    list[3]["diameter"] = json!(0.6);
    let (_mock, probe) = with("O1C2", report);
    probe.sliced_for("Bambu Lab H2C 0.4 nozzle", PLA);
    let done = probe.ask("nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    // Mounted 0.4, then places 1 (0.4), 2 (0.6) and on; the rack of the
    // right extruder, six at the most.
    let sizes: Vec<String> = (tiles(&probe)[1].2[0].as_array().unwrap().iter())
        .map(|size| {
            size.as_str()
                .map_or_else(|| size.to_string(), str::to_owned)
        })
        .collect();
    assert_eq!(sizes, ["0.4", "0.4", "0.6", "0.4", "0.4", "0.4"]);
    assert!(
        done["said"][1]
            .as_str()
            .unwrap()
            .contains("slot 1 is the mounted"),
        "{done}"
    );
}

/// A rack of three kinds, one of them a TPU High Flow nozzle the H2C's
/// presets have no values for: each place has the kind reported, and the
/// plate prints from the others.
#[test]
fn a_rack_of_several_kinds_comes_as_it_is() {
    let mut report = samples::h2c();
    let list = report["device"]["nozzle"]["info"].as_array_mut().unwrap();
    list[2]["type"] = json!("HU00");
    list[3]["type"] = json!("HH01");
    let (_mock, probe) = with("O1C2", report);
    let project = probe.sliced_for("Bambu Lab H2C 0.4 nozzle", PLA);
    let done = probe.ask("nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    let kinds = tiles(&probe)[1].2[1].clone();
    let all = kinds.as_array().unwrap();
    let count = |kind: &str| all.iter().filter(|one| *one == kind).count();
    assert_eq!(
        (
            count("TPU High Flow"),
            count("High Flow"),
            count("Standard")
        ),
        (1, 1, 4),
        "{kinds}"
    );
    assert_eq!(probe.ask("nozzle_sync", json!({}))["changed"], false);
    probe.sliced_again(project);
}

#[test]
fn a_printer_with_one_nozzle_brings_its_preset() {
    let mut report = one_ams(json!([slot("0", "GFA00", "PLA", "FF0000FF")]));
    let (mock, probe) = with("C12", report.clone());
    probe.sliced_for(P1S, PLA);
    report["nozzle_diameter"] = json!("0.6");
    push(&mock, &probe, report.clone());
    let machine = |probe: &Probe| probe.ask("project", json!({}))["choices"]["machine"].clone();
    let done = probe.ask("nozzle_sync", json!({}));
    assert_eq!(done["changed"], true, "{done}");
    assert_eq!(machine(&probe), "Bambu Lab P1S 0.6 nozzle");
    probe.ask("undo", json!({}));
    assert_eq!(machine(&probe), P1S);
    // A size the model has no preset for is said.
    report["nozzle_diameter"] = json!("0.5");
    push(&mock, &probe, report);
    let odd = probe.ask("nozzle_sync", json!({}));
    assert!(odd["problem"].as_str().unwrap().contains("0.5 mm"), "{odd}");
    assert_eq!(machine(&probe), P1S);
}

#[test]
fn nozzles_of_no_printer_or_another_are_not_taken() {
    let mock = Mock::new(Setup::default());
    let probe = Probe::new(Some(&mock));
    probe.sliced_for(H2D, PLA);
    let said = |probe: &Probe| probe.ask("nozzle_sync", json!({}))["problem"].to_string();
    assert!(said(&probe).contains("No printer is connected"));
    let (_mock, probe) = with("N10", samples::h3c());
    probe.sliced_for(H2D, PLA);
    assert!(said(&probe).contains("is not a Bambu Lab H2D"));
}

#[test]
fn a_report_that_names_no_nozzle_changes_nothing() {
    let mut report = samples::h2d();
    report["device"]["nozzle"]["info"] = json!([]);
    let (_mock, probe) = with("O1D", report);
    probe.sliced_for(H2D, PLA);
    let before = probe.ask("project", json!({}))["choices"].clone();
    let none = probe.ask("nozzle_sync", json!({}));
    assert_eq!(
        none["problem"],
        "The printer did not report its nozzle sizes."
    );
    assert_eq!(probe.ask("project", json!({}))["choices"], before);
}

#[test]
fn mixes_and_objects_filaments_stay_valid() {
    let four = one_ams(json!([
        slot("0", "GFA00", "PLA", "FF0000FF"),
        slot("1", "GFA00", "PLA", "00FF00FF"),
        slot("2", "GFA00", "PLA", "0000FFFF"),
        slot("3", "GFA00", "PLA", "FFFFFFFF"),
    ]));
    let (mock, probe) = with("C12", four);
    probe.sliced_for(P1S, PLA);
    take(&probe, &look(&probe), true);
    let mix = json!({ "op": "mix_add", "way": "ratio", "a": 1, "b": 2, "mix": 25 });
    probe.ask("filament_edit", mix);
    let mixes = |project: &Value| project["mixed"].as_array().unwrap().len();
    // Two are left: the mix of those two stays, and nothing prints in a
    // filament that is no more.
    push(
        &mock,
        &probe,
        one_ams(json!([
            slot("0", "GFA00", "PLA", "102030FF"),
            slot("1", "GFA00", "PLA", "405060FF"),
        ])),
    );
    let answer = look(&probe);
    assert_eq!(answer["mixes"], true);
    let project = take(&probe, &answer, true);
    // The mixed one is listed after the two.
    assert_eq!(project["colours"][1], "#405060");
    assert_eq!(project["colours"].as_array().unwrap().len(), 3);
    assert_eq!(project["choices"]["filaments"].as_array().unwrap().len(), 2);
    assert_eq!(mixes(&project), 1, "{project}");
    for used in project["used"].as_array().unwrap() {
        assert!(used.as_u64().unwrap() <= 3, "{project}");
    }
    // One is left: the mix goes with its second filament.
    push(
        &mock,
        &probe,
        one_ams(json!([slot("0", "GFA00", "PLA", "102030FF")])),
    );
    let project = take(&probe, &look(&probe), true);
    assert_eq!(project["colours"], json!(["#102030"]));
    assert_eq!(mixes(&project), 0, "{project}");
    probe.ask("undo", json!({}));
    assert_eq!(mixes(&probe.ask("project", json!({}))), 1);
}

#[test]
fn with_none_connected_what_was_last_seen_is_offered() {
    let (_mock, probe) = with("O1D", samples::h2d());
    probe.sliced_for(H2D, PLA);
    let live = look(&probe);
    assert_eq!(live["seen"], Value::Null, "{live}");
    let serial = live["dev_id"].as_str().unwrap().to_owned();
    probe.session.bambu.client.forget(&serial);
    let then = look(&probe);
    assert!(then["seen"].as_u64().unwrap() > 1_700_000_000, "{then}");
    for key in ["printer", "dev_id", "slots", "left", "unknowns"] {
        assert_eq!(then[key], live[key], "{key}");
    }
    let after = take(&probe, &then, true);
    assert_eq!(
        after["choices"]["filaments"],
        json!(names(&live["slots"], "preset"))
    );

    // Nothing of a spool's own is kept.
    let kept = lock(&probe.session.state).store.data.ams_seen.clone();
    assert_eq!(kept.len(), 1);
    let text = &kept[&serial];
    for word in ["tag", "remain"] {
        assert!(!text.contains(word), "{text}");
    }
}

#[test]
fn the_printer_seen_last_of_the_projects_model_is_the_one_offered() {
    let (_mock, probe) = with("O1D", samples::h2d());
    probe.sliced_for(H2D, PLA);
    let serial = look(&probe)["dev_id"].as_str().unwrap().to_owned();
    probe.session.bambu.client.forget(&serial);
    {
        let mut state = lock(&probe.session.state);
        let seen = &mut state.store.data.ams_seen;
        let as_of = |name: &str, model: &str, at: u64| {
            json!({ "at": at, "name": name, "model": model, "slots": [
                { "name": "A1", "unit": "", "id": "GFA00", "kind": "PLA", "colour": "FF0000FF", "colours": [], "exists": true },
            ] })
            .to_string()
        };
        seen.insert("OLD".into(), as_of("Old", "O1D", 10));
        seen.insert("NEW".into(), as_of("New", "O1D", 20));
        seen.insert("P1S".into(), as_of("Other", "C12", 30));
        seen.insert("BAD".into(), "no list".into());
    }
    // The one picked in Device first, whenever it was seen.
    assert_eq!(look(&probe)["dev_id"], serial.as_str());
    // Without it the newest of the model.
    lock(&probe.session.state)
        .store
        .data
        .ams_seen
        .remove(&serial);
    let answer = look(&probe);
    assert_eq!(
        (&answer["printer"], &answer["seen"]),
        (&json!("New"), &json!(20))
    );
    assert_eq!(answer["slots"][0]["colour"], "#FF0000");
    // Of the model the project is on, not of the one picked.
    probe.sliced_for(P1S, PLA);
    assert_eq!(look(&probe)["printer"], "Other");
    lock(&probe.session.state).store.data.ams_seen.remove("P1S");
    assert_eq!(look(&probe)["problem"], ams_sync::NO_LIST);
}
