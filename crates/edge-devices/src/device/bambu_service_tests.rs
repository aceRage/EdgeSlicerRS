//! "Calibration" and "Printer Parts" against a printer made of reports.

use super::*;

fn printer(more: Value) -> Machine {
    let mut m = Machine::default();
    say(&mut m, json!({ "gcode_state": "IDLE" }));
    say(&mut m, more);
    m.versions = true;
    m
}

fn say(m: &mut Machine, mut print: Value) {
    print["command"] = json!("push_status");
    assert!(m.read(&json!({ "print": print }).to_string()));
}

fn all() -> Value {
    json!({
        "support_ai_monitoring": true, "support_lidar_calibration": true,
        "support_auto_leveling": true, "support_motor_noise_cali": true,
    })
}

fn go(m: &Machine, steps: &[&str]) -> Result<Value, String> {
    let steps: Vec<String> = steps.iter().map(|step| (*step).to_owned()).collect();
    let mut message = calibrate(m, &steps, "X1E")?.1["print"].take();
    message.as_object_mut().unwrap().remove("sequence_id");
    Ok(message)
}

#[test]
fn the_steps_picked_go_out_as_the_reference_s_bits() {
    let m = printer(all());
    for (steps, option) in [
        (&["lidar"][..], 1),
        (&["leveling"], 2),
        (&["vibration"], 4),
        (&["noise"], 8),
        (&["vibration", "leveling", "lidar", "noise"], 15),
    ] {
        assert_eq!(
            go(&m, steps).unwrap(),
            json!({ "command": "calibration", "option": option })
        );
    }
    // An X1 with firmware from before the command.
    let mut old = printer(all());
    old.modules = vec![("rv1126".into(), "00.00.15.78".into(), "".into(), "".into())];
    assert_eq!(
        go(&old, &["vibration"]).unwrap(),
        json!({ "command": "gcode_file", "param": "/usr/etc/print/auto_cali_for_user.gcode" })
    );
    old.modules[0].1 = "00.00.15.79".into();
    assert_eq!(go(&old, &["vibration"]).unwrap()["option"], 4);
}

#[test]
fn no_calibration_starts_on_a_printer_at_work_or_unknown() {
    let refused = |m: &Machine, steps: &[&str]| go(m, steps).expect_err("should be refused");
    let m = printer(json!({}));
    assert_eq!(refused(&m, &[]), "No step selected");
    assert_eq!(refused(&m, &["dance"]), "No step selected");
    // Not reported, not there; vibration always.
    for step in ["lidar", "leveling", "noise"] {
        assert_eq!(refused(&m, &[step]), crate::device::NOT_HERE);
    }
    assert_eq!(calibration(&m)["steps"].as_array().unwrap().len(), 1);
    for state in ["RUNNING", "PAUSE", "PREPARE", "SLICING"] {
        let m = printer(json!({ "gcode_state": state }));
        assert_eq!(
            refused(&m, &["vibration"]),
            "The printer is printing: it cannot be calibrated now."
        );
    }
    let mut m = printer(json!({}));
    m.versions = false;
    assert_eq!(
        refused(&m, &["vibration"]),
        "The printer has not said its firmware version yet."
    );
    m.print_status.clear();
    assert_eq!(
        refused(&m, &["vibration"]),
        "The printer has not said what it is doing yet."
    );
}

#[test]
fn a_calibration_is_followed_to_its_end() {
    let mut m = printer(json!({
        "gcode_state": "RUNNING", "gcode_file": "/usr/etc/print/auto_cali_for_user_param.gcode",
        "stg": [13, 1, 3], "stg_cur": 1, "mc_print_stage": "2",
    }));
    let shown = calibration(&m);
    assert_eq!(
        (&shown["running"], &shown["why"]),
        (&json!(true), &json!("The printer is calibrating already."))
    );
    assert_eq!(
        shown["flow"],
        json!([
            { "name": "Homing toolhead", "now": false },
            { "name": "Auto bed leveling", "now": true },
            { "name": "Sweeping XY mech mode", "now": false },
        ])
    );
    say(
        &mut m,
        json!({ "gcode_state": "FINISH", "stg_cur": 0, "mc_print_stage": "1" }),
    );
    let shown = calibration(&m);
    assert_eq!(
        (&shown["running"], &shown["done"], &shown["why"]),
        (&json!(false), &json!(true), &Value::Null)
    );
    // The next print is no calibration.
    say(
        &mut m,
        json!({ "gcode_state": "RUNNING", "gcode_file": "cube.gcode", "stg_cur": 2, "mc_print_stage": "2" }),
    );
    let shown = calibration(&m);
    assert_eq!(
        (&shown["running"], &shown["done"], &shown["flow"]),
        (&json!(false), &json!(false), &json!([]))
    );
}

#[test]
fn a_nozzle_is_told_with_the_reference_s_message() {
    let m = printer(json!({ "nozzle_type": "hardened_steel", "nozzle_diameter": "0.4" }));
    let shown = parts(&m);
    assert_eq!(
        (&shown["steel"], &shown["size"], &shown["why"]),
        (&json!("hardened_steel"), &json!(0.4), &Value::Null)
    );
    let nozzle = |steel: &str, size: f64| Nozzle {
        steel: steel.into(),
        size,
    };
    let mut message =
        (set_nozzle(&m, &nozzle("stainless_steel", 0.2), "P1S").unwrap()).1["system"].take();
    message.as_object_mut().unwrap().remove("sequence_id");
    assert_eq!(
        message,
        json!({
            "command": "set_accessories", "accessory_type": "nozzle",
            "nozzle_type": "stainless_steel", "nozzle_diameter": 0.2,
        })
    );
    for (steel, size) in [
        ("stainless_steel", 0.6),
        ("hardened_steel", 0.2),
        ("brass", 0.4),
    ] {
        let said = set_nozzle(&m, &nozzle(steel, size), "P1S").expect_err("not a nozzle of it");
        assert_eq!(said, "There is no such nozzle for this printer.");
    }
    // A rack: the message names no nozzle.
    let mut rack = Machine::default();
    say(
        &mut rack,
        serde_json::from_str(include_str!("../ultranet/samples/h3c.json")).unwrap(),
    );
    assert!(parts(&rack)["why"].is_string());
    set_nozzle(&rack, &nozzle("hardened_steel", 0.4), "H3C").expect_err("which one is not said");
}
