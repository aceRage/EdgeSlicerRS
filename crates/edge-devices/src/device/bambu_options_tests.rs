//! "AMS Settings" against a printer made of reports: the exact messages,
//! and what each report leaves out.

use super::*;

fn printer(more: Value) -> Machine {
    let mut m = Machine::default();
    let mut print = json!({
        "command": "push_status", "gcode_state": "IDLE",
        "ams": { "ams_exist_bits": "1", "tray_exist_bits": "1", "ams": [
            { "id": "0", "info": "1001", "tray": [{ "id": "0", "tray_type": "PLA", "tray_color": "FF0000FF" }] },
        ] },
    });
    for (key, value) in more.as_object().unwrap() {
        if key == "flags" {
            for (key, value) in value.as_object().unwrap() {
                print["ams"][key] = value.clone();
            }
        } else {
            print[key] = value.clone();
        }
    }
    assert!(m.read(&json!({ "print": print }).to_string()));
    m
}

fn set(key: &str, on: bool) -> Set {
    Set {
        key: key.into(),
        on,
        unit: Some(0),
        level: None,
    }
}

fn sent(m: &Machine, set: &Set) -> Value {
    let mut message = order(m, set, "P1S").unwrap().1["print"].take();
    assert!(message["sequence_id"].is_string());
    message.as_object_mut().unwrap().remove("sequence_id");
    message
}

fn why(m: &Machine, set: &Set) -> String {
    order(m, set, "P1S").expect_err("should be refused")
}

fn keys(panel: &Value) -> Vec<&str> {
    (panel["switches"].as_array().into_iter().flatten())
        .filter_map(|one| one["key"].as_str())
        .collect()
}

#[test]
fn ams_settings_go_out_with_the_reference_s_message() {
    // home_flag: 7 the remaining capacity, 10 the backup.
    let m = printer(json!({
        "home_flag": 1 << 10, "support_update_remain": true, "support_filament_backup": true,
        "flags": { "insert_flag": true, "power_on_flag": false },
    }));
    assert_eq!(keys(&ams(&m)), ["insert", "start", "remain", "backup"]);
    let message = |start: bool, insert: bool, remain: bool| {
        json!({
            "command": "ams_user_setting", "ams_id": 0, "startup_read_option": start,
            "tray_read_option": insert, "calibrate_remain_flag": remain,
        })
    };
    assert_eq!(
        sent(&m, &set("insert", false)),
        message(false, false, false)
    );
    assert_eq!(sent(&m, &set("start", true)), message(true, true, false));
    assert_eq!(sent(&m, &set("remain", true)), message(false, true, true));
    assert_eq!(
        sent(&m, &set("backup", false)),
        json!({ "command": "print_option", "auto_switch_filament": false })
    );
    let (confirm, _) = order(&m, &set("backup", false), "P1S").unwrap();
    assert_eq!(confirm.lines, ["Turn off \"AMS filament backup\" on P1S?"]);
}

#[test]
fn a_switch_the_printer_does_not_tell_or_have_is_not_turned() {
    // Not offered by its reports.
    let m = printer(json!({ "flags": { "insert_flag": true, "power_on_flag": true } }));
    assert_eq!(keys(&ams(&m)), ["insert", "start"]);
    assert_eq!(why(&m, &set("backup", true)), crate::device::NOT_HERE);
    // Offered, its state not told; and one not told holds the message back,
    // which names all three.
    let m = printer(json!({
        "support_filament_backup": true, "support_update_remain": true,
        "flags": { "insert_flag": true, "power_on_flag": true },
    }));
    assert_eq!(ams(&m)["switches"][3]["why"], UNSAID);
    assert_eq!(why(&m, &set("backup", true)), UNSAID);
    assert_eq!(why(&m, &set("insert", false)), UNSAID);
    // An AMS it does not have.
    let m = printer(json!({ "flags": { "insert_flag": true, "power_on_flag": true } }));
    let other = Set {
        unit: Some(3),
        ..set("start", false)
    };
    assert_eq!(why(&m, &other), "The printer does not report this AMS.");
    assert_eq!(ams(&Machine::default()), Value::Null);
}

#[test]
fn the_newer_reports_say_the_switches_in_cfg() {
    let m = printer(json!({
        "cfg": format!("{:X}", 1 | 1 << 19), "fun": "0", "aux": "0", "stat": "0",
        "support_filament_backup": true,
        // Not read beside them.
        "home_flag": 1 << 7,
    }));
    let panel = ams(&m);
    let on: Vec<&Value> = (panel["switches"].as_array().unwrap().iter())
        .map(|one| &one["on"])
        .collect();
    assert_eq!(on, [&json!(true), &json!(false), &json!(true)]);
}

#[test]
fn an_ams_lite_that_reads_every_new_spool_has_no_switch_for_it() {
    let mut m = printer(json!({ "flags": { "insert_flag": false, "power_on_flag": false } }));
    m.modules = vec![(
        "ams_f1/0".into(),
        "00.00.07.89".into(),
        "".into(),
        "".into(),
    )];
    assert_eq!(keys(&ams(&m)), ["start"]);
    assert_eq!(sent(&m, &set("start", true))["tray_read_option"], true);
}

#[test]
fn print_options_go_out_with_the_reference_s_message() {
    let m = printer(json!({
        // Step loss, sound (on, has), tangle (has).
        "home_flag": 1 << 4 | 1 << 17 | 1 << 18 | 1 << 19,
        "support_ai_monitoring": true, "support_first_layer_inspect": true,
        "support_auto_recovery_step_loss": true,
        "xcam": { "printing_monitor": true, "halt_print_sensitivity": "medium",
            "first_layer_inspector": false, "buildplate_marker_detector": true },
    }));
    assert_eq!(
        keys(&print(&m)),
        ["ai", "plate", "first_layer", "recovery", "sound", "tangle"]
    );
    let camera = |set: &Set| {
        let mut message = order(&m, set, "X1E").unwrap().1["xcam"].take();
        message.as_object_mut().unwrap().remove("sequence_id");
        message
    };
    let module = |name: &str, on: bool| {
        json!({
            "command": "xcam_control_set", "module_name": name, "control": on,
            "enable": on, "print_halt": true,
        })
    };
    let mut monitor = module("printing_monitor", false);
    monitor["halt_print_sensitivity"] = json!("medium");
    assert_eq!(camera(&set("ai", false)), monitor);
    let mut monitor = module("printing_monitor", true);
    monitor["halt_print_sensitivity"] = json!("high");
    let high = Set {
        level: Some("high".into()),
        ..set("ai", true)
    };
    assert_eq!(camera(&high), monitor);
    let (confirm, _) = order(&m, &high, "X1E").unwrap();
    assert_eq!(
        confirm.lines,
        [
            "Change how X1E watches a print?",
            "Sensitivity of pausing is: High."
        ]
    );
    assert_eq!(
        camera(&set("plate", false)),
        module("buildplate_marker_detector", false)
    );
    assert_eq!(
        camera(&set("first_layer", true)),
        module("first_layer_inspector", true)
    );
    for (key, on, message) in [
        (
            "recovery",
            true,
            json!({ "option": 1, "auto_recovery": true }),
        ),
        (
            "recovery",
            false,
            json!({ "option": 0, "auto_recovery": false }),
        ),
        ("sound", false, json!({ "sound_enable": false })),
        ("tangle", true, json!({ "filament_tangle_detect": true })),
    ] {
        let mut message = message;
        message["command"] = json!("print_option");
        assert_eq!(sent(&m, &set(key, on)), message);
    }
}

#[test]
fn a_print_option_the_printer_does_not_tell_or_have_is_not_turned() {
    assert_eq!(print(&printer(json!({}))), Value::Null);
    let m = printer(
        json!({ "support_ai_monitoring": true, "support_build_plate_marker_detect": true }),
    );
    assert_eq!(keys(&print(&m)), ["ai", "plate"]);
    assert_eq!(why(&m, &set("ai", true)), UNSAID);
    assert_eq!(why(&m, &set("plate", true)), UNSAID);
    assert_eq!(why(&m, &set("sound", true)), crate::device::NOT_HERE);
    // It watches, but never pauses: none of the three is meant.
    let m = printer(json!({
        "support_ai_monitoring": true,
        "xcam": { "printing_monitor": true, "halt_print_sensitivity": "never_halt" },
    }));
    assert_eq!(
        why(&m, &set("ai", false)),
        "Pick how easily it pauses a print first."
    );
}

#[test]
fn the_newer_reports_say_the_print_options_in_cfg() {
    let m = printer(json!({
        "cfg": format!("{:X}", 1 << 13 | 3 << 14 | 1 << 16 | 1 << 24),
        "fun": format!("{:X}", 1 << 8 | 1 << 9), "aux": "0", "stat": "0",
        "support_ai_monitoring": true, "support_first_layer_inspect": true,
        "support_auto_recovery_step_loss": true,
        // Not read beside them.
        "home_flag": 1 << 4,
    }));
    let panel = print(&m);
    let on: Vec<(&str, bool)> = (panel["switches"].as_array().unwrap().iter())
        .map(|one| (one["key"].as_str().unwrap(), one["on"] == true))
        .collect();
    assert_eq!(
        on,
        [
            ("ai", true),
            ("first_layer", true),
            ("recovery", false),
            ("sound", false),
            ("tangle", true)
        ]
    );
    assert_eq!(panel["switches"][0]["level"], "high");
}
