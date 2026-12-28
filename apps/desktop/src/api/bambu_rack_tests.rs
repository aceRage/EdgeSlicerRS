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
