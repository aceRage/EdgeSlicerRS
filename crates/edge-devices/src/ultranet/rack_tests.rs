//! The reference's own expectations of an H3C's report and its slots
//! (tests/slic3rutils/bambu_ams_report_tests.cpp), run on this app's
//! reading and mapping.

use serde_json::{Value, json};

use super::{
    machine::Machine,
    mapping::{self, Filament, Mapped, Sides},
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

/// `physical_extruder_map` of every Bambu Lab printer with two extruders.
const H2_MAP: [i64; 2] = [1, 0];

fn sides(map: &[i64]) -> Sides {
    let used: Vec<usize> = (0..map.len()).collect();
    Sides::new(map.to_vec(), &H2_MAP, &used).unwrap()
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
    let (v0, v1, info, valid) = mapping::compose(&result, job, job.len(), &[], None).unwrap();
    assert!(valid);
    (result, v0, v1, info)
}

/// Extruder 0xE is an AMS not set up yet, but of a rack's it is the one
/// extruder (DeviceManager.cpp l.3762).
#[test]
fn an_ams_3h_that_names_no_extruder_is_read_all_the_same() {
    let mut report = samples::h3c();
    report["ams"]["ams"][0]["info"] = json!("e06");
    let machine = read(report);
    assert_eq!(machine.ams.len(), 1);
    let (_, v0, _, _) = sent(&machine, &[pla(0, "#000000FF"), pla(1, "#DE4343FF")]);
    assert_eq!(v0, "[28,29]");
    let mut plain = samples::h2d();
    plain["ams"]["ams"][1]["info"] = json!("e01");
    assert!(read(plain).ams.iter().all(|ams| ams.id != "1"));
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

/// test_bambu_extruder_map.cpp l.15: the slicer's left (0) is the
/// printer's 1, its right (1) the printer's main one, 0.
#[test]
fn left_and_right_are_counted_twice() {
    let sides = sides(&[1, 2]);
    assert_eq!((sides.side(0), sides.side(1)), (0, 1));
    assert_eq!((sides.physical(0), sides.physical(1)), (1, 0));
    assert_eq!((sides.side_of(0), sides.side_of(1)), (Some(1), Some(0)));
    assert_eq!(sides.side_of(2), None);
    // A side is never guessed: no map in the profile, a filament without
    // one, or one the map does not reach.
    assert!(Sides::new(vec![1, 2], &[], &[0]).is_none());
    assert!(Sides::new(vec![1, 2], &[0, 0], &[0]).is_none());
    assert!(Sides::new(vec![1, 0], &H2_MAP, &[0, 1]).is_none());
    assert!(Sides::new(vec![1], &H2_MAP, &[0, 1]).is_none());
}

/// test_bambu_extruder_map.cpp l.44, on the H2D's own report: AMS 0 and 1
/// feed the right extruder, AMS HT 128 the left.
#[test]
fn a_slot_of_the_other_side_is_told() {
    let machine = read(samples::h2d());
    let feeds: Vec<(String, i64)> = (machine.ams.iter())
        .map(|ams| (ams.id.clone(), ams.extruder))
        .collect();
    assert_eq!(feeds, [("0".into(), 0), ("1".into(), 0), ("128".into(), 1)]);
    assert_eq!(machine.extruder_of(255), Some(0));
    assert_eq!(machine.extruder_of(254), Some(1));
    let sent: Vec<Mapped> = [(3, 3), (7, 1), (9, 512)]
        .map(|(id, number)| mapping::picked(&machine, id, number))
        .to_vec();
    let mut map = vec![2; 10];
    assert_eq!(mapping::wrong_side(&machine, &sent, &sides(&map)), [9]);
    map[9] = 1;
    assert!(mapping::wrong_side(&machine, &sent, &sides(&map)).is_empty());
    map[3] = 1;
    map[7] = 1;
    assert_eq!(mapping::wrong_side(&machine, &sent, &sides(&map)), [3, 7]);
}

/// Each side's filaments only on what feeds that side, though the other
/// side holds the same colour; the strings as bambu_reprint_tests.cpp
/// l.325 has them.
#[test]
fn each_side_is_matched_to_its_own_ams() {
    let mut report = samples::h2d();
    // The right side's green, on the left too.
    report["ams"]["ams"][2]["tray"][0]["tray_color"] = json!("00AE42FF");
    let machine = read(report);
    let job = [pla(0, "#00AE42FF"), pla(1, "#00AE42FF")];
    for (map, numbers, units, nozzles) in [
        ([1, 2], "[512,1]", [(128, 0), (0, 1)], [1, 0]),
        ([2, 1], "[1,512]", [(0, 1), (128, 0)], [0, 1]),
    ] {
        let sides = sides(&map);
        let mut result = mapping::auto_map_sides(&machine, &job, &sides);
        assert!(mapping::is_valid(&machine, &mut result, true), "{result:?}");
        assert!(mapping::wrong_side(&machine, &result, &sides).is_empty());
        assert!(mapping::uses_ams(&result));
        let (v0, v1, info, valid) = mapping::compose(&result, &job, 3, &[], Some(&sides)).unwrap();
        assert!(valid);
        assert_eq!(v0, format!("{},-1]", numbers.trim_end_matches(']')));
        let v1: Value = serde_json::from_str(&v1).unwrap();
        let info: Value = serde_json::from_str(&info).unwrap();
        for at in 0..2 {
            assert_eq!(
                v1[at],
                json!({ "ams_id": units[at].0, "slot_id": units[at].1 })
            );
            assert_eq!(info[at]["nozzleId"], nozzles[at], "1 left, 0 right");
        }
        assert!(info[2].get("nozzleId").is_none(), "not printed");
    }
}

/// The X2D of 2026-10-09 (test_bambu_dual_nozzle_sync.cpp l.562-645): an
/// AMS HT on the left, a spool on the right holder.
#[test]
fn an_extruder_without_an_ams_prints_from_its_holder() {
    let spool = |id: &str, colour: &str| json!({ "id": id, "tray_type": "PLA", "tray_info_idx": "GFA00", "tray_color": colour });
    let mut report = samples::h2d();
    report["ams"] =
        json!({ "ams": [{ "id": "128", "info": "104", "tray": [spool("0", "CBC6B8FF")] }] });
    report["vir_slot"] =
        json!([spool("255", "C12E1FFF"), { "id": "254", "tray_type": "", "tray_color": "" }]);
    let machine = read(report);
    let job = [pla(0, "#CBC6B8"), pla(1, "#C12E1F")];
    let right = sides(&[1, 2]);
    let mut result = mapping::auto_map_sides(&machine, &job, &right);
    assert!(mapping::is_valid(&machine, &mut result, true));
    assert_eq!((result[0].tray_id, result[1].tray_id), (512, 255));
    let (v0, v1, info, _) = mapping::compose(&result, &job, 2, &[], Some(&right)).unwrap();
    assert_eq!(v0, "[512,-1]", "a holder is no tray in the first list");
    assert_eq!(
        v1,
        r#"[{"ams_id":128,"slot_id":0},{"ams_id":255,"slot_id":0}]"#
    );
    assert!(info.contains(r#""ams":255"#));
    assert!(mapping::uses_ams(&result));
    assert!(!mapping::uses_ams(&result[1..]), "from the holder alone");
    assert_eq!(machine.tray_name(255), "Ext-R");
    // Sliced the other way round each follows its side, not its colour.
    let left = sides(&[2, 1]);
    let result = mapping::auto_map_sides(&machine, &job, &left);
    assert_eq!((result[0].tray_id, result[1].tray_id), (255, 512));
    let picked = [
        mapping::picked(&machine, 0, 512),
        mapping::picked(&machine, 1, 255),
    ];
    assert_eq!(mapping::wrong_side(&machine, &picked, &left), [0, 1]);
}

/// bambu_reprint_tests.cpp l.365.
#[test]
fn both_nozzles_are_named_on_a_printer_with_two() {
    assert_eq!(
        mapping::nozzles_info(&[0.4, 0.6], &["Standard".into(), "High Flow".into()]),
        r#"[{"diameter":0.4,"flowSize":"standard_flow","id":1,"type":null},{"diameter":0.6,"flowSize":"high_flow","id":0,"type":null}]"#
    );
    assert_eq!(mapping::nozzles_info(&[0.4], &[]), "[]");
}
