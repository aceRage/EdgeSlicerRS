//! What a printer with two extruders and a nozzle rack (the H2C) is asked
//! before a print: which nozzle of its own each of the plate's goes to
//! (`get_auto_nozzle_mapping`, libslic3r/BambuNozzleMappingRequest.cpp
//! `build_v0_request`). The bridge asks it while it sends and goes on
//! without an answer, so nothing here waits for one.
//!
//! Only the first form of the request is made (V0). The other, for a printer
//! with a filament switcher whose filaments move between nozzles from layer
//! to layer, needs a grouping no shipped printer profile leads to.

use edge_engine::sliced_file::PrintedNozzle;
use serde_json::{Value, json};

use crate::ultranet::{
    machine::{Machine, Nozzle},
    mapping::{Mapped, Sides},
};

/// What the request is made from.
pub struct Request<'a> {
    /// "Flow Dynamics Calibration".
    pub calibration: bool,
    /// The filaments as the G-code takes them up, from 1.
    pub order: &'a [u32],
    pub mapped: &'a [Mapped],
    /// The nozzle of each filament, by the slice itself.
    pub printed: &'a [PrintedNozzle],
    /// `device.nozzle.info`.
    pub nozzles: &'a [Nozzle],
    /// Each extruder's own nozzle by the preset (number, size, kind), for a
    /// printer that names none.
    pub preset: &'a [(i64, f64, String)],
}

/// `diameter_str`: two decimals.
fn size(diameter: f64) -> String {
    format!("{diameter:.2}")
}

/// `flow_string`, by the printer's letter.
fn flow(nozzle: &Nozzle) -> &'static str {
    match nozzle.flow {
        'H' => "High Flow",
        'U' => "TPU High Flow",
        'T' => "TPU285",
        'E' => "E3D High Flow",
        _ => "Standard",
    }
}

/// `query_applies`: a printer that has a rack beside two extruders, and a
/// plate that prints from the right one, which the rack belongs to.
pub fn applies(machine: &Machine, printed: &[PrintedNozzle], mapped: &[Mapped]) -> bool {
    machine.is_two()
        && machine.has_rack()
        && !mapped.is_empty()
        && printed.iter().any(|nozzle| nozzle.extruder == 1)
}

/// The nozzles of the printer that can be printed from: those on the
/// extruders first, then the rack's, each with its number.
fn usable(nozzles: &[Nozzle]) -> Vec<(i64, &Nozzle)> {
    let mut all: Vec<(i64, &Nozzle)> = (nozzles.iter())
        .filter(|nozzle| nozzle.normal())
        .filter_map(|nozzle| Some((nozzle.position()?, nozzle)))
        .collect();
    all.sort_by_key(|(position, _)| *position);
    all
}

pub fn build(request: &Request<'_>) -> String {
    // By filament from 1, where it is first taken up; -1 for one that is not.
    let last = request.order.iter().copied().max().unwrap_or(0);
    let sequence: Vec<i64> = (0..=last)
        .map(|filament| {
            (request.order.iter())
                .position(|taken| filament > 0 && *taken == filament)
                .map_or(-1, |at| at as i64)
        })
        .collect();
    let mut slots = [0xFFFF_i64; 33];
    for mapped in request.mapped {
        let Some(slot) = slots.get_mut(mapped.id + 1) else {
            continue;
        };
        *slot = match mapped.ams_id.parse::<i64>() {
            Ok(unit) => (unit << 8) | mapped.slot_id.parse::<i64>().unwrap_or(0),
            Err(_) => mapped.tray_id,
        };
    }
    let filaments: Vec<Value> = (request.mapped.iter())
        .flat_map(|mapped| {
            (request.printed.iter())
                .filter(|nozzle| nozzle.filament == mapped.id)
                .map(|nozzle| {
                    json!({
                        "id": mapped.id + 1,
                        "direction": if nozzle.extruder == 0 { 1 } else { 2 },
                        "group": nozzle.group,
                        "nozzle_d": size(nozzle.diameter),
                        // These two names alone are known here.
                        "nozzle_v": if nozzle.kind == "High Flow" { "High Flow" } else { "Standard" },
                        "cate": mapped.filament_id,
                        "color": mapped.color,
                    })
                })
        })
        .collect();
    let mut nozzles: Vec<Value> = (usable(request.nozzles).into_iter())
        .map(|(position, nozzle)| {
            json!({
                "pos": position,
                "nozzle_d": size(nozzle.diameter),
                "nozzle_v": flow(nozzle),
                "wear": nozzle.wear.max(0) as f64,
                "cate": nozzle.filament_id,
                "color": nozzle.color,
            })
        })
        .collect();
    if request.nozzles.is_empty() {
        nozzles = (request.preset.iter())
            .map(|(position, diameter, kind)| {
                json!({ "pos": position, "nozzle_d": size(*diameter), "nozzle_v": kind })
            })
            .collect();
    }
    json!({ "print": {
        "command": "get_auto_nozzle_mapping",
        // The bridge puts its own in.
        "sequence_id": "0",
        "calibration": i64::from(request.calibration),
        // No switch for it here: Bambu Studio's own default.
        "extrude_cali_manual_mode": 0,
        "filament_seq": sequence,
        "ams_mapping": slots.to_vec(),
        "fila_info": filaments,
        "nozzle_info": nozzles,
    } })
    .to_string()
}

/// The nozzles the printer can print with on one of the slicer's extruders
/// (`reported_available_nozzle_sizes`): its own, and the rack's on the
/// printer's main one.
pub fn on_side<'a>(machine: &'a Machine, sides: &Sides, side: usize) -> Vec<&'a Nozzle> {
    (usable(&machine.nozzles).into_iter())
        .filter(|(position, nozzle)| {
            // The rack is the main extruder's.
            let extruder = if *position >= 0x10 { 0 } else { *position };
            nozzle.diameter > 0.0 && sides.side_of(extruder) == Some(side)
        })
        .map(|(_, nozzle)| nozzle)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nozzle(id: i64, color: &str) -> Nozzle {
        Nozzle {
            id,
            diameter: 0.4,
            flow: 'S',
            exists: true,
            color: color.into(),
            ..Nozzle::default()
        }
    }

    fn mapped(id: usize, ams: &str, slot: &str, filament: &str, color: &str) -> Mapped {
        Mapped {
            id,
            tray_id: 1,
            color: color.into(),
            kind: "PLA".into(),
            filament_id: filament.into(),
            ams_id: ams.into(),
            slot_id: slot.into(),
            distance: 0.0,
        }
    }

    fn printed(filament: usize, extruder: usize, group: u32, diameter: f64) -> PrintedNozzle {
        PrintedNozzle {
            filament,
            extruder,
            group,
            place: 1,
            diameter,
            kind: "Standard",
        }
    }

    fn built(request: &Request<'_>) -> Value {
        serde_json::from_str(&build(request)).unwrap()
    }

    /// test_bambu_dual_nozzle_sync.cpp "Nozzle mapping request for the
    /// refused one-filament H2D job": the request as a printer got it, but
    /// for the manual mode, which was on in that one.
    #[test]
    fn the_request_is_the_references() {
        let request = built(&Request {
            calibration: true,
            order: &[2],
            mapped: &[mapped(1, "0", "1", "GFL01", "161616FF")],
            printed: &[printed(1, 1, 1, 0.4)],
            nozzles: &[nozzle(1, "00000000"), nozzle(0, "00000000")],
            preset: &[],
        });
        let mut slots = vec![65535; 33];
        slots[2] = 1;
        let own = |position: i64| json!({ "cate": "", "color": "00000000", "nozzle_d": "0.40", "nozzle_v": "Standard", "pos": position, "wear": 0.0 });
        assert_eq!(
            request,
            json!({ "print": {
                "ams_mapping": slots, "calibration": 1, "command": "get_auto_nozzle_mapping",
                "extrude_cali_manual_mode": 0,
                "fila_info": [{ "cate": "GFL01", "color": "161616FF", "direction": 2, "group": 1, "id": 2, "nozzle_d": "0.40", "nozzle_v": "Standard" }],
                "filament_seq": [-1, -1, 0],
                "nozzle_info": [own(0), own(1)],
                "sequence_id": "0",
            } })
        );
    }

    /// The same file's "Nozzle mapping request lists the rack and matches
    /// Bambu Studio's shape".
    #[test]
    fn the_rack_is_listed_after_the_extruders() {
        let mut nozzles: Vec<Nozzle> = [0x14, 0x12, 1, 0x10, 0, 0x11, 0x13]
            .map(|id| nozzle(id, ""))
            .to_vec();
        let list = [
            mapped(3, "0", "3", "PMPL07", "#F7D959FF"),
            mapped(7, "0", "1", "PMPL07", "#042F56FF"),
            mapped(9, "128", "0", "PMPL07", "#5D989EFF"),
        ];
        let made = |nozzles: &[Nozzle]| {
            built(&Request {
                calibration: true,
                order: &[10, 4, 8, 4],
                mapped: &list,
                printed: &[
                    printed(3, 1, 1, 0.4),
                    printed(7, 1, 2, 0.4),
                    printed(9, 0, 0, 0.4),
                ],
                nozzles,
                preset: &[],
            })["print"]
                .clone()
        };
        let request = made(&nozzles);
        assert_eq!(
            request["filament_seq"],
            json!([-1, -1, -1, -1, 1, -1, -1, -1, 2, -1, 0])
        );
        let slots = request["ams_mapping"].as_array().unwrap();
        assert_eq!(slots.len(), 33);
        assert_eq!(
            [&slots[4], &slots[8], &slots[10], &slots[1]],
            [&json!(3), &json!(1), &json!(128 << 8), &json!(0xFFFF)]
        );
        let filaments = request["fila_info"].as_array().unwrap();
        assert_eq!(filaments.len(), 3);
        assert_eq!(
            (&filaments[2]["id"], &filaments[2]["direction"]),
            (&json!(10), &json!(1))
        );
        assert_eq!(filaments[0]["direction"], 2);
        let positions = |request: &Value| -> Vec<i64> {
            (request["nozzle_info"].as_array().unwrap().iter())
                .map(|n| n["pos"].as_i64().unwrap())
                .collect()
        };
        assert_eq!(
            positions(&request),
            [0, 1, 0x10, 0x11, 0x12, 0x13, 0x14],
            "{request}"
        );
        // One the printer calls out of order (`stat` bits 1 and 2).
        nozzles[0].stat = 0b010;
        assert_eq!(positions(&made(&nozzles)).len(), 6);
    }

    /// test_h2c_rack_group_id.cpp "The V0 nozzle mapping request carries the
    /// physical slot ids".
    #[test]
    fn the_racks_places_are_named() {
        let request = built(&Request {
            calibration: false,
            order: &[3, 2],
            mapped: &[
                mapped(1, "0", "0", "GFA00", "000000FF"),
                mapped(2, "0", "1", "GFA00", "FFFFFFFF"),
            ],
            printed: &[printed(1, 1, 5, 0.8), printed(2, 1, 6, 0.6)],
            nozzles: &[],
            preset: &[(1, 0.4, "Standard".into()), (0, 0.4, "High Flow".into())],
        });
        assert_eq!(
            request["print"]["nozzle_info"],
            json!([
                { "pos": 1, "nozzle_d": "0.40", "nozzle_v": "Standard" },
                { "pos": 0, "nozzle_d": "0.40", "nozzle_v": "High Flow" },
            ])
        );
        let filaments = &request["print"]["fila_info"];
        for (at, id, group, size) in [(0, 2, 5, "0.80"), (1, 3, 6, "0.60")] {
            assert_eq!(filaments[at]["id"], id);
            assert_eq!(filaments[at]["group"], group);
            assert_eq!(filaments[at]["nozzle_d"], size);
            assert_eq!(filaments[at]["direction"], 2);
        }
        assert_eq!(request["print"]["filament_seq"], json!([-1, -1, 1, 0]));
    }
}
