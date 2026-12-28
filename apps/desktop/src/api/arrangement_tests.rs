//! "Filament arrangement..." against the mock bridge.

use serde_json::{Value, json};

use super::ams_sync_tests::{push, with};
use super::tests::Probe;
use crate::ultranet::samples;

const H2D: &str = "Bambu Lab H2D 0.4 nozzle";
const PLA: &str = "Bambu PLA Basic";

/// The small project on an H2D, its first plate printed in filaments 1 and
/// 2: a red and a yellow PLA.
fn two_colours(probe: &Probe) -> u64 {
    let id = probe.sliced_for(H2D, PLA);
    while probe.ask("flush_volumes", json!({}))["count"] != 2 {
        let count = probe.ask("flush_volumes", json!({}))["count"].as_u64();
        let op = if count < Some(2) {
            "add"
        } else {
            "remove_last"
        };
        probe.ask("filament_edit", json!({ "op": op }));
    }
    for (filament, colour) in [(1, "#E0201D"), (2, "#F4EE2A")] {
        probe.ask(
            "filament_edit",
            json!({ "op": "colour", "filament": filament, "colour": colour }),
        );
    }
    let scene = probe.ask("scene", json!({}));
    let object = &scene["objects"][0];
    let parts = &object["part_list"];
    probe.ask(
        "scene_edit",
        json!({ "op": "part_filament", "object": object["id"], "parts": [parts[0]["id"]], "filament": 1 }),
    );
    probe.ask(
        "scene_edit",
        json!({ "op": "part_filament", "object": object["id"], "parts": [parts[1]["id"]], "filament": 2 }),
    );
    id
}

fn look(probe: &Probe) -> Value {
    probe.ask("arrangement", json!({}))
}

fn act(probe: &Probe, now: &Value, act: Value) -> Value {
    probe.ask(
        "arrangement",
        json!({ "map": now["map"], "trays": now["trays"], "none": now["none"], "act": act }),
    )
}

fn confirm(probe: &Probe, now: &Value) -> Value {
    probe.ask(
        "scene_edit",
        json!({ "op": "plate_arrange", "plate": now["plate"], "map": now["map"], "trays": now["trays"] }),
    )
}

/// The filaments with their side and slot.
fn put(now: &Value) -> Vec<(u64, u64, Value)> {
    (now["filaments"].as_array().unwrap().iter())
        .map(|own| {
            (
                own["filament"].as_u64().unwrap(),
                own["side"].as_u64().unwrap(),
                own["slot"].clone(),
            )
        })
        .collect()
}

fn due(probe: &Probe) -> Value {
    probe.ask("arrangement_due", json!({}))
}

/// The filament maps the plate's slice came to, by its G-code.
fn sliced(probe: &Probe, id: u64) -> String {
    probe.sliced_again(id);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plate.gcode");
    probe.ask("export", json!({ "project": id, "path": path }));
    let gcode = std::fs::read_to_string(path).unwrap();
    let line = gcode
        .lines()
        .find_map(|line| line.strip_prefix("; filament_map = "));
    line.unwrap().to_owned()
}

#[test]
fn filaments_go_to_the_slots_that_suit_them_and_are_sliced_so() {
    let (mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    let sent = mock.requests("send_message_to_printer").len();
    // The red PLA is in the AMS HT, which feeds the left one, the yellow one
    // in the first AMS's last slot.
    let now = look(&probe);
    assert_eq!(now["synced"], true, "{now}");
    assert_eq!(now["arranged"], false);
    assert_eq!(put(&now), [(1, 1, json!([128, 0])), (2, 2, json!([0, 3]))]);
    assert_eq!(
        now["status"],
        "Synced with Desk. Left: 1 x AMS HT, 1 nozzle (Standard). Right: 2 x AMS, external spool (PETG), 1 nozzle (Standard)."
    );
    // Nobody arranged it: nothing is asked.
    assert_eq!(due(&probe), Value::Null);

    // Swapped, each has the slot of its new side that suits it best.
    let swapped = act(&probe, &now, json!("swap"));
    assert_eq!(
        put(&swapped),
        [(1, 2, json!([0, 3])), (2, 1, json!([128, 0]))]
    );
    assert_eq!(put(&act(&probe, &swapped, json!("auto"))), put(&now));
    // Both on one side, with spools on both.
    let one = act(&probe, &now, json!({ "move": 1, "side": 2 }));
    assert_eq!(put(&one)[0].1, 2);
    assert!(one["hint"].as_str().unwrap().contains("right extruder"));
    // The slot of the other side cannot be confirmed.
    let crossed = act(&probe, &now, json!({ "slot": 1, "at": [0, 1] }));
    assert_eq!(
        crossed["wrong"],
        json!(["Filament 1: slot A2 feeds the other extruder."])
    );

    // Without one, until it is moved.
    let none = act(&probe, &now, json!({ "slot": 1, "at": null }));
    assert_eq!(put(&none)[0], (1, 1, Value::Null));
    let kept = act(&probe, &none, Value::Null);
    assert_eq!(put(&kept), put(&none));

    // Confirmed: it is what is sliced, with a step back and forth.
    confirm(&probe, &swapped);
    assert_eq!(sliced(&probe, id), "2,1");
    assert_eq!(look(&probe)["arranged"], true);
    assert_eq!(due(&probe), Value::Null);
    confirm(&probe, &now);
    assert_eq!(sliced(&probe, id), "1,2");
    probe.ask("undo", json!({}));
    assert_eq!(put(&look(&probe)), put(&swapped));
    assert_eq!(sliced(&probe, id), "2,1");
    probe.ask("redo", json!({}));
    assert_eq!(put(&look(&probe)), put(&now));

    // Saved, and opened again.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arranged.3mf");
    confirm(&probe, &swapped);
    probe.ask("project_save", json!({ "project": id, "path": path }));
    let again = probe.ask("project_open", json!({ "path": path }))["id"]
        .as_u64()
        .unwrap();
    let opened = look(&probe);
    assert_eq!(
        (opened["project"].as_u64(), put(&opened)),
        (Some(again), put(&swapped))
    );
    assert_eq!(due(&probe), Value::Null);
    assert_eq!(sliced(&probe, again), "2,1");

    // Back to the automatic grouping.
    probe.ask(
        "scene_edit",
        json!({ "op": "plate_arrange", "plate": opened["plate"], "map": null }),
    );
    assert_eq!(look(&probe)["arranged"], false);
    // The printer was told nothing.
    assert_eq!(mock.requests("send_message_to_printer").len(), sent);
}

#[test]
fn a_plate_is_asked_about_again_when_it_no_longer_fits() {
    let (mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    let now = look(&probe);
    confirm(&probe, &now);
    assert_eq!(due(&probe), Value::Null);
    // Another spool: the slot is not the plate's any more.
    let mut report = samples::h2d();
    report["ams"]["ams"][0]["tray"][1]["tray_color"] = json!("112233FF");
    push(&mock, &probe, report);
    assert_eq!(due(&probe), json!({ "plate": now["plate"] }));
    assert_eq!(
        look(&probe)["why"],
        "The printer's spools or nozzles changed since this plate was last confirmed."
    );
    confirm(&probe, &look(&probe));
    assert_eq!(due(&probe), Value::Null);
    // The plate's own filaments.
    probe.ask(
        "filament_edit",
        json!({ "op": "colour", "filament": 1, "colour": "#0000FF" }),
    );
    assert_eq!(
        look(&probe)["why"],
        "The plate's filaments changed since it was last confirmed."
    );
    assert_eq!(due(&probe), json!({ "plate": now["plate"] }));
    confirm(&probe, &look(&probe));
    // A filament put on a side under "Print on".
    probe.ask(
        "filament_edit",
        json!({ "op": "nozzle", "filament": 1, "nozzle": 2 }),
    );
    let pinned = look(&probe);
    assert_eq!(put(&pinned)[0].1, 2);
    assert_eq!(
        pinned["why"],
        "The plate's grouping changed since it was last confirmed."
    );
    confirm(&probe, &pinned);
    assert_eq!(sliced(&probe, id), "2,2");
    // On a printer of one nozzle there is nothing to arrange, and it slices.
    let on = |model: &str| {
        let printer = json!({ "project": id, "vendor": "BBL", "model": model });
        probe.ask("printer_select", printer);
    };
    let models =
        ["Bambu Lab P1S", "Bambu Lab H2D"].map(|model| json!({ "vendor": "BBL", "model": model }));
    probe.ask("printers_save", json!({ "models": models }));
    on("Bambu Lab P1S");
    assert_eq!(look(&probe), Value::Null);
    assert_eq!(due(&probe), Value::Null);
    // The sides were the other printer's.
    on("Bambu Lab H2D");
    assert_eq!(look(&probe)["arranged"], false);
}

#[test]
fn an_arrangement_needs_no_printer() {
    // Another model is picked in Device.
    let (_mock, probe) = with("C12", json!({}));
    let id = two_colours(&probe);
    let now = look(&probe);
    assert_eq!(now["synced"], false);
    assert!(
        now["status"].as_str().unwrap().contains("Not synced"),
        "{now}"
    );
    let moved = act(&probe, &now, json!({ "move": 2, "side": 1 }));
    let moved = act(&probe, &moved, json!({ "move": 1, "side": 2 }));
    assert_eq!(put(&moved), [(1, 2, Value::Null), (2, 1, Value::Null)]);
    confirm(&probe, &moved);
    assert_eq!(due(&probe), Value::Null);
    assert_eq!(sliced(&probe, id), "2,1");
}

/// A part only the left nozzle reaches: its filament starts there whatever
/// the slots are, and cannot be confirmed on the other, for the reason the
/// slice gives.
#[test]
fn a_filament_is_kept_off_the_nozzle_that_does_not_reach() {
    let mut report = samples::h2d();
    // The red spool is on the right as well, so that it would do there.
    report["ams"]["ams"][0]["tray"][1]["tray_color"] = json!("E0201DFF");
    report["ams"]["ams"][2]["tray"][0]["tray_color"] = json!("101010FF");
    let (_mock, probe) = with("O1D", report);
    let id = two_colours(&probe);
    assert_eq!(put(&look(&probe))[0].1, 2);
    let world = |probe: &Probe| probe.ask("scene", json!({ "project": id }))["placings"][0].clone();
    let own = world(&probe);
    let mut matrix: Vec<f64> = serde_json::from_value(own["matrix"].clone()).unwrap();
    // The left edge of the bed is the left nozzle's alone.
    matrix[12] -= own["box"][0][0].as_f64().unwrap() - 2.0;
    probe.ask(
        "scene_edit",
        json!({ "op": "transform", "copies": [{ "id": own["id"], "matrix": matrix }] }),
    );
    let now = look(&probe);
    assert_eq!(now["filaments"][0]["off"], json!([false, true]), "{now}");
    assert_eq!(put(&now)[0], (1, 1, json!([128, 0])));
    assert_eq!(now["wrong"], json!([]));
    let moved = act(&probe, &now, json!({ "move": 1, "side": 2 }));
    let wrong = moved["wrong"][0].as_str().unwrap().to_owned();
    assert!(
        wrong.starts_with("Filament 1 is assigned to the right nozzle"),
        "{wrong}"
    );
    // "Auto" puts it back.
    assert_eq!(put(&act(&probe, &moved, json!("auto"))), put(&now));
    confirm(&probe, &moved);
    probe.ask("slice", json!({ "project": id }));
    let said = probe.until("the slice", || {
        let status = probe.ask("status", json!({ "project": id }));
        (status["state"] != "slicing").then_some(status)
    });
    assert!(said.to_string().contains(&wrong), "{said}");
}

/// Each filament's slot in the send dialog, and what is said of those
/// confirmed that it does not have.
fn offered(probe: &Probe, id: u64) -> (Vec<i64>, Vec<String>) {
    let dialog = probe.ask("bambu_send_prepare", json!({ "project": id }));
    assert_eq!(dialog["status"]["key"], "ams_mapping_success", "{dialog}");
    assert_eq!(dialog["arrange"], true);
    let slots = dialog["filaments"].as_array().unwrap().iter();
    let said = dialog["unslotted"].as_array().unwrap().iter();
    (
        slots.map(|own| own["tray"].as_i64().unwrap()).collect(),
        said.map(|own| own.as_str().unwrap().to_owned()).collect(),
    )
}

const INSTEAD: &str = "The slots are matched by colour and type instead. Check them, or change the filament arrangement.";

#[test]
fn a_plate_is_sent_from_the_slots_confirmed() {
    let (mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    // The yellow PLA from the green spool in A2, not from the yellow in A4.
    let picked = act(&probe, &look(&probe), json!({ "slot": 2, "at": [0, 1] }));
    // Never arranged: each side's by colour and type.
    probe.sliced_again(id);
    assert_eq!(offered(&probe, id), (vec![3, 512], vec![]));
    confirm(&probe, &picked);
    probe.sliced_again(id);
    assert_eq!(offered(&probe, id), (vec![512, 1], vec![]));

    // Another spool elsewhere does not matter to it.
    let mut report = samples::h2d();
    report["ams"]["ams"][0]["tray"][2]["tray_color"] = json!("112233FF");
    push(&mock, &probe, report);
    assert_eq!(offered(&probe, id), (vec![512, 1], vec![]));

    // Another spool in it does: said in the dialog, and asked at the send.
    let mut report = samples::h2d();
    report["ams"]["ams"][0]["tray"][1]["tray_color"] = json!("112233FF");
    push(&mock, &probe, report);
    let other = "Filament 2: slot A2 holds another spool than when its arrangement was confirmed.";
    assert_eq!(
        offered(&probe, id),
        (vec![512, 3], vec![other.into(), INSTEAD.into()])
    );
    let asked = probe.ask("bambu_send", json!({ "project": id }));
    let lines = asked["confirm"]["lines"].to_string();
    assert!(lines.contains(other) && lines.contains(INSTEAD), "{asked}");
    assert_eq!(asked["confirm"]["answer"], "warning", "{asked}");
    assert!(mock.requests("start_local_print").is_empty());

    // Empty.
    let mut report = samples::h2d();
    report["ams"]["tray_exist_bits"] = json!("100FC");
    push(&mock, &probe, report);
    let (slots, said) = offered(&probe, id);
    assert_eq!(slots, [512, 3]);
    assert_eq!(said[0], "Filament 2: slot A2 is not loaded any more.");

    // Another filament than it was picked for.
    push(&mock, &probe, samples::h2d());
    let colour = |colour: &str| {
        let edit = json!({ "op": "colour", "filament": 2, "colour": colour });
        probe.ask("filament_edit", edit);
        probe.sliced_again(id);
    };
    colour("#56B7E6");
    let (slots, said) = offered(&probe, id);
    assert_eq!(slots, [512, 2]);
    assert_eq!(
        said[0],
        "Filament 2 is another one than when slot A2 was confirmed for it."
    );

    // As it was: sent from there.
    colour("#F4EE2A");
    assert_eq!(offered(&probe, id), (vec![512, 1], vec![]));
    let task = probe.ask(
        "bambu_send",
        json!({ "project": id, "confirmed": "warning" }),
    )["task"]
        .as_u64()
        .unwrap();
    assert_eq!(probe.task_end(task)["ok"], true);
    let sent = mock.requests("start_local_print");
    let units = sent[0]["params"]["ams_mapping2"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(units).unwrap(),
        json!([{ "ams_id": 128, "slot_id": 0 }, { "ams_id": 0, "slot_id": 1 }])
    );
}

/// Confirmed anew, both the dialog and the send go by it at once, and what
/// is sent is what the dialog showed.
#[test]
fn a_new_confirmation_counts_at_once() {
    let (mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    let picked = act(&probe, &look(&probe), json!({ "slot": 2, "at": [0, 1] }));
    confirm(&probe, &picked);
    probe.sliced_again(id);
    let mut report = samples::h2d();
    report["ams"]["ams"][0]["tray"][1]["tray_color"] = json!("112233FF");
    push(&mock, &probe, report);
    assert_eq!(offered(&probe, id).0, [512, 3]);

    let shown = |trays: Value, more: Value| {
        let mut args = json!({ "project": id, "shown": trays });
        (args.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        probe.ask("bambu_send", args)
    };
    let picked = act(&probe, &look(&probe), json!({ "slot": 2, "at": [0, 1] }));
    // The slice stays, so nothing is waited for.
    assert_eq!(confirm(&probe, &picked)["project"]["sliced"], true);
    assert_eq!(offered(&probe, id), (vec![512, 1], vec![]));
    let asked = shown(json!([512, 1]), json!({}));
    assert_eq!(asked["confirm"]["answer"], "printer", "{asked}");

    // The dialog still showed the slots before: nothing is sent from the new
    // ones, not even with the question answered already.
    for more in [json!({}), json!({ "confirmed": "warning" })] {
        let asked = shown(json!([512, 3]), more);
        assert_eq!(asked["confirm"]["blocking"], true, "{asked}");
        let line = asked["confirm"]["lines"][0].as_str().unwrap();
        assert!(line.contains("Nothing was sent"), "{asked}");
    }
    assert!(mock.requests("start_local_print").is_empty());

    // Picked by hand, they are what is asked for.
    let by_hand = json!({ "mapping": [512, 3], "confirmed": "warning" });
    let task = shown(json!([512, 1]), by_hand)["task"].as_u64().unwrap();
    assert_eq!(probe.task_end(task)["ok"], true);
    let sent = mock.requests("start_local_print");
    let units = sent[0]["params"]["ams_mapping2"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(units).unwrap(),
        json!([{ "ams_id": 128, "slot_id": 0 }, { "ams_id": 0, "slot_id": 3 }])
    );
}

/// The holder of the right nozzle, on another printer, and a slot that
/// feeds the other nozzle by now.
#[test]
fn a_confirmed_slot_is_the_printers_it_was_confirmed_for() {
    let (_mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    let now = act(&probe, &look(&probe), json!({ "slot": 2, "at": [255, 0] }));
    confirm(&probe, &now);
    probe.sliced_again(id);
    assert_eq!(offered(&probe, id), (vec![512, 255], vec![]));

    let args = json!({ "project": id });
    let serial = "01P09C470100142";
    let plate = probe.session.bambu_plate(&args).unwrap();
    let mut machine = probe.session.bambu.client.remote(serial).machine;
    let on = |dev_id: &str, machine: &crate::ultranet::machine::Machine| {
        let (mapped, valid, said) = (probe.session).bambu_mapping(&args, dev_id, machine, &plate);
        assert!(valid);
        let slots: Vec<i64> = mapped.iter().map(|own| own.tray_id).collect();
        (slots, said)
    };
    assert_eq!(on(serial, &machine), (vec![512, 255], vec![]));
    assert_eq!(
        on("01P09C470100143", &machine),
        (
            vec![512, 3],
            vec![
                "A different printer is selected since this plate was last confirmed.".into(),
                INSTEAD.into()
            ]
        )
    );
    // The AMS HT moved over to the right nozzle, the first to the left.
    for ams in &mut machine.ams {
        ams.extruder = 1 - ams.extruder;
    }
    let (slots, said) = on(serial, &machine);
    assert_eq!(slots[1], 255);
    assert_eq!(said[0], "Filament 1: slot HT-A feeds the other extruder.");
}

#[test]
fn an_h2c_is_sent_to_from_the_slots_confirmed() {
    let (_mock, probe) = with("O1C2", samples::h2c());
    let id = probe.sliced_for("Bambu Lab H2C 0.4 nozzle", PLA);
    let now = act(&probe, &look(&probe), json!({ "move": 1, "side": 2 }));
    let now = act(&probe, &now, json!({ "slot": 1, "at": [0, 2] }));
    confirm(&probe, &now);
    probe.sliced_again(id);
    assert_eq!(offered(&probe, id), (vec![2], vec![]));
}

/// Supports that name no filament, out of the right nozzle's reach beside an
/// object within it: with everything there the slice refuses the plate, and
/// the window says so before it is confirmed.
#[test]
fn supports_count_where_a_plate_is_arranged() {
    let (_mock, probe) = with("O1D", samples::h2d());
    let id = two_colours(&probe);
    for (key, value) in [
        ("enable_support", "1"),
        ("support_type", "normal(auto)"),
        ("support_expansion", "3"),
    ] {
        probe.ask(
            "settings_set",
            json!({ "project": id, "key": key, "value": value }),
        );
    }
    let own = probe.ask("scene", json!({ "project": id }))["placings"][0].clone();
    let mut matrix: Vec<f64> = serde_json::from_value(own["matrix"].clone()).unwrap();
    matrix[12] -= own["box"][0][0].as_f64().unwrap() - 25.3;
    probe.ask(
        "scene_edit",
        json!({ "op": "transform", "copies": [{ "id": own["id"], "matrix": matrix }] }),
    );
    let now = look(&probe);
    assert_eq!(now["wrong"], json!([]));
    let mut right = now.clone();
    for filament in [1, 2] {
        right = act(&probe, &right, json!({ "move": filament, "side": 2 }));
    }
    let wrong = right["wrong"][0].as_str().unwrap().to_owned();
    assert!(
        wrong.contains("is assigned to the right nozzle, but"),
        "{wrong}"
    );
    // One of them on the left lays them there.
    let one = act(&probe, &right, json!({ "move": 2, "side": 1 }));
    assert_eq!(one["wrong"], json!([]));
    assert_eq!(
        put(&act(&probe, &right, json!("auto")))
            .iter()
            .filter(|own| own.1 == 2)
            .count(),
        0
    );
    confirm(&probe, &one);
    probe.sliced_again(id);
    confirm(&probe, &right);
    probe.ask("slice", json!({ "project": id }));
    let said = probe.until("the slice", || {
        let status = probe.ask("status", json!({ "project": id }));
        (status["state"] != "slicing").then_some(status)
    });
    assert!(said.to_string().contains(&wrong), "{said}");
}
