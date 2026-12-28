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
fn with(model: &str, report: Value) -> (Mock, Probe) {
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
fn push(mock: &Mock, probe: &Probe, mut report: Value) {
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
