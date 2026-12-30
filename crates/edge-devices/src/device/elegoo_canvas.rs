//! The CANVAS of an Elegoo Centauri Carbon (the first): its filament
//! slots, read as the fork reads them (Utils/ElegooCanvas.cpp
//! `canvas_parse_payload`, ElegooSdcp.cpp `canvas_ams_json`,
//! ElegooSdcpMonitor.cpp) with SDCP command 324, and only while the
//! printer's status says that one is attached (`AmsConnectStatus`).
//!
//! Looked at only: no command of this printer's that sets a slot, loads or
//! unloads one is in the reference, nor written down elsewhere. The
//! Carbon 2's slots are read here too, and can be set (`elegoo_filament`).
//!
//! **Differs**, on purpose: the reference shows as "in use" the slot the
//! printer names as active and every slot of status 2 besides, so two may
//! be; the printer has one nozzle, so status 2 counts here only where the
//! printer names no slot.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Slot, bambu_ams::Allowed};
use crate::hosts::{elegoo::ElegooLink, sdcp_files};

/// `CANVAS_EVERY_MS`: how often a CANVAS is asked while it is looked at.
const EVERY: Duration = Duration::from_secs(15);

/// A unit's name and its slots, as `Reading::slots` has them.
pub(super) type Units = Vec<(String, Vec<Slot>)>;

/// What each printer's CANVAS last said, by the printer's host.
#[derive(Default)]
pub struct Canvases {
    last: Mutex<HashMap<String, (Instant, Units)>>,
}

impl Canvases {
    /// The slots of the printer whose `status` was just read: asked for
    /// again after `EVERY`. One that does not answer keeps what it said
    /// before, or has one unit without slots.
    pub fn units(&self, link: &ElegooLink, status: &Value) -> Units {
        let last = || self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let host = link.host();
        if sdcp_files::canvas_attached(status) != Some(true) {
            // Unplugged: its slots are gone.
            last().remove(host);
            return Vec::new();
        }
        let before = last().get(host).cloned();
        if let Some((at, units)) = &before
            && at.elapsed() < EVERY
        {
            return units.clone();
        }
        let units = link
            .ask(sdcp_files::CANVAS, json!({}))
            .ok()
            .and_then(|answer| units_of(&answer, false))
            .or(before.map(|(_, units)| units))
            .unwrap_or_else(|| vec![("CANVAS".into(), Vec::new())]);
        last().insert(host.to_owned(), (Instant::now(), units.clone()));
        units
    }
}

/// The connected units of a `canvas_list`, each "CANVAS <its place>";
/// `edit`: what a slot holds can be set.
pub(super) fn units_of(answer: &Value, edit: bool) -> Option<Units> {
    let list = answer["canvas_list"].as_array().filter(|l| !l.is_empty())?;
    let int = |object: &Value, key: &str| sdcp_files::int_at(object, key);
    let named = (
        int(answer, "active_canvas_id").unwrap_or(-1),
        int(answer, "active_tray_id").unwrap_or(-1),
    );
    let names_one = named.0 >= 0 && named.1 >= 0;
    let mut units = Vec::new();
    for (at, unit) in list.iter().enumerate() {
        if int(unit, "connected").unwrap_or(0) == 0 {
            continue;
        }
        let id = int(unit, "canvas_id").unwrap_or(at as i64);
        let trays = unit["tray_list"].as_array().into_iter().flatten();
        let slots = trays
            .enumerate()
            .map(|(place, tray)| {
                let own = int(tray, "tray_id").unwrap_or(place as i64);
                let active = if names_one {
                    named == (id, own)
                } else {
                    int(tray, "status").unwrap_or(-1) >= 2
                };
                let slot = slot_of(tray, (place + 1).to_string());
                Slot {
                    active: slot.loaded && active,
                    can: edit.then(|| Allowed {
                        unit: id,
                        slot: own,
                        ..Allowed::default()
                    }),
                    ..slot
                }
            })
            .collect();
        units.push((format!("CANVAS {}", at + 1), slots));
    }
    Some(units)
}

/// What a tray holds.
pub(super) fn slot_of(tray: &Value, name: String) -> Slot {
    let Some(color) = sdcp_files::tray_color(tray) else {
        return Slot {
            name,
            remain: -1,
            ..Slot::default()
        };
    };
    let kind = text(tray, "filament_type");
    Slot {
        name,
        kind: kind.to_owned(),
        color,
        loaded: true,
        remain: -1,
        detail: Some(spool(tray))
            .filter(|name| name != kind)
            .unwrap_or_default(),
        ..Slot::default()
    }
}

fn text<'a>(tray: &'a Value, key: &str) -> &'a str {
    tray[key].as_str().unwrap_or_default().trim()
}

/// `canvas_tray_name`: the spool's maker and name ("ELEGOO PLA",
/// "Generic PLA PRO"). A maker of dashes alone is none said
/// (`canvas_clean_brand`).
fn spool(tray: &Value) -> String {
    let brand = text(tray, "brand");
    let dash = |c: char| {
        c.is_whitespace() || "-_\u{2212}".contains(c) || ('\u{2010}'..='\u{2015}').contains(&c)
    };
    let brand = if !brand.is_empty() && brand.chars().all(dash) {
        "Generic"
    } else {
        brand
    };
    let name = match text(tray, "filament_name") {
        "" => text(tray, "filament_type"),
        name => name,
    };
    if brand.is_empty() || name.to_lowercase().starts_with(&brand.to_lowercase()) {
        name.to_owned()
    } else {
        format!("{brand} {name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canvas_is_read_as_the_reference_reads_it() {
        let answer = |active: Value| {
            let mut answer = json!({ "canvas_list": [
                { "canvas_id": 0, "connected": 0, "tray_list": [{ "tray_id": 0, "filament_type": "PLA", "filament_color": "#112233" }] },
                { "canvas_id": 1, "connected": 1, "tray_list": [
                    { "tray_id": 0, "status": 1, "filament_type": "PLA", "filament_color": "#FF8800", "brand": "ELEGOO", "filament_name": "PLA Matte" },
                    { "tray_id": 1, "status": 2, "filament_type": "PETG", "filament_color": "0x00FF00FF", "brand": "—", "filament_name": "" },
                    { "tray_id": 2, "status": 0, "filament_type": "", "filament_color": "" },
                    { "tray_id": 3, "status": 1, "filament_type": "TPU", "filament_color": "#000000", "brand": "", "filament_name": "TPU" },
                ] },
            ] });
            if !active.is_null() {
                answer["active_canvas_id"] = json!(1);
                answer["active_tray_id"] = active;
            }
            units_of(&answer, false).unwrap()
        };
        let units = answer(Value::Null);
        assert_eq!(units.len(), 1);
        let (name, slots) = &units[0];
        // Its place in the list, a unit that is not connected counted.
        assert_eq!(name, "CANVAS 2");
        let said: Vec<_> = slots
            .iter()
            .map(|s| {
                (
                    s.name.as_str(),
                    s.kind.as_str(),
                    s.color.as_str(),
                    s.detail.as_str(),
                    s.active,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("1", "PLA", "#FF8800", "ELEGOO PLA Matte", false),
                ("2", "PETG", "#00FF00", "Generic PETG", true),
                ("3", "", "", "", false),
                ("4", "TPU", "#000000", "", false),
            ]
        );
        assert_eq!(
            slots.iter().map(|s| s.loaded).collect::<Vec<_>>(),
            [true, true, false, true]
        );
        // The printer names the first: it alone is in use. Nothing in the
        // nozzle is said with -1.
        let active =
            |of: Value| -> Vec<bool> { answer(of)[0].1.iter().map(|s| s.active).collect() };
        assert_eq!(active(json!(0)), [true, false, false, false]);
        assert_eq!(active(json!(-1)), [false, true, false, false]);
        // An empty slot is never in use.
        assert_eq!(active(json!(2)), [false; 4]);
        assert_eq!(units_of(&json!({ "canvas_list": [] }), false), None);
        assert_eq!(units_of(&json!({ "Ack": 1 }), false), None);
    }
}
