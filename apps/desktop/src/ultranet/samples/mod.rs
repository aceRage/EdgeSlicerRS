//! Reports of printers with a nozzle rack or two nozzles, the made-up
//! copies the reference keeps to try them without one (PretendPrinter.cpp).

use serde_json::{Value, json};

pub fn h3c() -> Value {
    serde_json::from_str(include_str!("h3c.json")).unwrap()
}

pub fn h2d() -> Value {
    serde_json::from_str(include_str!("h2d.json")).unwrap()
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
