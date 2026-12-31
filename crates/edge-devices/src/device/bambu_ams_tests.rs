//! The orders of a slot against a printer made of reports: the exact
//! messages (FilamentCommands.hpp), and what each state allows.

use super::*;

/// A printer with one extruder, AMS 1 (slots 1 to 3 full, 4 empty) and an
/// external spool, idle, nothing loaded.
fn one() -> Machine {
    let mut m = Machine::default();
    say(
        &mut m,
        json!({
            "gcode_state": "IDLE", "ams_status": 0, "hw_switch_state": 0,
            "ams": { "ams_exist_bits": "3", "tray_exist_bits": "27", "tray_now": "255", "ams": [
                { "id": "0", "info": "1001", "tray": [
                    { "id": "0", "tray_type": "PLA", "tray_info_idx": "GFL99", "tray_color": "FF0000FF", "nozzle_temp_min": "190", "nozzle_temp_max": "240" },
                    { "id": "1", "tray_type": "PETG", "tray_info_idx": "GFG99", "tray_color": "00FF00FF", "nozzle_temp_min": "220", "nozzle_temp_max": "270" },
                    { "id": "2", "tray_type": "PLA", "tray_info_idx": "GFA00", "tray_color": "0000FFFF", "tag_uid": "9A3B12F400000100", "nozzle_temp_min": "190", "nozzle_temp_max": "230" },
                    { "id": "3" },
                ] },
                { "id": "1", "info": "1001", "tray": [
                    { "id": "1", "tray_type": "PLA", "tray_info_idx": "GFL99", "tray_color": "FF0000FF", "tag_uid": "0000000000000000" },
                ] },
            ] },
            "vt_tray": { "id": "254", "tray_type": "TPU", "tray_info_idx": "GFU99", "tray_color": "FFFFFFFF", "nozzle_temp_min": "200", "nozzle_temp_max": "250" },
        }),
    );
    m
}

fn say(m: &mut Machine, print: Value) {
    let mut print = print;
    print["command"] = json!("push_status");
    assert!(m.read(&json!({ "print": print }).to_string()));
}

/// The message, without its number.
fn sent(m: &Machine, what: Order) -> Value {
    let mut message = order(m, &what, "P1S").unwrap().1["print"].take();
    assert!(message["sequence_id"].is_string());
    message.as_object_mut().unwrap().remove("sequence_id");
    message
}

fn why(m: &Machine, what: Order) -> String {
    order(m, &what, "P1S").expect_err("should be refused")
}

fn load(unit: i64, slot: i64) -> Order {
    Order::Load { unit, slot }
}

fn unload(unit: i64, slot: i64) -> Order {
    Order::Unload { unit, slot }
}

fn tray_now(m: &mut Machine, now: &str, switch: i64) {
    say(
        m,
        json!({ "hw_switch_state": switch, "ams": { "tray_now": now } , "vt_tray": { "id": "254", "tray_type": "TPU", "tray_info_idx": "GFU99", "tray_color": "FFFFFFFF", "nozzle_temp_min": "200", "nozzle_temp_max": "250" } }),
    );
}

#[test]
fn a_slot_is_loaded_and_unloaded_with_the_reference_s_message() {
    let mut m = one();
    // Nothing loaded: the printer picks the temperatures.
    assert_eq!(
        sent(&m, load(0, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": -1, "tar_temp": -1, "ams_id": 0, "target": 0, "slot_id": 0 })
    );
    assert_eq!(
        sent(&m, load(1, 1)),
        json!({ "command": "ams_change_filament", "curr_temp": -1, "tar_temp": -1, "ams_id": 1, "target": 5, "slot_id": 1 })
    );
    // The one external spool is 255 to the printer.
    assert_eq!(
        sent(&m, load(254, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": 225, "tar_temp": 225, "ams_id": 255, "target": 255, "slot_id": 0 })
    );
    assert_eq!(why(&m, load(0, 3)), "The slot is empty.");
    assert_eq!(
        why(&m, unload(0, 0)),
        "This filament is not the one loaded."
    );
    // From the first slot to the second: the middle of each range.
    tray_now(&mut m, "0", 1);
    assert_eq!(why(&m, load(0, 0)), "This filament is loaded already.");
    assert_eq!(
        sent(&m, load(0, 1)),
        json!({ "command": "ams_change_filament", "curr_temp": 215, "tar_temp": 245, "ams_id": 0, "target": 1, "slot_id": 1 })
    );
    assert_eq!(
        sent(&m, unload(0, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": 210, "tar_temp": 210, "ams_id": 0, "target": 255, "slot_id": 255 })
    );
    tray_now(&mut m, "0", 0);
    assert_eq!(
        why(&m, unload(0, 0)),
        "There is no filament at the extruder."
    );
}

#[test]
fn filament_moves_only_when_the_printer_can() {
    let mut m = one();
    for state in ["RUNNING", "PREPARE", "SLICING"] {
        say(&mut m, json!({ "gcode_state": state }));
        let said = "The printer is printing: filament cannot be loaded or unloaded now.";
        assert_eq!(why(&m, load(0, 0)), said);
        assert_eq!(why(&m, load(254, 0)), said);
    }
    // Paused: the external spool alone, and with nothing else loaded.
    say(&mut m, json!({ "gcode_state": "PAUSE" }));
    assert!(why(&m, load(0, 0)).starts_with("A print is paused"));
    assert_eq!(sent(&m, load(254, 0))["target"], 255);
    tray_now(&mut m, "1", 1);
    assert_eq!(
        why(&m, load(254, 0)),
        "Another filament is loaded. Unload it first."
    );
    tray_now(&mut m, "254", 1);
    assert_eq!(sent(&m, unload(254, 0))["ams_id"], 255);
    // Changing filament already.
    say(
        &mut m,
        json!({ "gcode_state": "IDLE", "ams_status": 0x0103 }),
    );
    assert_eq!(why(&m, load(0, 0)), "The AMS is already changing filament.");
}

#[test]
fn what_the_printer_has_not_said_allows_nothing() {
    let m = one();
    let with = |change: &dyn Fn(&mut Machine)| {
        let mut m = m.clone();
        change(&mut m);
        m
    };
    let m1 = with(&|m| m.ams_status = None);
    assert_eq!(
        why(&m1, load(0, 0)),
        "The printer has not said what its AMS is doing."
    );
    let m1 = with(&|m| m.tray_now.clear());
    assert_eq!(
        why(&m1, load(0, 0)),
        "The printer has not said which filament is loaded."
    );
    let m1 = with(&|m| m.print_status.clear());
    let said = "The printer has not said what it is doing yet.";
    assert_eq!(why(&m1, load(0, 0)), said);
    assert_eq!(allowed(&m1, 0, 0).edit.as_deref(), Some(said));
    let m1 = with(&|m| {
        m.tray_now = "0".into();
        m.switch = None;
    });
    assert_eq!(
        why(&m1, unload(0, 0)),
        "The printer has not said whether filament is at the extruder."
    );
    let m1 = with(&|m| m.external = Some(Tray::default()));
    assert!(why(&m1, load(254, 0)).starts_with("Set what this spool is first"));
    assert_eq!(
        why(&m, load(5, 0)),
        "The printer does not report this slot."
    );
}

#[test]
fn unload_beside_the_extruder_is_for_a_filament_no_slot_is_known_for() {
    let mut m = one();
    assert_eq!(withdraw(&m), None, "nothing at the extruder");
    tray_now(&mut m, "255", 1);
    assert_eq!(withdraw(&m), Some(None));
    assert_eq!(
        sent(&m, Order::Withdraw),
        json!({ "command": "ams_change_filament", "curr_temp": 210, "tar_temp": 210, "ams_id": 255, "target": 255, "slot_id": 255 })
    );
    tray_now(&mut m, "0", 1);
    assert_eq!(withdraw(&m), None, "the slot's own \"Unload\"");
    // Without an AMS it always stands there.
    m.ams.clear();
    m.switch = None;
    assert!(
        withdraw(&m)
            .unwrap()
            .unwrap()
            .starts_with("The printer has not said")
    );
    m.switch = Some(true);
    say(&mut m, json!({ "gcode_state": "RUNNING" }));
    assert_eq!(why(&m, Order::Withdraw), crate::device::MOVING);
}

fn pla() -> Filament {
    Filament {
        name: "Generic PLA".into(),
        id: "GFL99".into(),
        setting_id: "GFSL99".into(),
        kind: "PLA".into(),
        range: (190, 240),
        warning: None,
        refused: None,
    }
}

fn holds(unit: i64, slot: i64, filament: Option<(Filament, &str)>) -> Order {
    let filament = filament.map(|(filament, color)| (filament, color.to_owned()));
    Order::Holds {
        unit,
        slot,
        filament,
        profile: None,
    }
}

#[test]
fn what_a_slot_holds_is_said_with_the_reference_s_message() {
    let mut m = one();
    assert_eq!(
        sent(&m, holds(0, 1, Some((pla(), "11AA22FF")))),
        json!({ "command": "ams_filament_setting", "ams_id": 0, "slot_id": 1, "tray_id": 1,
            "tray_info_idx": "GFL99", "setting_id": "GFSL99", "tray_color": "11AA22FF",
            "nozzle_temp_min": 190, "nozzle_temp_max": 240, "tray_type": "PLA" })
    );
    let external = sent(&m, holds(254, 0, Some((pla(), "11AA22FF"))));
    assert_eq!(
        (
            &external["ams_id"],
            &external["slot_id"],
            &external["tray_id"]
        ),
        (&json!(255), &json!(0), &json!(254))
    );
    // "Reset".
    assert_eq!(
        sent(&m, holds(0, 1, None)),
        json!({ "command": "ams_filament_setting", "ams_id": 0, "slot_id": 1, "tray_id": 1,
            "tray_info_idx": "", "setting_id": "", "tray_color": "FFFFFF00",
            "nozzle_temp_min": 0, "nozzle_temp_max": 0, "tray_type": "" })
    );
    // A Bambu spool's own tag; an empty slot.
    assert!(why(&m, holds(0, 2, None)).starts_with("This Bambu spool's colour"));
    assert_eq!(why(&m, holds(0, 3, None)), "The slot is empty.");
    // Ranges are checked here, not in the page.
    for range in [(100, 240), (190, 310), (240, 190), (0, 0)] {
        let filament = Filament { range, ..pla() };
        assert!(why(&m, holds(0, 0, Some((filament, "11AA22FF")))).contains("between 120 and 300"));
    }
    assert!(why(&m, holds(0, 0, Some((pla(), "red")))).starts_with("You need to select"));
    let tpu = Filament {
        refused: Some("TPU is not supported by AMS.".into()),
        ..pla()
    };
    assert_eq!(
        why(&m, holds(0, 0, Some((tpu, "11AA22FF")))),
        "TPU is not supported by AMS."
    );
    // While printing only where the firmware takes it.
    say(&mut m, json!({ "gcode_state": "RUNNING" }));
    assert_eq!(
        why(&m, holds(0, 1, None)),
        "Setting AMS slot information while printing is not supported"
    );
    assert_eq!(
        why(&m, holds(254, 0, None)),
        "Setting Virtual slot information while printing is not supported"
    );
    say(&mut m, json!({ "flag3": 8 }));
    assert_eq!(sent(&m, holds(0, 1, None))["ams_id"], 0);
}

/// Two extruders: an AMS 2 Pro and an AMS HT, a spool for each side.
#[test]
fn two_extruders_go_by_each_extruder_s_own_slot() {
    let mut m = Machine::default();
    let spool = |id: &str| json!({ "id": id, "tray_type": "PLA", "tray_info_idx": "GFL99", "tray_color": "FF0000FF", "nozzle_temp_min": "190", "nozzle_temp_max": "240" });
    say(
        &mut m,
        json!({
            "gcode_state": "IDLE", "cfg": "0", "fun": "0", "aux": "0", "stat": "0",
            "ams": { "ams_exist_bits": "1", "tray_exist_bits": "10001", "tray_now": "0", "ams": [
                { "id": "0", "info": "3", "tray": [spool("0")] },
                { "id": "128", "info": "104", "tray": [{ "id": "0" }] },
            ] },
            "vir_slot": [spool("254"), spool("255")],
            // The right has AMS 1's first, the left the spool holder.
            "device": { "extruder": { "state": 2, "info": [
                { "id": 0, "info": 10, "snow": 0, "stat": 0, "temp": 0, "hnow": 0 },
                { "id": 1, "info": 8, "snow": 0xFE00, "stat": 0, "temp": 0, "hnow": 1 },
            ] } },
        }),
    );
    assert_eq!(why(&m, load(0, 0)), "This filament is loaded already.");
    assert_eq!(sent(&m, unload(0, 0))["ams_id"], 0);
    assert_eq!(
        why(&m, unload(254, 0)),
        "There is no filament at the extruder.",
        "bit 1 of the left one's info"
    );
    // The right spool stays 255, with its own range.
    assert_eq!(
        sent(&m, load(255, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": 215, "tar_temp": 215, "ams_id": 255, "target": 255, "slot_id": 0 })
    );
    // An AMS HT is named by its id, and is there by its own bit, though its
    // tray says nothing.
    assert_eq!(
        sent(&m, load(128, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": 215, "tar_temp": -1, "ams_id": 128, "target": 128, "slot_id": 0 })
    );
    // The left spool is itself in what a slot holds.
    let left = sent(&m, holds(254, 0, Some((pla(), "11AA22FF"))));
    assert_eq!(
        (&left["ams_id"], &left["tray_id"]),
        (&json!(254), &json!(254))
    );
    assert_eq!(sent(&m, holds(255, 0, None))["ams_id"], 255);
    assert_eq!(withdraw(&m), None);
    // One extruder changing is the AMS busy; paused, nothing.
    m.hotends[1].doing = Some(1);
    assert_eq!(
        why(&m, load(255, 0)),
        "The AMS is already changing filament."
    );
    m.hotends[1].doing = Some(0);
    say(&mut m, json!({ "gcode_state": "PAUSE" }));
    assert!(why(&m, load(255, 0)).starts_with("A print is paused"));
}

/// The H3C's rack, from its own report.
#[test]
fn a_rack_s_slots_are_sent_as_bambu_s_hotend_page_does() {
    let mut m = Machine::default();
    let mut sample: Value =
        serde_json::from_str(include_str!("../ultranet/samples/h3c.json")).unwrap();
    sample["gcode_state"] = json!("IDLE");
    say(&mut m, sample);
    assert_eq!(
        sent(&m, load(32, 0)),
        json!({ "command": "ams_change_filament", "curr_temp": -1, "tar_temp": 215, "ams_id": 32, "target": 32, "slot_id": 0, "extruder_id": 0 })
    );
    let back = sent(&m, unload(32, 2));
    assert_eq!(
        (&back["target"], &back["slot_id"], &back["extruder_id"]),
        (&json!(255), &json!(253), &json!(0))
    );
    assert_eq!(sent(&m, unload(255, 0))["slot_id"], 255);
}

#[test]
fn a_spool_with_a_tag_is_given_a_profile_and_nothing_else() {
    let mut m = one();
    let choice = Choice {
        index: 4,
        name: "Mine".into(),
        filament: "GFA00".into(),
    };
    let profile = |unit, slot| Order::Profile {
        unit,
        slot,
        choice: choice.clone(),
    };
    // A printer that keeps no results of its own.
    assert!(why(&m, profile(0, 2)).starts_with("This Bambu spool's colour"));
    say(
        &mut m,
        json!({ "cali_version": 0, "nozzle_diameter": "0.4" }),
    );
    assert_eq!(allowed(&m, 0, 2).edit, None);
    assert_eq!(
        sent(&m, profile(0, 2)),
        json!({ "command": "extrusion_cali_sel", "tray_id": 2, "ams_id": 0, "slot_id": 2,
            "cali_idx": 4, "filament_id": "GFA00", "nozzle_diameter": "0.4" })
    );
    assert!(why(&m, holds(0, 2, None)).starts_with("This Bambu spool's colour"));
    // The external spool, by its own number.
    assert_eq!(
        sent(&m, profile(254, 0)),
        json!({ "command": "extrusion_cali_sel", "tray_id": 254, "ams_id": 255, "slot_id": 0,
            "cali_idx": 4, "filament_id": "GFA00", "nozzle_diameter": "0.4" })
    );
    // What the printer answers is what the slot has from then on.
    let answer =
        json!({ "print": { "command": "extrusion_cali_sel", "tray_id": 2, "cali_idx": 4 } });
    m.read(&answer.to_string());
    assert_eq!(tray(&m, 0, 2).unwrap().cali_idx, Some(4));
    say(&mut m, json!({ "gcode_state": "RUNNING" }));
    assert!(why(&m, profile(0, 2)).contains("while printing is not supported"));
}

#[test]
fn a_flow_dynamics_result_is_kept_for_the_slots_nozzle() {
    use super::bambu_pa::New;
    let mut m = one();
    let keep = |name: &str, k: f64| Order::Keep {
        unit: 0,
        slot: 1,
        new: New {
            name: name.into(),
            k,
            filament: "GFG99".into(),
            setting_id: "GFSG99".into(),
        },
    };
    // A printer that keeps none.
    assert_eq!(
        why(&m, keep("Mine", 0.03)),
        "The printer keeps no flow dynamics results."
    );
    say(
        &mut m,
        json!({ "cali_version": 0, "nozzle_diameter": "0.4" }),
    );
    assert_eq!(
        sent(&m, keep("Mine", 0.03)),
        json!({ "command": "extrusion_cali_set", "nozzle_diameter": "0.4", "filaments": [{
            "tray_id": -1, "ams_id": 0, "slot_id": 0, "extruder_id": 0,
            "nozzle_id": "HS00-0.4", "nozzle_diameter": "0.4",
            "filament_id": "GFG99", "setting_id": "GFSG99", "name": "Mine",
            "k_value": "0.030000", "n_coef": "0.0" }] })
    );
    // What the reference checks of it.
    assert_eq!(why(&m, keep("  ", 0.03)), "The name cannot be empty.");
    assert_eq!(
        why(&m, keep(&"x".repeat(41), 0.03)),
        "The name cannot exceed 40 characters."
    );
    assert_eq!(
        why(&m, keep("Mine", 1.01)),
        "Please input a valid value (K in 0.0~1.0)"
    );
    // One of that name and filament is written over, which the question says.
    let results: Vec<Value> = (0..16)
        .map(|at| {
            json!({ "cali_idx": at, "name": format!("Own {at}"), "filament_id": "GFG99",
            "k_value": "0.02", "n_coef": "1.4" })
        })
        .collect();
    let answer = json!({ "print": { "command": "extrusion_cali_get", "result": "success",
        "nozzle_diameter": "0.4", "filaments": results } });
    m.read(&answer.to_string());
    let lines = |name: &str| order(&m, &keep(name, 0.03), "P1S").unwrap().0.lines;
    assert!(lines("Own 3")[1].contains("with the same name: Own 3."));
    assert!(lines("Mine")[1].starts_with("The printer has 16 results"));
    say(&mut m, json!({ "gcode_state": "RUNNING" }));
    assert!(why(&m, keep("Mine", 0.03)).contains("while printing"));
}
