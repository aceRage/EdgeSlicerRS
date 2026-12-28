//! The reference's own expectations of an H3C's report and its slots
//! (tests/slic3rutils/bambu_ams_report_tests.cpp), run on this app's
//! reading and mapping.

use serde_json::{Value, json};

use super::{
    machine::Machine,
    mapping::{self, Filament, Mapped},
    samples,
};

fn read(print: Value) -> Machine {
    let mut machine = Machine::default();
    let mut print = print;
    print["command"] = json!("push_status");
    assert!(machine.read(&json!({ "print": print }).to_string()));
    machine
}

fn pla(id: usize, colour: &str) -> Filament {
    Filament {
        id,
        color: colour.into(),
        kind: "PLA".into(),
        filament_id: "GFA00".into(),
        ..Filament::default()
    }
}

fn bound(machine: &Machine) -> Vec<(i64, i64)> {
    let slots = machine.bound_slots();
    slots
        .into_iter()
        .map(|(ams, slot, _)| (ams, slot))
        .collect()
}

/// Its numbers and strings, as l.456 and l.507 give them.
fn sent(machine: &Machine, job: &[Filament]) -> (Vec<Mapped>, String, String, String) {
    let (code, mut result) = mapping::auto_map(machine, job);
    assert_eq!(code, 0);
    assert!(mapping::is_valid(machine, &mut result, true), "{result:?}");
    let (v0, v1, info, valid) = mapping::compose(&result, job, job.len(), &[]).unwrap();
    assert!(valid);
    (result, v0, v1, info)
}

#[test]
fn an_ams_3h_is_read_with_its_nine_slots() {
    let machine = read(samples::h3c());
    assert!(machine.is_rack() && machine.has_ams());
    assert_eq!(machine.ams.len(), 1);
    let ams = &machine.ams[0];
    assert_eq!((ams.id.as_str(), ams.kind, ams.exists), ("32", 6, true));
    assert_eq!(ams.trays.len(), 9);
    for (at, tray) in ams.trays.iter().enumerate() {
        assert_eq!(tray.exists, at < 4, "slot {at}: bits f0000000 from 28");
    }
    assert_eq!(machine.holders.len(), 9);
    assert_eq!(machine.extruders, Some(1));
    // The last nozzle but one is the TPU285 one ("HT01").
    let thick: Vec<i64> = machine
        .nozzles
        .iter()
        .filter(|n| n.thick())
        .filter_map(|n| n.addr)
        .collect();
    assert_eq!(thick, [7]);
    assert!(machine.nozzles.iter().all(|n| n.steel == "hardened_steel"));
}

/// l.417.
#[test]
fn each_rack_nozzle_is_fed_from_its_slot_or_its_holder() {
    let mut machine = read(samples::h3c());
    let holders = [253, 252, 251, 250, 249, 248, 247];
    let mut want = vec![(32, 0), (32, 1)];
    want.extend(holders.map(|id| (id, 0)));
    assert_eq!(bound(&machine), want);
    // Without a `snow`: its own slot, a TPU285 nozzle its holder.
    for nozzle in &mut machine.nozzles {
        nozzle.snow = None;
    }
    let own: Vec<(i64, i64)> = (0..9)
        .map(|n| if n == 7 { (248, 0) } else { (32, n) })
        .collect();
    assert_eq!(bound(&machine), own);
    // The numbers, there and back, and what they are called.
    assert_eq!(machine.number("32", "0"), 28);
    assert_eq!(machine.number("32", "8"), 36);
    assert_eq!(machine.number("253", "0"), 253);
    assert_eq!(machine.slot(29), ("32".into(), "1".into()));
    assert_eq!(machine.slot(250), ("250".into(), "0".into()));
    assert_eq!(machine.tray_name(29), "2");
    assert_eq!(machine.tray_name(253), "3-Ext");
    assert_eq!(machine.tray_name(-1), "-");
}

/// l.456.
#[test]
fn two_colours_on_slots_1_and_2_go_out_as_28_and_29() {
    let machine = read(samples::h3c());
    let job = [pla(0, "#000000FF"), pla(1, "#DE4343FF")];
    let (result, v0, v1, info) = sent(&machine, &job);
    assert_eq!(v0, "[28,29]");
    assert_eq!(
        v1,
        r#"[{"ams_id":32,"slot_id":0},{"ams_id":32,"slot_id":1}]"#
    );
    assert!(info.contains(r#""ams":28"#) && info.contains(r#""ams":29"#));
    assert!(!info.contains("nozzleId"));
    // Never an AMS HT's numbers.
    let mut stale = result;
    stale[0].tray_id = 128;
    stale[1].tray_id = 129;
    assert!(mapping::is_valid(&machine, &mut stale, true));
    assert_eq!((stale[0].tray_id, stale[1].tray_id), (28, 29));
    // Slot 3 holds a spool, but its nozzle is on its holder.
    let mut unfed = vec![mapping::picked(&machine, 0, 30)];
    assert_eq!(unfed[0].tray_id, 30);
    assert!(!mapping::is_valid(&machine, &mut unfed, true));
    assert_eq!(unfed[0].tray_id, -1);
    assert_eq!(
        machine.offered(),
        [28, 29, 247, 248, 249, 250, 251, 252, 253]
    );
}

/// l.507.
#[test]
fn a_holder_goes_out_by_its_own_number() {
    let mut report = samples::h3c();
    let holders = report["vir_slot"].as_array_mut().unwrap();
    let third = holders.iter_mut().find(|s| s["id"] == "253").unwrap();
    third["tray_type"] = json!("PLA");
    third["tray_info_idx"] = json!("GFA00");
    third["tray_color"] = json!("00AE42FF");
    let machine = read(report);
    let job = [pla(0, "#000000FF"), pla(1, "#00AE42FF")];
    let (_, v0, v1, _) = sent(&machine, &job);
    assert_eq!(v0, "[28,253]");
    assert_eq!(
        v1,
        r#"[{"ams_id":32,"slot_id":0},{"ams_id":253,"slot_id":0}]"#
    );
}

/// AmsTypes.hpp: an AMS 3P's slots are 37 and on, in both lists of bits
/// and in a send.
#[test]
fn an_ams_3p_is_numbered_from_37() {
    let machine = read(samples::p3c());
    let exist: Vec<bool> = machine.ams[0].trays.iter().map(|t| t.exists).collect();
    assert_eq!(exist, [true, true, true, true, false, false, false]);
    assert!(machine.ams[0].exists);
    let job = [pla(0, "#000000FF"), pla(1, "#DE4343FF")];
    let (_, v0, v1, _) = sent(&machine, &job);
    assert_eq!(v0, "[37,38]");
    assert_eq!(
        v1,
        r#"[{"ams_id":32,"slot_id":0},{"ams_id":32,"slot_id":1}]"#
    );
    assert_eq!(machine.tray_name(37), "1");
    assert_eq!(machine.offered(), [37, 38, 249, 250, 251, 252, 253]);
}

/// A printer without a rack keeps `ams_id * 4 + slot` (l.556).
#[test]
fn a_printer_without_a_rack_numbers_its_slots_as_before() {
    let machine = read(samples::h2d());
    assert!(!machine.is_rack() && machine.bound_slots().is_empty());
    assert_eq!(machine.extruders, Some(2));
    assert_eq!(machine.number("1", "2"), 6);
    assert_eq!(machine.slot(29), ("7".into(), "1".into()));
    assert_eq!(machine.tray_name(6), "B3");
}
