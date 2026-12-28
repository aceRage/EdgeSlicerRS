//! "Send print job to" for a printer with a nozzle rack (H3C, P3C), and
//! the refusal of those this app does not map, against the mock bridge.

use serde_json::{Value, json};

use super::tests::{CODE, Probe};
use crate::ultranet::{
    mock::{Mock, Setup},
    samples,
};

const H3C: &str = "Bambu Lab H3C 0.4 nozzle";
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
    // By the plate's preset, the report saying nothing of it.
    refuses("O1D", plain(), "Bambu Lab H2D 0.4 nozzle", "two extruders");
    // By the report alone.
    refuses("C12", samples::h2d(), P1S, "two extruders");
    refuses("C12", samples::h3c(), P1S, "without one");
    // A rack's preset, and a printer that has not said how it is fed.
    refuses("N10", plain(), H3C, "which slot feeds each nozzle");
    let mut silent = samples::h3c();
    silent["device"]["nozzle"]["info"] = json!([]);
    refuses("N10", silent, H3C, "which slot feeds each nozzle");
}
