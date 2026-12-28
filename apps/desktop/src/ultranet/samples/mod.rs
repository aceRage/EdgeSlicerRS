//! Reports of printers with a nozzle rack or two nozzles, the made-up
//! copies the reference keeps to try them without one (PretendPrinter.cpp).

use serde_json::{Value, json};

pub fn h3c() -> Value {
    serde_json::from_str(include_str!("h3c.json")).unwrap()
}

pub fn h2d() -> Value {
    serde_json::from_str(include_str!("h2d.json")).unwrap()
}

/// An H2C's, made from the H2D's: `fun` bit 60 and six Standard 0.4 mm
/// nozzles in the rack, which tell no temperature
/// (bambu_rack_temps_tests.cpp).
pub fn h2c() -> Value {
    let mut report = h2d();
    report["fun"] = json!("1000000000000000");
    let nozzle = &mut report["device"]["nozzle"];
    nozzle["exist"] = json!(0x3F0003);
    let list = nozzle["info"].as_array_mut().unwrap();
    for place in 0..6 {
        list.push(
            json!({ "id": 16 + place, "type": "HS01", "diameter": 0.4, "stat": 0, "wear": 0 }),
        );
    }
    report
}

/// A P3C's, made from the H3C's: the AMS 3P (kind 7, seven slots, bits 37
/// and on) and seven spool holders, 249 to 255.
pub fn p3c() -> Value {
    let mut report = h3c();
    report["ams"]["ams_exist_bits"] = json!("4000");
    report["ams"]["tray_exist_bits"] = json!("1e000000000");
    let unit = &mut report["ams"]["ams"][0];
    unit["info"] = json!("7");
    unit["tray"].as_array_mut().unwrap().truncate(7);
    let holders = report["vir_slot"].as_array_mut().unwrap();
    holders.retain(|slot| slot["id"].as_str().unwrap() >= "249");
    let nozzles = &mut report["device"]["nozzle"]["info"];
    nozzles.as_array_mut().unwrap().truncate(7);
    report
}
