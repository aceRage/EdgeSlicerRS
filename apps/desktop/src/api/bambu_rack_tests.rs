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
    // The H2C, whatever it reports, and a rack beside two extruders.
    refuses("O1C2", samples::h2d(), "Bambu Lab H2C 0.4 nozzle", "(H2C)");
    let mut racked = samples::h2d();
    racked["device"]["nozzle"]["info"][1]["id"] = json!(16);
    refuses("O1D", racked, H2D, "(H2C)");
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
        let dialog = probe.ask("bambu_send_prepare", json!({ "project": project }));
        assert_eq!(
            dialog["status"]["key"], "ams_mapping_success",
            "{preset}: {dialog}"
        );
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
