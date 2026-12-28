//! "Send print job to" for a printer with a nozzle rack (H3C, P3C), and
//! the refusal of those this app does not map, against the mock bridge.

use serde_json::{Value, json};

use super::tests::{CODE, Probe};
use crate::ultranet::{
    mock::{Mock, Setup},
    samples,
};

const H3C: &str = "Bambu Lab H3C 0.4 nozzle";
const H2D: &str = "Bambu Lab H2D 0.4 nozzle";
const H2C: &str = "Bambu Lab H2C 0.4 nozzle";
const P1S: &str = "Bambu Lab P1S 0.4 nozzle";
const PLA: &str = "Bambu PLA Basic";

/// A printer of `model` that has pushed `report`.
fn with(model: &str, report: Value) -> (Mock, Probe) {
    let mock = Mock::new(Setup::default());
    let probe = Probe::new(Some(&mock));
    probe.ask(
        "bambu_printer_add",
        json!({ "name": "Rack", "ip": "192.168.1.20", "access_code": CODE, "serial": "01P09C470100142", "model": model }),
    );
    probe.connected();
    let unit = report["ams"]["ams"][0]["id"].clone();
    let trays = report["ams"]["ams"][0]["tray"].as_array().unwrap().len();
    mock.report(report);
    probe.until("the printer's own report", || {
        let ams = &probe.ask("bambu_state", json!({}))["machine"]["ams"][0];
        (ams["id"] == unit && ams["trays"].as_array().unwrap().len() == trays).then_some(())
    });
    (mock, probe)
}

/// A plate sliced for an H2C with its filament on nozzle `side` (1 left, 2
/// right), set to `slot` of the rack there (0 to none), as the page does it.
fn for_h2c(probe: &Probe, side: u64, slot: u64) -> u64 {
    let project = probe.sliced_for(H2C, PLA);
    let mut edit = json!({ "project": project, "op": "nozzle", "filament": 1, "nozzle": side });
    if slot > 0 {
        edit["slot"] = json!(slot);
    }
    probe.ask("filament_edit", edit);
    probe.sliced_again(project);
    project
}

fn status(probe: &Probe, project: u64) -> Value {
    probe.ask("bambu_send_prepare", json!({ "project": project }))["status"].clone()
}

#[test]
fn a_plate_goes_to_the_slots_of_a_rack() {
    for (model, preset, report, first) in [
        ("N10", H3C, samples::h3c(), 28),
        ("N11", "Bambu Lab P3C 0.4 nozzle", samples::p3c(), 37),
    ] {
        let (mock, probe) = with(model, report);
        let project = probe.sliced_for(preset, PLA);
        // "Enable AMS" off is not offered, and asked for changes nothing.
        let dialog = probe.ask(
            "bambu_send_prepare",
            json!({ "project": project, "use_ams": false }),
        );
        assert_eq!(dialog["status"]["key"], "ams_mapping_success", "{dialog}");
        assert_eq!(
            dialog["options"]["use_ams"],
            json!({ "shown": false, "value": true })
        );
        assert_eq!(dialog["trays"][0]["tray"], first);
        assert_eq!(dialog["trays"][1]["name"], "2");
        assert_eq!(
            dialog["trays"][2]["name"]
                .as_str()
                .unwrap()
                .split_once('-')
                .unwrap()
                .1,
            "Ext"
        );
        let send = |mapping: Value| {
            probe.ask(
                "bambu_send",
                json!({ "project": project, "mapping": mapping, "confirmed": "warning" }),
            )
        };
        // The holder of the third nozzle says nothing of what it holds.
        let asked = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [253] }),
        );
        assert!(
            asked["confirm"]["lines"][1]
                .as_str()
                .unwrap()
                .contains("unknown filaments"),
            "{asked}"
        );
        let task = send(json!([first + 1]))["task"].as_u64().unwrap();
        assert_eq!(probe.task_end(task)["ok"], true);
        let params = &mock.requests("start_local_print")[0]["params"];
        assert_eq!(params["ams_mapping"], format!("[{},-1]", first + 1));
        // One extruder: the printer is asked nothing of its rack.
        assert_eq!(params["nozzle_mapping_request"], "");
        assert_eq!(
            params["ams_mapping2"],
            r#"[{"ams_id":32,"slot_id":1},{"ams_id":255,"slot_id":255}]"#
        );
        assert_eq!(params["task_use_ams"], true);
    }
}

/// The nozzle each filament is fed to must be the one it was sliced for.
#[test]
fn a_slot_that_feeds_the_wrong_nozzle_blocks_the_send() {
    let mut report = samples::h3c();
    let nozzles = &mut report["device"]["nozzle"]["info"];
    nozzles[1]["diameter"] = json!(0.6);
    // The TPU285 nozzle is fed from slot 1, a hard one of steel from none.
    nozzles[0]["type"] = json!("HT01");
    let (mock, probe) = with("N10", report);
    let project = probe.sliced_for(H3C, PLA);
    for (slot, said) in [
        (28, "Slot 1 feeds a TPU285 nozzle"),
        (
            29,
            "Slot 2 feeds a 0.6 mm nozzle, and its filament was sliced for one of 0.4 mm.",
        ),
    ] {
        let asked = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [slot], "confirmed": "warning" }),
        );
        assert_eq!(asked["confirm"]["blocking"], true, "{asked}");
        assert!(
            asked["confirm"]["lines"].to_string().contains(said),
            "{asked}"
        );
    }
    // A slot that feeds no nozzle now.
    assert!(
        probe
            .refused(
                "bambu_send",
                json!({ "project": project, "mapping": [30], "confirmed": "warning" })
            )
            .starts_with("Please click each filament")
    );
    assert!(mock.requests("start_local_print").is_empty());
}

/// A slot that feeds a High Flow nozzle, for a filament sliced for a
/// Standard one: asked about, not refused.
#[test]
fn a_slot_that_feeds_another_kind_of_nozzle_is_warned_of() {
    let mut report = samples::h3c();
    report["device"]["nozzle"]["info"][1]["type"] = json!("HH01");
    let (_mock, probe) = with("N10", report);
    let project = probe.sliced_for(H3C, PLA);
    for (slot, warned) in [(28, false), (29, true)] {
        let asked = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [slot] }),
        );
        assert_eq!(asked["confirm"]["blocking"], false, "{asked}");
        assert_eq!(
            asked["confirm"]["lines"]
                .to_string()
                .contains("Slot 2 feeds another kind of nozzle than the Standard one"),
            warned,
            "{asked}"
        );
    }
}

/// In a project whose rack holds both kinds, a filament set to no place is
/// checked by the nozzle the slice put it on.
#[test]
fn a_mixed_racks_filament_goes_by_the_nozzle_it_was_sliced_for() {
    let mut report = samples::h3c();
    report["device"]["nozzle"]["info"][1]["type"] = json!("HH01");
    let (_mock, probe) = with("N10", report);
    let project = probe.sliced_for(H3C, PLA);
    probe.ask(
        "nozzle_set",
        json!({ "project": project, "nozzle": 1, "rack": ["0.4", "0.4", "0.4:High Flow"] }),
    );
    for (kind, other) in [("High Flow", 28), ("Standard", 29)] {
        probe.ask(
            "filament_edit",
            json!({ "project": project, "op": "nozzle", "filament": 1, "nozzle": 1, "kind": kind }),
        );
        probe.sliced_again(project);
        for slot in [28, 29] {
            let asked = probe.ask(
                "bambu_send",
                json!({ "project": project, "mapping": [slot] }),
            );
            assert_eq!(asked["confirm"]["blocking"], false, "{asked}");
            let said = format!("feeds another kind of nozzle than the {kind} one");
            assert_eq!(
                asked["confirm"]["lines"].to_string().contains(&said),
                slot == other,
                "{kind} {slot}: {asked}"
            );
        }
    }
}

#[test]
fn a_printer_this_app_does_not_map_is_never_sent_to() {
    let refuses = |model: &str, report: Value, preset: &str, said: &str| {
        let (mock, probe) = with(model, report);
        let project = probe.sliced_for(preset, PLA);
        let shown = status(&probe, project);
        assert_eq!(shown["key"], "not_sent_to", "{model} {preset}: {shown}");
        assert_eq!(shown["can_send"], false);
        assert!(shown["message"].as_str().unwrap().contains(said), "{shown}");
        for args in [
            json!({ "project": project, "confirmed": "warning" }),
            json!({ "project": project, "confirmed": "warning", "mapping": [0], "options": { "use_ams": false } }),
        ] {
            assert!(probe.refused("bambu_send", args).contains(said));
        }
        assert!(mock.requests("start_local_print").is_empty());
    };
    let plain = || json!({ "ams": { "ams_exist_bits": "1", "tray_exist_bits": "1", "ams": [{ "id": "0", "info": "1001", "tray": [{ "id": "0", "tray_type": "PLA", "tray_info_idx": "GFA00", "tray_color": "000000FF" }] }] } });
    // By the plate's preset, the report saying nothing of it, and by the
    // report alone.
    refuses("O1D", plain(), H2D, "do not both have two extruders");
    refuses("C12", samples::h2d(), P1S, "do not both have two extruders");
    // The H2C that does not name its extruders, and a rack beside two
    // extruders for a plate sliced without one.
    // A printer known to be another one is refused before that.
    {
        let (_mock, probe) = with("O1D", samples::h2d());
        let project = probe.sliced_for(H2C, PLA);
        assert_eq!(status(&probe, project)["key"], "unsupported_printer");
    }
    let mut unnamed = samples::h2c();
    unnamed["device"]["extruder"]["info"] = json!([]);
    refuses("O1C2", unnamed, H2C, "Which extruder prints each filament");
    refuses("O1C2", plain(), H2C, "do not both have two extruders");
    refuses("O1D", samples::h2c(), H2D, "without one");
    let mut unnamed = samples::h2d();
    unnamed["device"]["extruder"]["info"] = json!([]);
    refuses("O1D", unnamed, H2D, "Which extruder prints each filament");
    refuses("C12", samples::h3c(), P1S, "without one");
    // A rack's preset, and a printer that has not said how it is fed.
    refuses("N10", plain(), H3C, "which slot feeds each nozzle");
    let mut silent = samples::h3c();
    silent["device"]["nozzle"]["info"] = json!([]);
    refuses("N10", silent, H3C, "which slot feeds each nozzle");
}

/// A plate on an H2D: its filament's side as the G-code itself says it, a
/// slot of that side sent, one of the other refused.
#[test]
fn a_plate_goes_to_the_side_it_was_sliced_for() {
    for (model, preset) in [
        ("O1D", H2D),
        ("O1E", "Bambu Lab H2D Pro 0.4 nozzle"),
        ("N6", "Bambu Lab X2D 0.4 nozzle"),
    ] {
        let (mock, probe) = with(model, samples::h2d());
        let project = probe.sliced_for(preset, PLA);
        // The slice names its nozzles, but it is no plate for a rack.
        let plate = (probe.session)
            .bambu_plate(&json!({ "project": project }))
            .unwrap();
        assert_eq!(plate.printed.len(), 1, "{preset}");
        assert!(!plate.rack && !super::rack_untold(&plate, &Default::default()));
        let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
        assert_eq!(
            dialog["status"]["key"], "ams_mapping_success",
            "{preset}: {dialog}"
        );
        assert_eq!(dialog["note"], Value::Null);
        let side = dialog["filaments"][0]["side"].as_str().unwrap().to_owned();
        // One slot of each side, by the AMS's extruder (0 right, 1 left).
        let (own, other, unit, nozzle) = match side.as_str() {
            "left" => (512, 1, r#"{"ams_id":128,"slot_id":0}"#, 1),
            _ => (1, 512, r#"{"ams_id":0,"slot_id":1}"#, 0),
        };
        for tray in dialog["trays"].as_array().unwrap() {
            let number = tray["tray"].as_i64().unwrap();
            let left = number == 512 || number == 254;
            assert_eq!(tray["side"], if left { "left" } else { "right" }, "{tray}");
        }
        assert_eq!(
            dialog["options"]["nozzle_offset_cali"],
            json!({ "shown": true, "value": true })
        );
        assert_eq!(dialog["options"]["use_ams"]["shown"], false);
        let said = probe.refused(
            "bambu_send",
            json!({ "project": project, "mapping": [other], "confirmed": "warning" }),
        );
        assert!(
            said.contains(&format!("sliced for the {side} extruder")),
            "{said}"
        );
        let task = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [own], "confirmed": "warning" }),
        )["task"]
            .as_u64()
            .unwrap();
        assert_eq!(probe.task_end(task)["ok"], true);
        let sent = mock.requests("start_local_print");
        assert_eq!(sent.len(), 1);
        let params = &sent[0]["params"];
        assert!(
            params["ams_mapping2"].as_str().unwrap().contains(unit),
            "{params}"
        );
        let info: Value =
            serde_json::from_str(params["ams_mapping_info"].as_str().unwrap()).unwrap();
        assert_eq!(info[0]["nozzleId"], nozzle);
        let nozzles: Value =
            serde_json::from_str(params["nozzles_info"].as_str().unwrap()).unwrap();
        assert_eq!(
            (&nozzles[0]["id"], &nozzles[1]["id"]),
            (&json!(1), &json!(0))
        );
        assert_eq!(params["auto_offset_cali"], 2);
        assert_eq!(params["nozzle_mapping_request"], "");
        assert_eq!(params["task_use_ams"], true);
    }
}

/// A plate on an H2C: as on two extruders, and the bridge is given what to
/// ask the printer for the rack's nozzle.
#[test]
fn a_plate_goes_to_an_h2c_with_its_nozzles_asked_for() {
    let mut report = samples::h2c();
    let nozzles = &mut report["device"]["nozzle"]["info"];
    nozzles[2]["wear"] = json!(12);
    nozzles[2]["fila_id"] = json!("GFA00");
    nozzles[2]["color_m"] = json!("00AE42FF");
    // Not fit to print with.
    nozzles[7]["stat"] = json!(0b100);
    let (mock, probe) = with("O1C2", report);
    let project = for_h2c(&probe, 2, 0);
    let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
    assert_eq!(dialog["status"]["key"], "ams_mapping_success", "{dialog}");
    assert_eq!(dialog["filaments"][0]["side"], "right");
    assert_eq!(dialog["options"]["nozzle_offset_cali"]["shown"], true);
    let said = probe.refused(
        "bambu_send",
        json!({ "project": project, "mapping": [512], "confirmed": "warning" }),
    );
    assert!(said.contains("sliced for the right extruder"), "{said}");
    let asked = probe.ask(
        "bambu_send",
        json!({ "project": project, "mapping": [1], "confirmed": "warning", "options": { "flow_cali": true } }),
    );
    let task = asked["task"].as_u64().expect("a task");
    assert_eq!(probe.task_end(task)["ok"], true);
    let params = &mock.requests("start_local_print")[0]["params"];
    let read =
        |key: &str| -> Value { serde_json::from_str(params[key].as_str().unwrap()).unwrap() };
    assert_eq!(read("ams_mapping")[0], 1);
    assert_eq!(
        read("ams_mapping2")[0],
        json!({ "ams_id": 0, "slot_id": 1 })
    );
    assert_eq!(read("ams_mapping_info")[0]["nozzleId"], 0);
    assert_eq!(read("nozzles_info").as_array().unwrap().len(), 2);
    assert_eq!(params["auto_offset_cali"], 2);
    let request = &read("nozzle_mapping_request")["print"];
    assert_eq!(request["command"], "get_auto_nozzle_mapping");
    assert_eq!(request["calibration"], 1);
    assert_eq!(request["filament_seq"], json!([-1, 0]));
    assert_eq!(request["ams_mapping"][1], 1);
    assert_eq!(
        request["fila_info"],
        json!([{ "id": 1, "direction": 2, "group": 1, "nozzle_d": "0.40", "nozzle_v": "Standard", "cate": "GFA00", "color": "00AE42FF" }])
    );
    let list = request["nozzle_info"].as_array().unwrap();
    let positions: Vec<i64> = list.iter().map(|n| n["pos"].as_i64().unwrap()).collect();
    assert_eq!(positions, [0, 1, 16, 17, 18, 19, 20]);
    assert_eq!(
        list[2],
        json!({ "pos": 16, "nozzle_d": "0.40", "nozzle_v": "Standard", "wear": 12.0, "cate": "GFA00", "color": "00AE42FF" })
    );
}

/// While the dialog is open the printer is asked once for each plate and
/// mapping; what it answers is told and never stops the send.
#[test]
fn an_h2c_is_asked_before_the_send() {
    let (mock, probe) = with("O1C2", samples::h2c());
    let project = for_h2c(&probe, 2, 0);
    let asked = || -> Vec<Value> {
        (mock.seen.lock().unwrap().messages.iter())
            .map(|message| message["print"].clone())
            .filter(|print| print["command"] == "get_auto_nozzle_mapping")
            .collect()
    };
    let look = |slot: i64| {
        let dialog = probe.ask(
            "bambu_send_prepare",
            json!({ "project": project, "mapping": [slot] }),
        );
        assert_eq!(dialog["status"]["can_send"], slot != 512, "{dialog}");
        dialog["note"].clone()
    };
    let waiting = json!({ "message": "Asking the printer how it maps the filaments to its nozzles...", "warning": false });
    // A slot of the other side cannot be sent, so nothing is asked.
    assert_eq!(look(512), Value::Null);
    assert!(asked().is_empty());
    assert_eq!(look(1), waiting);
    assert_eq!(look(1), waiting);
    let first = asked();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["filament_seq"], json!([-1, 0]));
    assert_ne!(first[0]["sequence_id"], "0");
    let answer = |sequence: &Value, result: &str| {
        mock.say(json!({ "command": "get_auto_nozzle_mapping", "sequence_id": sequence, "result": result, "errno": if result == "fail" { 1 } else { 0 } }));
    };
    // The answer to another question is none to this one.
    answer(&json!("1"), "fail");
    answer(&first[0]["sequence_id"], "fail");
    let note = probe.until("the refusal", || {
        Some(look(1)).filter(|note| *note != waiting)
    });
    assert_eq!(note["warning"], true);
    assert!(
        note["message"]
            .as_str()
            .unwrap()
            .starts_with("The printer did not confirm how it maps the filaments to its nozzles (fail 1). The job can still be sent"),
        "{note}"
    );
    // Another slot is another question.
    assert_eq!(look(2), waiting);
    let second = asked();
    assert_eq!(second.len(), 2);
    answer(&second[1]["sequence_id"], "success");
    probe.until("the answer", || look(2).is_null().then_some(()));
    assert_eq!(asked().len(), 2);
}

/// An H2D is never asked, nor an H3C.
#[test]
fn a_printer_with_a_rack_or_two_extruders_alone_is_not_asked() {
    for (model, preset, report) in [("O1D", H2D, samples::h2d()), ("N10", H3C, samples::h3c())] {
        let (mock, probe) = with(model, report);
        let project = probe.sliced_for(preset, PLA);
        let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
        assert_eq!(dialog["status"]["can_send"], true, "{dialog}");
        assert_eq!(dialog["note"], Value::Null);
        let seen = mock.seen.lock().unwrap();
        assert!((seen.messages.iter()).all(|m| m["print"]["command"] != "get_auto_nozzle_mapping"));
    }
}

/// The left extruder has no rack: nothing to ask.
#[test]
fn an_h2c_printing_on_the_left_is_asked_nothing() {
    let (mock, probe) = with("O1C2", samples::h2c());
    let project = for_h2c(&probe, 1, 0);
    let task = probe.ask(
        "bambu_send",
        json!({ "project": project, "mapping": [512], "confirmed": "warning" }),
    )["task"]
        .as_u64()
        .unwrap();
    assert_eq!(probe.task_end(task)["ok"], true);
    let params = &mock.requests("start_local_print")[0]["params"];
    assert_eq!(params["nozzle_mapping_request"], "");
}

/// An H2C whose rack holds High Flow nozzles alone, for a Standard plate, and
/// one that names no nozzle of its rack: asked about, then sent.
#[test]
fn an_h2c_with_other_or_untold_nozzles_is_asked_about() {
    let mut other = samples::h2c();
    for nozzle in other["device"]["nozzle"]["info"].as_array_mut().unwrap() {
        if nozzle["id"] != 1 {
            nozzle["type"] = json!("HH01");
        }
    }
    let mut told = samples::h2d();
    told["fun"] = json!("1000000000000000");
    let mut silent = told.clone();
    silent["device"]["nozzle"]["info"] = json!([]);
    // (report, what is said, the nozzles the printer is asked about)
    let untold = "has not said which nozzles are in its rack";
    for (report, said, listed) in [
        (other, "none of that kind there", Some(8)),
        (told, untold, Some(2)),
        (silent, untold, Some(2)),
        (samples::h2d(), untold, None),
    ] {
        let (mock, probe) = with("O1C2", report);
        let project = for_h2c(&probe, 2, 0);
        let send = |confirmed: Value| {
            probe.ask(
                "bambu_send",
                json!({ "project": project, "mapping": [1], "confirmed": confirmed }),
            )
        };
        let asked = send(Value::Null);
        assert_eq!(asked["confirm"]["blocking"], false, "{asked}");
        assert!(
            asked["confirm"]["lines"].to_string().contains(said),
            "{asked}"
        );
        assert!(mock.requests("start_local_print").is_empty());
        let task = send(json!("warning"))["task"].as_u64().unwrap();
        assert_eq!(probe.task_end(task)["ok"], true);
        let params = &mock.requests("start_local_print")[0]["params"];
        let request = params["nozzle_mapping_request"].as_str().unwrap();
        let count = serde_json::from_str::<Value>(request)
            .ok()
            .map(|r| r["print"]["nozzle_info"].as_array().unwrap().len());
        assert_eq!(count, listed, "{request}");
    }

    // From the left extruder alone the rack is no matter, and that
    // extruder's own nozzle is still held to the plate's size.
    for (size, refused) in [(0.4, false), (0.6, true)] {
        let mut report = samples::h2d();
        report["fun"] = json!("1000000000000000");
        for nozzle in report["device"]["nozzle"]["info"].as_array_mut().unwrap() {
            if nozzle["id"] == 1 {
                nozzle["diameter"] = json!(size);
            }
        }
        let (_mock, probe) = with("O1C2", report);
        let project = for_h2c(&probe, 1, 0);
        let asked = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [512] }),
        );
        let lines = asked["confirm"]["lines"].to_string();
        assert!(!lines.contains(untold), "{asked}");
        assert_eq!(asked["confirm"]["blocking"], refused, "{asked}");
        assert_eq!(
            lines.contains("T1 0.4 mm (printer: 0.6 mm)"),
            refused,
            "{asked}"
        );
    }
}

/// Two extruders fed by their spool holders alone: the filament goes to its
/// side's holder, as the reference sends one beside an AMS.
#[test]
fn a_printer_with_spool_holders_alone_is_sent_to() {
    for (model, report) in [("O1D", samples::h2d()), ("O1C2", samples::h2c())] {
        let mut report = report;
        report["ams"] = json!({ "ams_exist_bits": "0", "tray_exist_bits": "0", "ams": [] });
        report["vir_slot"] = json!([
            { "id": "254", "tray_type": "PLA", "tray_info_idx": "GFA00", "tray_color": "00AE42FF" },
            { "id": "255", "tray_type": "PLA", "tray_info_idx": "GFA00", "tray_color": "00AE42FF" },
        ]);
        let mock = Mock::new(Setup::default());
        let probe = Probe::new(Some(&mock));
        probe.ask(
            "bambu_printer_add",
            json!({ "name": "Spools", "ip": "192.168.1.20", "access_code": CODE, "serial": "01P09C470100142", "model": model }),
        );
        probe.connected();
        mock.report(report);
        let project = match model {
            "O1D" => probe.sliced_for(H2D, PLA),
            _ => for_h2c(&probe, 2, 0),
        };
        let dialog = probe.until("the holders", || {
            let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
            (dialog["trays"].as_array().unwrap().len() == 2).then_some(dialog)
        });
        assert_eq!(dialog["status"]["key"], "ams_mapping_success", "{dialog}");
        assert_eq!(
            dialog["options"]["use_ams"],
            json!({ "shown": false, "value": true })
        );
        let (own, other, nozzle) = match dialog["filaments"][0]["side"].as_str().unwrap() {
            "left" => (254, 255, 1),
            _ => (255, 254, 0),
        };
        assert_eq!(dialog["filaments"][0]["tray"], own);
        let said = probe.refused(
            "bambu_send",
            json!({ "project": project, "mapping": [other], "confirmed": "warning" }),
        );
        assert!(said.contains("feeds the other extruder"), "{said}");
        let task = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [own], "confirmed": "warning" }),
        )["task"]
            .as_u64()
            .unwrap();
        assert_eq!(probe.task_end(task)["ok"], true);
        let params = &mock.requests("start_local_print")[0]["params"];
        let read =
            |key: &str| -> Value { serde_json::from_str(params[key].as_str().unwrap()).unwrap() };
        assert_eq!(read("ams_mapping")[0], -1);
        assert_eq!(
            read("ams_mapping2")[0],
            json!({ "ams_id": own, "slot_id": 0 })
        );
        assert_eq!(read("ams_mapping_info")[0]["nozzleId"], nozzle);
        assert_eq!(params["task_use_ams"], false);

        // No holder either: nothing to print from.
        let mut bare = match model {
            "O1D" => samples::h2d(),
            _ => samples::h2c(),
        };
        bare["ams"] = json!({ "ams_exist_bits": "0", "tray_exist_bits": "0", "ams": [] });
        bare["vir_slot"] = json!([]);
        mock.report(bare);
        let said = probe.until("nothing to print from", || {
            let status = status(&probe, project);
            (status["key"] == "not_sent_to").then(|| status["message"].to_string())
        });
        assert!(said.contains("no AMS and no spool holder"), "{said}");
    }
}

/// What an H2C's rack lacks refuses the send, in the reference's words.
#[test]
fn an_h2c_without_the_nozzles_of_the_plate_is_refused() {
    let change = |diameter: f64, kind: &str| {
        let mut report = samples::h2c();
        for nozzle in report["device"]["nozzle"]["info"].as_array_mut().unwrap() {
            // The left extruder's stays.
            if nozzle["id"] != 1 {
                nozzle["diameter"] = json!(diameter);
                nozzle["type"] = json!(kind);
            }
        }
        report
    };
    for (report, slot, said) in [
        (
            change(0.6, "HS01"),
            0,
            "that extruder: T2 0.4 mm (printer: 0.6 mm). Change",
        ),
        (
            change(0.6, "HS01"),
            3,
            "Right slot 3 needs a 0.4 mm nozzle, but the printer reports none of that size on this extruder (it has 0.6, 0.6, 0.6, 0.6, 0.6, 0.6, 0.6 mm). Mount a 0.4 mm nozzle, or change the slot's size.",
        ),
    ] {
        let (mock, probe) = with("O1C2", report);
        let project = for_h2c(&probe, 2, slot);
        let asked = probe.ask(
            "bambu_send",
            json!({ "project": project, "mapping": [1], "confirmed": "warning" }),
        );
        assert_eq!(asked["confirm"]["blocking"], true, "{said}: {asked}");
        let lines = asked["confirm"]["lines"].as_array().unwrap();
        assert!(
            lines.iter().any(|l| l.as_str().unwrap().contains(said)),
            "{said}: {asked}"
        );
        // The refusal, and nothing else but the opening and closing words.
        assert_eq!(lines.len(), 3, "{asked}");
        assert!(mock.requests("start_local_print").is_empty());
    }
}

fn on_the_rack(printed: Vec<edge_engine::sliced_file::PrintedNozzle>) -> super::PlateInfo {
    super::PlateInfo {
        filaments: Vec::new(),
        filament_ids: Vec::new(),
        project_filaments: 3,
        hrc: Vec::new(),
        bed: String::new(),
        model_id: None,
        nozzle_diameter: None,
        plate: 1,
        extruders: 2,
        rack: true,
        rack_needs: Vec::new(),
        sides: None,
        diameters: vec![0.4, 0.4],
        flows: Vec::new(),
        printed,
        pinned: Vec::new(),
    }
}

/// A filament too hard for every nozzle of its size and kind on the right
/// refuses the send; one hard enough there, or one of unknown steel, will do.
#[test]
fn a_filament_too_hard_for_the_whole_rack_is_found() {
    use crate::ultranet::{
        machine::Machine,
        mapping::{Filament, Sides},
    };
    let sides = Sides::new(vec![2], &[1, 0], &[0]).unwrap();
    let mut plate = on_the_rack(vec![edge_engine::sliced_file::PrintedNozzle {
        filament: 0,
        extruder: 1,
        group: 1,
        place: 1,
        diameter: 0.4,
        kind: "Standard",
    }]);
    plate.filaments = vec![Filament::default()];
    plate.hrc = vec![("PET-CF".into(), 40)];
    for (last, found) in [("HS00", true), ("HS01", false), ("HS", false)] {
        let mut report = samples::h2c();
        for nozzle in report["device"]["nozzle"]["info"].as_array_mut().unwrap() {
            nozzle["type"] = json!("HS00");
        }
        report["device"]["nozzle"]["info"][7]["type"] = json!(last);
        let mut machine = Machine::default();
        machine.read(&json!({ "print": report }).to_string());
        let said = super::too_hard(&plate, &sides, &machine);
        assert_eq!(
            said.is_some_and(|(kind, _)| kind == "PET-CF"),
            found,
            "{last}"
        );
    }
}

/// More places set by number than the printer has nozzles of the size
/// (test_nozzle_rack_slots.cpp's rule): those set by number each need one,
/// the others of a size can share.
#[test]
fn places_of_a_rack_are_counted() {
    use crate::ultranet::{machine::Machine, mapping::Sides};
    use edge_engine::sliced_file::PrintedNozzle;
    let mut machine = Machine::default();
    let mut report = samples::h2c();
    let info = report["device"]["nozzle"]["info"].as_array_mut().unwrap();
    info[7]["diameter"] = json!(0.6);
    machine.read(&json!({ "print": report }).to_string());
    let on = |filament: usize, place: usize, diameter: f64| PrintedNozzle {
        filament,
        extruder: 1,
        group: place as u32,
        place,
        diameter,
        kind: "Standard",
    };
    let sides = Sides::new(vec![2, 2, 2], &[1, 0], &[0, 1, 2]).unwrap();
    let problems = |printed: Vec<PrintedNozzle>, pinned: &[usize]| {
        let mut plate = on_the_rack(printed);
        plate.pinned = pinned.to_vec();
        super::rack_problems(&plate, &sides, &machine).0
    };
    let two = || vec![on(0, 5, 0.6), on(1, 6, 0.6), on(2, 1, 0.4)];
    assert_eq!(
        problems(two(), &[0, 1]),
        [
            "Right slot 5, Right slot 6: this job prints with 2 separate 0.6 mm nozzles, but the printer reports 1 (it has 0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.6 mm). Mount another 0.6 mm nozzle, or pin those filaments to one slot."
        ]
    );
    // Not set by number, or both to one place.
    assert!(problems(two(), &[0]).is_empty());
    assert!(problems(two(), &[]).is_empty());
    assert!(problems(vec![on(0, 6, 0.6), on(1, 6, 0.6)], &[0, 1]).is_empty());
}

/// The side comes from the file sent, not from the project's settings.
#[test]
fn the_side_is_the_files_own() {
    let map = |text: &str| super::sliced_map(text.as_bytes());
    assert_eq!(map("; a = 1\n; filament_map = 2,1,2\nG1"), [2, 1, 2]);
    assert_eq!(map("; a\n; filament_map = 1"), [1]);
    assert!(map("; a\n; filament_map_mode = Manual\n").is_empty());
}

/// Each extruder's own nozzle is looked at, left and right not mixed up.
#[test]
fn the_nozzle_of_the_side_that_prints_is_checked() {
    let (_mock, probe) = with("O1D", samples::h2d());
    let project = probe.sliced_for(H2D, PLA);
    let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
    let side = dialog["filaments"][0]["side"].as_str().unwrap().to_owned();
    // The printer's nozzle 0 is on the right.
    let (own, other) = if side == "left" { (1, 0) } else { (0, 1) };
    for (at, warned) in [(other, false), (own, true)] {
        let mut report = samples::h2d();
        report["device"]["nozzle"]["info"][at]["diameter"] = json!(0.6);
        report["device"]["nozzle"]["info"][at]["type"] = json!("HH01");
        let (_mock, probe) = with("O1D", report);
        let project = probe.sliced_for(H2D, PLA);
        let asked = probe.ask("bambu_send", json!({ "project": project }));
        let lines = asked["confirm"]["lines"].to_string();
        assert_eq!(lines.contains("nozzle memorized: 0.6"), warned, "{lines}");
        assert_eq!(lines.contains("reports another kind"), warned, "{lines}");
    }
}

// ---- Device: these printers looked at (pretend_printer_tests.cpp's
// reports, bambu_rack_temps_tests.cpp's rack) ----

fn device(probe: &Probe, model: &str) -> Value {
    let preset = match model {
        "O1D" => H2D,
        _ => H3C,
    };
    let project = probe.sliced_for(preset, PLA);
    json!({ "project": project })
}

fn look(probe: &Probe, args: &Value) -> Value {
    probe.until("the page", || {
        let read = probe.ask("device_read", args.clone());
        read["reading"].is_object().then_some(read)
    })
}

fn command(probe: &Probe, args: &Value, command: Value) -> Result<Value, String> {
    let mut asked = args.clone();
    for (key, value) in command.as_object().unwrap() {
        asked[key] = value.clone();
    }
    asked["confirmed"] = json!(true);
    probe.session.call("device_command", &asked)
}

fn names(list: &Value, key: &str) -> Vec<String> {
    (list.as_array().unwrap().iter())
        .map(|v| v[key].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn an_h2d_is_drawn_with_both_sides() {
    let mut report = samples::h2d();
    // The left at 220 of 240, the right at 30, off; a hotend in the left
    // alone.
    report["device"]["extruder"]["info"][0]["temp"] = json!(30);
    report["device"]["extruder"]["info"][1]["temp"] = json!((240 << 16) | 220);
    report["device"]["extruder"]["info"][1]["info"] = json!(0b1010);
    report["device"]["airduct"] =
        json!({ "parts": [{ "id": 1 << 4, "state": 40 }, { "id": 3 << 4, "state": 70 }] });
    let (mock, probe) = with("O1D", report);
    let args = device(&probe, "O1D");
    let read = look(&probe, &args);
    let (caps, r) = (&read["caps"], &read["reading"]);
    assert_eq!(
        names(&caps["heaters"], "label")[..2],
        ["Left extruder", "Right extruder"]
    );
    let heater = |id: &str| {
        (r["heaters"].as_array().unwrap().iter())
            .find(|h| h["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        heater("nozzle1"),
        json!({ "id": "nozzle1", "now": 220.0, "target": 240.0 })
    );
    assert_eq!(
        heater("nozzle0"),
        json!({ "id": "nozzle0", "now": 30.0, "target": 0.0 })
    );
    assert_eq!(r["rack"], json!([]));
    assert_eq!(
        names(&r["slots"], "name"),
        [
            "AMS 2 Pro A · Right extruder",
            "AMS B · Right extruder",
            "AMS HT A · Left extruder",
            "Ext Spool"
        ]
    );
    assert_eq!(names(&r["slots"][3]["slots"], "name"), ["Ext-L", "Ext-R"]);
    // Each extruder's own slot: A2 in the right, the AMS HT's in the left.
    let active: Vec<String> = (r["slots"].as_array().unwrap().iter())
        .flat_map(|unit| unit["slots"].as_array().unwrap().clone())
        .filter(|slot| slot["active"] == true)
        .map(|slot| slot["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(active, ["A2", "A"]);
    assert_eq!(
        r["fans"],
        json!([{ "id": "part", "percent": 40 }, { "id": "chamber", "percent": 70 }])
    );
    assert_eq!(caps["jog"]["extrude"], false);

    let last = || mock.seen.lock().unwrap().messages.last().unwrap()["print"].clone();
    command(
        &probe,
        &args,
        json!({ "action": "temperature", "heater": "nozzle1", "target": 210 }),
    )
    .unwrap();
    let sent = last();
    assert_eq!(
        (
            &sent["command"],
            &sent["extruder_index"],
            &sent["target_temp"]
        ),
        (&json!("set_nozzle_temp"), &json!(1), &json!(210))
    );
    command(
        &probe,
        &args,
        json!({ "action": "fan", "fan": "chamber", "percent": 50 }),
    )
    .unwrap();
    let sent = last();
    assert_eq!(
        (&sent["command"], &sent["fan_index"], &sent["speed"]),
        (&json!("set_fan"), &json!(3), &json!(50))
    );
    let before = mock.seen.lock().unwrap().messages.len();
    let said = command(
        &probe,
        &args,
        json!({ "action": "temperature", "heater": "nozzle0", "target": 210 }),
    )
    .unwrap_err();
    assert_eq!(
        said,
        "Right extruder hotend not detected. Cannot set nozzle temperature."
    );
    for refused in [
        json!({ "action": "temperature", "heater": "nozzle", "target": 210 }),
        json!({ "action": "extrude", "mm": 10 }),
    ] {
        command(&probe, &args, refused).unwrap_err();
    }
    let sent = mock.seen.lock().unwrap().messages[before..].to_vec();
    assert!(sent.iter().all(|m| m["print"].is_null()), "{sent:?}");
}

#[test]
fn an_h3c_is_drawn_with_its_rack() {
    let word = |now: i64, target: i64| json!((target << 16) | now);
    let mut report = samples::h3c();
    // bambu_rack_temps_tests.cpp's: place 1 heats to 200, 2 is idle, 3 is
    // in the extruder, 4 is empty.
    report["device"]["nozzle"] = json!({ "state": 0, "exist": (1 << 0) | (1 << 16) | (1 << 17) | (1 << 18), "info": [
        { "id": 0, "type": "HS01", "diameter": 0.4, "addr_id": 2, "temp": word(220, 220), "stat": 0 },
        { "id": 16, "type": "HS01", "diameter": 0.4, "addr_id": 0, "temp": word(181, 200), "stat": 1 << 3 },
        { "id": 17, "type": "HH01", "diameter": 0.6, "addr_id": 1, "temp": word(26, 0), "stat": 0 },
        { "id": 19, "type": "", "addr_id": 3 },
    ] });
    let (_mock, probe) = with("N10", report);
    let args = device(&probe, "N10");
    let read = look(&probe, &args);
    let r = &read["reading"];
    let rack = &r["rack"];
    assert_eq!(names(rack, "name"), ["1", "2", "3", "4"]);
    assert_eq!(names(rack, "state"), ["heating", "idle", "", ""]);
    assert_eq!(
        (&rack[0]["now"], &rack[0]["target"]),
        (&json!(181.0), &json!(200.0))
    );
    assert_eq!(rack[1]["size"], "0.6 mm");
    assert_eq!(
        (&rack[2]["mounted"], &rack[2]["now"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(
        (&rack[3]["present"], &rack[3]["now"]),
        (&json!(false), &Value::Null)
    );

    // The unit by its model, its slots by number, the one that is loaded
    // (8193: unit 32, slot 1), and the holders from "1-Ext".
    assert_eq!(names(&r["slots"], "name"), ["AMS 3H", "Ext Spool"]);
    let slots = &r["slots"][0]["slots"];
    assert_eq!(names(slots, "name")[..3], ["1", "2", "3"]);
    assert_eq!(
        (&slots[0]["active"], &slots[1]["active"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(names(&r["slots"][1]["slots"], "name")[0], "1-Ext");
    // Without the air duct's report no fan of it is set from here.
    let fans = read["caps"]["fans"].as_array().unwrap();
    assert!(fans.iter().all(|fan| fan["settable"] == false));
    command(
        &probe,
        &args,
        json!({ "action": "fan", "fan": "part", "percent": 50 }),
    )
    .unwrap_err();
}

/// A rack that says no temperature (H2C), and two extruders that do, have
/// no rack to show.
#[test]
fn a_rack_that_tells_nothing_is_not_drawn() {
    let mut report = samples::h3c();
    for nozzle in report["device"]["nozzle"]["info"].as_array_mut().unwrap() {
        nozzle.as_object_mut().unwrap().remove("temp");
    }
    let (_mock, probe) = with("N10", report);
    let args = device(&probe, "N10");
    assert_eq!(look(&probe, &args)["reading"]["rack"], json!([]));
}

/// The H2C's rack beside its two extruders: each place by what it holds.
#[test]
fn an_h2c_is_drawn_with_both_sides_and_its_rack() {
    let mut report = samples::h2c();
    let nozzle = &mut report["device"]["nozzle"];
    nozzle["info"][3]["type"] = json!("HH01");
    nozzle["info"][3]["diameter"] = json!(0.6);
    // The last place holds none.
    nozzle["exist"] = json!(0x1F0003);
    let (mock, probe) = with("O1C2", report);
    let args = json!({ "project": probe.sliced_for(H2C, PLA) });
    let read = look(&probe, &args);
    let r = &read["reading"];
    assert_eq!(
        names(&read["caps"]["heaters"], "label")[..2],
        ["Left extruder", "Right extruder"]
    );
    assert_eq!(names(&r["rack"], "name"), ["1", "2", "3", "4", "5", "6"]);
    assert_eq!(r["rack"][0]["size"], "0.4 mm Standard");
    assert_eq!(r["rack"][1]["size"], "0.6 mm High Flow");
    assert_eq!(r["rack"][1]["now"], Value::Null);
    assert_eq!(
        (&r["rack"][4]["present"], &r["rack"][5]["present"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        names(&r["slots"], "name"),
        [
            "AMS 2 Pro A · Right extruder",
            "AMS B · Right extruder",
            "AMS HT A · Left extruder",
            "Ext Spool"
        ]
    );
    let before = mock.seen.lock().unwrap().messages.len();
    command(
        &probe,
        &args,
        json!({ "action": "temperature", "heater": "nozzle", "target": 210 }),
    )
    .unwrap_err();
    assert_eq!(mock.seen.lock().unwrap().messages.len(), before);
}
