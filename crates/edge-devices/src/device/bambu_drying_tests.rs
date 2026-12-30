//! "AMS Dryness Control" against a printer made of reports: the exact
//! messages (AmsDrying.cpp `build_start`, `build_stop`) and every bound.

use super::*;

/// An AMS 2 Pro with PETG, idle, and an AMS HT with PA.
fn printer() -> Machine {
    let mut m = Machine::default();
    say(
        &mut m,
        json!({
            "gcode_state": "IDLE", "ams_status": 0, "fun2": "20",
            "ams": { "ams_exist_bits": "1", "tray_exist_bits": "10003", "tray_now": "255", "ams": [
                { "id": "0", "info": "1003", "humidity": "4", "humidity_raw": "24", "temp": "25.4", "dry_time": 0, "dry_sf_reason": [], "tray": [
                    { "id": "0", "tray_type": "PETG", "tray_info_idx": "GFG99", "tray_color": "FF0000FF" },
                    { "id": "1", "tray_type": "ABS", "tray_info_idx": "GFB99", "tray_color": "FF0000FF" },
                ] },
                { "id": "128", "info": "1004", "humidity": "5", "dry_time": 0, "dry_sf_reason": [], "tray": [
                    { "id": "0", "tray_type": "PA-CF", "tray_info_idx": "GFN98", "tray_color": "000000FF" },
                ] },
            ] },
        }),
    );
    m
}

fn say(m: &mut Machine, mut print: Value) {
    print["command"] = json!("push_status");
    assert!(m.read(&json!({ "print": print }).to_string()));
}

fn unit(m: &mut Machine, id: &str, more: Value) {
    let mut unit = json!({ "id": id });
    for (key, value) in more.as_object().unwrap() {
        unit[key] = value.clone();
    }
    // A report names every unit it still has.
    let mut others: Vec<Value> = (m.ams.iter())
        .filter(|ams| ams.id != id)
        .map(|ams| {
            json!({ "id": ams.id, "info": format!("{:x}", 0x1000 + (ams.dry.status.unwrap_or(0) << 4) + ams.kind) })
        })
        .collect();
    others.push(unit);
    say(m, json!({ "ams": { "ams": others } }));
}

fn start(unit: i64, kind: &str, degrees: i64, hours: i64) -> Dry {
    Dry {
        unit,
        start: Some(Start {
            kind: kind.into(),
            degrees,
            hours,
            rotate: true,
        }),
    }
}

fn sent(m: &Machine, dry: &Dry) -> Value {
    let mut message = order(m, dry, "P2S").unwrap().1["print"].take();
    assert!(message["sequence_id"].is_string());
    message.as_object_mut().unwrap().remove("sequence_id");
    message
}

fn why(m: &Machine, dry: &Dry) -> String {
    order(m, dry, "P2S").expect_err("should be refused")
}

#[test]
fn drying_starts_and_stops_with_the_reference_s_message() {
    let mut m = printer();
    assert_eq!(
        sent(&m, &start(0, "PETG", 65, 12)),
        json!({
            "command": "ams_filament_drying", "ams_id": 0, "mode": 1, "filament": "PETG",
            "temp": 65, "duration": 12, "humidity": 0, "rotate_tray": true,
            "cooling_temp": 60, "close_power_conflict": false,
        })
    );
    assert_eq!(sent(&m, &start(128, "PA-CF", 85, 24))["cooling_temp"], 150);
    let stop = Dry {
        unit: 128,
        start: None,
    };
    assert_eq!(why(&m, &stop), "This AMS is not drying.");
    unit(
        &mut m,
        "128",
        json!({ "info": "841024", "dry_time": 615, "dry_setting": { "dry_filament": "PA-CF", "dry_temperature": 85, "dry_duration": 12 } }),
    );
    assert_eq!(
        sent(&m, &stop),
        json!({
            "command": "ams_filament_drying", "ams_id": 128, "mode": 0, "filament": "",
            "temp": 0, "duration": 0, "humidity": 0, "rotate_tray": false,
            "cooling_temp": 0, "close_power_conflict": false,
        })
    );
    assert_eq!(
        why(&m, &start(128, "PA-CF", 85, 12)),
        "This AMS is drying already."
    );
    let shown = units(&m)[1].clone();
    assert_eq!(
        (&shown["drying"], &shown["said"], &shown["left"]),
        (&json!(true), &json!("Drying-Dehumidifying"), &json!(615))
    );
    assert_eq!(
        shown["heater"]["set"],
        json!({ "filament": "PA-CF", "degrees": 85, "hours": 12 })
    );
}

#[test]
fn every_bound_is_checked_here() {
    let m = printer();
    for (dry, said) in [
        (
            start(0, "PC", 66, 12),
            "The maximum drying temperature of this AMS is 65 °C.",
        ),
        (
            start(128, "PC", 86, 12),
            "The maximum drying temperature of this AMS is 85 °C.",
        ),
        (
            start(0, "PLA", 44, 12),
            "The minimum drying temperature of this AMS is 45 °C.",
        ),
        (
            start(0, "PLA", 46, 12),
            "The temperature shall not exceed the filament's heat distortion temperature (45 °C).",
        ),
        (
            start(0, "PLA", 45, 0),
            "Minimum time value cannot be less than 1.",
        ),
        (
            start(0, "PLA", 45, 25),
            "Maximum time value cannot be greater than 24.",
        ),
        (start(0, "WOOD", 45, 12), "Pick the filament to dry."),
        (start(1, "PLA", 45, 12), "This AMS has no heater."),
    ] {
        assert_eq!(why(&m, &dry), said);
    }
    // A warning, no refusal.
    let (confirm, _) = order(&m, &start(0, "ABS", 65, 12), "P2S").unwrap();
    assert_eq!(
        confirm.lines[0],
        "This filament may not be completely dried."
    );
}

#[test]
fn a_unit_the_print_draws_from_dries_no_hotter_than_its_filaments_take() {
    let mut m = printer();
    say(
        &mut m,
        json!({ "gcode_state": "RUNNING", "ams": { "tray_now": "0" } }),
    );
    // PETG softens at 60, dries at 55 while printing.
    assert_eq!(units(&m)[0]["heater"]["bound"], 55);
    assert!(why(&m, &start(0, "PETG", 56, 12)).ends_with("(55 °C)"));
    assert_eq!(sent(&m, &start(0, "PETG", 55, 12))["temp"], 55);
    // The other unit is free of it.
    assert_eq!(units(&m)[1]["heater"]["bound"], Value::Null);
    assert_eq!(sent(&m, &start(128, "PA-CF", 85, 12))["temp"], 85);
    // Which one feeds it is not known: both are bound.
    m.tray_now.clear();
    assert_eq!(units(&m)[0]["heater"]["bound"], 55);
}

#[test]
fn what_the_printer_has_not_told_starts_nothing() {
    let pla = start(0, "PLA", 45, 12);
    let mut m = printer();
    m.remote_dry = false;
    assert_eq!(
        why(&m, &pla),
        "This printer's firmware does not start drying from here."
    );
    let mut m = printer();
    m.ams[0].dry.status = None;
    assert_eq!(
        why(&m, &pla),
        "The printer has not said whether this AMS is drying."
    );
    let mut m = printer();
    m.ams[0].dry.reasons = None;
    assert_eq!(
        why(&m, &pla),
        "The printer has not said whether this AMS can dry now."
    );
    let mut m = printer();
    m.print_status.clear();
    assert_eq!(
        why(&m, &pla),
        "The printer has not said what it is doing yet."
    );
    // Its own reasons, in the reference's words.
    let mut m = printer();
    unit(
        &mut m,
        "0",
        json!({ "info": "1003", "dry_sf_reason": [8, 6] }),
    );
    let said = why(&m, &pla);
    assert!(
        said.starts_with("Insufficient power: Please plug in"),
        "{said}"
    );
    assert_eq!(said.lines().count(), 2);
    // Alone, "drying in progress" says nothing `status` does not.
    unit(&mut m, "0", json!({ "info": "1003", "dry_sf_reason": [6] }));
    assert_eq!(sent(&m, &pla)["mode"], 1);
}

#[test]
fn the_air_of_every_unit_is_shown() {
    let m = printer();
    let all = units(&m);
    assert_eq!(
        (&all[0]["name"], &all[0]["percent"], &all[0]["temp"]),
        (&json!("AMS 2 Pro A"), &json!(24), &json!(25.4))
    );
    assert_eq!(
        (&all[1]["humidity"], &all[1]["percent"]),
        (&json!(5), &Value::Null)
    );
    assert_eq!(all[0]["heater"]["first"], "PETG");
    // An AMS 3H says it of its zones: the dampest one's; it has no drying
    // told from here.
    let mut m = Machine::default();
    say(
        &mut m,
        serde_json::from_str(include_str!("../ultranet/samples/h3c.json")).unwrap(),
    );
    let all = units(&m);
    assert_eq!(
        (&all[0]["percent"], &all[0]["temp"], &all[0]["heater"]),
        (&json!(50), &json!(25.7), &Value::Null)
    );
}
