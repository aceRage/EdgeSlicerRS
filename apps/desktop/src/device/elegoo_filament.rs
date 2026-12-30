//! What a slot of a Centauri Carbon 2's CANVAS, or its one spool where none
//! is attached, is said to hold. The reference only reads the slots
//! (Utils/ElegooCanvas.cpp); this is an addition, wanted as the AMS has it.
//!
//! The methods, what they take and the printer's codes of the filaments
//! were seen between it and Elegoo's own slicer by others
//! (TigerTag-Studio-Manager's PROTOCOL.md section 11, xz0609/ECC2-MQTT-API
//! "SetFilamentInfo"): 2003 for a slot, 1055 for the spool, both answered
//! before the printer says the new filament itself, about a second later.
//! None of it was tried on a real one here.
//!
//! The first Carbon has no such command that anyone has written down, so
//! its CANVAS is looked at only.

use serde_json::{Value, json};

use crate::{api::i18n::tr, hosts::sdcp_files};

/// Sets a slot, and the spool.
pub const SET_SLOT: i64 = 2003;
pub const SET_SPOOL: i64 = 1055;

/// The unit the spool is of, where there is no CANVAS.
pub const SPOOL: i64 = -1;

/// The id of what the slot holds already, where it is none of the list:
/// its colour alone can be changed then.
const HELD: &str = "held";

const OWN: &str = "ELEGOO";
const GENERIC: &str = "Generic";

/// A type, a name of it, the printer's code, the nozzle's range, and
/// whether Elegoo sells it (it has a preset in the reference's profiles).
type Known = (&'static str, &'static str, &'static str, (i64, i64), bool);

/// The filaments Elegoo's slicer offers for the printer.
#[rustfmt::skip]
const FILAMENTS: [Known; 50] = [
    ("PLA", "PLA", "0x0000", (190, 230), true),
    ("PLA", "PLA+", "0x0001", (190, 230), true),
    ("PLA", "PLA PRO", "0x0002", (190, 230), true),
    ("PLA", "PLA Silk", "0x0003", (190, 230), true),
    ("PLA", "PLA-CF", "0x0004", (210, 240), true),
    ("PLA", "PLA Carbon", "0x0005", (190, 230), false),
    ("PLA", "PLA Matte", "0x0006", (190, 230), true),
    ("PLA", "PLA Fluo", "0x0007", (190, 230), false),
    ("PLA", "PLA Wood", "0x0008", (190, 230), true),
    ("PLA", "PLA Basic", "0x0009", (190, 230), true),
    ("PLA", "RAPID PLA+", "0x000A", (190, 230), true),
    ("PLA", "PLA Marble", "0x000B", (190, 230), true),
    ("PLA", "PLA Galaxy", "0x000C", (190, 230), true),
    ("PLA", "PLA Red Copper", "0x000D", (190, 230), false),
    ("PLA", "PLA Sparkle", "0x000E", (190, 230), true),
    ("PETG", "PETG", "0x0100", (230, 260), true),
    ("PETG", "PETG-CF", "0x0101", (240, 270), true),
    ("PETG", "PETG-GF", "0x0102", (240, 270), true),
    ("PETG", "PETG PRO", "0x0103", (230, 260), true),
    ("PETG", "PETG Translucent", "0x0104", (230, 260), true),
    ("PETG", "RAPID PETG", "0x0105", (230, 260), true),
    ("ABS", "ABS", "0x0200", (240, 280), true),
    ("ABS", "ABS-GF", "0x0201", (240, 280), false),
    ("TPU", "TPU", "0x0300", (220, 240), false),
    ("TPU", "TPU 95A", "0x0301", (220, 240), true),
    ("TPU", "RAPID TPU 95A", "0x0302", (220, 240), true),
    ("PA", "PA", "0x0400", (260, 290), false),
    ("PA", "PA-CF", "0x0401", (260, 300), false),
    ("PA", "PAHT-CF", "0x0402", (280, 320), true),
    ("PA", "PA6", "0x0403", (260, 290), false),
    ("PA", "PA6-CF", "0x0404", (270, 310), false),
    ("PA", "PA12", "0x0405", (240, 270), false),
    ("PA", "PA12-CF", "0x0406", (260, 290), false),
    ("CPE", "CPE", "0x0500", (220, 250), false),
    ("PC", "PC", "0x0600", (260, 290), true),
    ("PC", "PCTG", "0x0601", (260, 290), false),
    ("PC", "PC-FR", "0x0602", (260, 290), true),
    ("PVA", "PVA", "0x0700", (180, 210), false),
    ("ASA", "ASA", "0x0800", (240, 280), true),
    ("BVOH", "BVOH", "0x0900", (190, 210), false),
    ("EVA", "EVA", "0x0A00", (180, 220), false),
    ("HIPS", "HIPS", "0x0B00", (220, 250), false),
    ("PP", "PP", "0x0C00", (210, 250), false),
    ("PP", "PP-CF", "0x0C01", (220, 260), false),
    ("PP", "PP-GF", "0x0C02", (230, 250), false),
    ("PPA", "PPA", "0x0D00", (290, 310), false),
    ("PPA", "PPA-CF", "0x0D01", (300, 320), false),
    ("PPA", "PPA-GF", "0x0D02", (290, 310), false),
    ("PPS", "PPS", "0x0E00", (330, 340), false),
    ("PPS", "PPS-CF", "0x0E01", (340, 360), false),
];

/// A filament as the printer is told it.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    pub brand: String,
    pub kind: String,
    pub name: String,
    pub code: String,
    /// The nozzle's, in °C.
    pub range: (i64, i64),
}

impl Filament {
    fn new(brand: &str, (kind, name, code, range, _): &Known) -> Self {
        Self {
            brand: brand.into(),
            kind: (*kind).into(),
            name: (*name).into(),
            code: (*code).into(),
            range: *range,
        }
    }

    /// What a tray holds, where it says a type.
    fn of(tray: &Value) -> Option<Self> {
        let text = |key: &str| tray[key].as_str().unwrap_or_default().trim().to_owned();
        let degrees = |key: &str| super::cc2::whole(&tray[key]).unwrap_or(0);
        let kind = text("filament_type");
        let or = |text: String, other: &str| if text.is_empty() { other.into() } else { text };
        (!kind.is_empty()).then(|| Self {
            brand: or(text("brand"), GENERIC),
            name: or(text("filament_name"), &kind),
            code: or(text("filament_code"), "0x0000"),
            range: (degrees("min_nozzle_temp"), degrees("max_nozzle_temp")),
            kind,
        })
    }

    fn id(&self) -> String {
        format!("{} {}", self.brand, self.code)
    }

    pub fn shown(&self) -> String {
        format!("{} {}", self.brand, self.name)
    }

    fn same(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.name.eq_ignore_ascii_case(&other.name)
            && self.brand.eq_ignore_ascii_case(&other.brand)
    }
}

/// Elegoo's own first, then the others'.
fn list() -> impl Iterator<Item = Filament> {
    let own = FILAMENTS.iter().filter(|known| known.4);
    own.map(|known| Filament::new(OWN, known))
        .chain(FILAMENTS.iter().map(|known| Filament::new(GENERIC, known)))
}

/// A slot, by the unit's id ([`SPOOL`]) and its own, and what it is to hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Spool {
    pub unit: i64,
    pub slot: i64,
    pub filament: Filament,
    /// "#RRGGBB".
    pub color: String,
}

impl Spool {
    /// From the page's arguments; `tray` is what the slot holds now. Only a
    /// filament of the list, or the slot's own.
    pub fn read(args: &Value, tray: &Value) -> Result<Self, String> {
        let (unit, slot) = ids(args)?;
        let choose = || tr("You need to select the material type and color first.");
        let id = args["filament"].as_str().ok_or_else(choose)?;
        let filament = if id == HELD {
            Filament::of(tray)
        } else {
            list().find(|one| one.id() == id)
        };
        let color = args["color"].as_str().unwrap_or_default();
        let color = color.trim_start_matches('#').to_uppercase();
        if color.len() != 6 || !color.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(choose());
        }
        Ok(Self {
            unit,
            slot,
            filament: filament.ok_or_else(choose)?,
            color: format!("#{color}"),
        })
    }

    /// The method and what it takes.
    pub fn order(&self) -> (i64, Value) {
        let spool = self.unit == SPOOL;
        let f = &self.filament;
        let params = json!({
            "canvas_id": if spool { 0 } else { self.unit }, "tray_id": self.slot,
            "brand": f.brand, "filament_type": f.kind, "filament_name": f.name,
            "filament_code": f.code, "filament_color": self.color,
            "filament_min_temp": f.range.0, "filament_max_temp": f.range.1,
        });
        (if spool { SET_SPOOL } else { SET_SLOT }, params)
    }
}

pub fn ids(args: &Value) -> Result<(i64, i64), String> {
    let number = |key: &str| (args[key].as_i64()).ok_or(format!("{key} was not given"));
    Ok((number("unit")?, number("slot")?))
}

/// The dialog of a slot (`api/bambu_ams.rs` `device_slot`): `name` what it
/// is called, `tray` what it holds, `colors` those of all slots.
pub fn dialog(name: &str, tray: &Value, colors: &[String]) -> Value {
    let held = Filament::of(tray);
    let mut all: Vec<(String, Filament)> = list().map(|one| (one.id(), one)).collect();
    let now = held.as_ref().map(|held| {
        let known = all.iter().find(|(_, one)| one.same(held));
        known.map_or(HELD.to_owned(), |(id, _)| id.clone())
    });
    if let (Some(held), Some(HELD)) = (&held, now.as_deref()) {
        all.insert(0, (HELD.into(), held.clone()));
    }
    json!({
        "canvas": true,
        "name": name,
        "type": held.map(|held| held.shown()),
        "color": sdcp_files::tray_color(tray),
        "colors": colors,
        "filament": now,
        "filaments": all.iter().map(|(id, one)| json!({
            "id": id, "name": one.shown(), "type": one.kind,
            "low": one.range.0, "high": one.range.1,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_told_a_filament_of_the_list_or_its_own() {
        let at = |filament: &str, color: &str| json!({ "unit": 0, "slot": 2, "filament": filament, "color": color });
        let tray = json!({ "filament_type": "PLA", "filament_name": "PolyTerra", "brand": "Polymaker",
            "filament_code": "0x0000", "filament_color": "#102030", "min_nozzle_temp": 190, "max_nozzle_temp": 230 });
        let spool = Spool::read(&at("Generic 0x0100", "#fff242"), &tray).unwrap();
        // As Elegoo's slicer sends it.
        assert_eq!(
            spool.order(),
            (
                2003,
                json!({ "canvas_id": 0, "tray_id": 2, "brand": "Generic", "filament_type": "PETG",
                    "filament_name": "PETG", "filament_code": "0x0100", "filament_color": "#FFF242",
                    "filament_min_temp": 230, "filament_max_temp": 260 })
            )
        );
        let one = Spool {
            unit: SPOOL,
            slot: 0,
            ..spool
        };
        assert_eq!(
            (one.order().0, one.order().1["canvas_id"].clone()),
            (1055, json!(0))
        );
        // A spool of another maker keeps what it is; its colour changes.
        let own = Spool::read(&at("held", "#aabbcc"), &tray)
            .unwrap()
            .order()
            .1;
        assert_eq!(
            (&own["brand"], &own["filament_name"]),
            (&json!("Polymaker"), &json!("PolyTerra"))
        );
        assert_eq!(own["filament_color"], "#AABBCC");
        // Nothing else goes to the printer.
        for (filament, color) in [
            ("Generic 0xFFFF", "#FFFFFF"),
            ("", "#FFFFFF"),
            ("Generic 0x0100", "red"),
        ] {
            assert!(Spool::read(&at(filament, color), &tray).is_err());
        }
        assert!(Spool::read(&at("held", "#FFFFFF"), &json!({ "filament_type": "" })).is_err());
    }

    #[test]
    fn the_dialog_starts_with_what_the_slot_holds() {
        let ids = |shown: &Value| -> Vec<String> {
            let all = shown["filaments"].as_array().unwrap().iter();
            all.map(|one| one["id"].as_str().unwrap().to_owned())
                .collect()
        };
        let known = json!({ "filament_type": "PLA", "filament_name": "PLA Silk", "brand": "Elegoo", "filament_color": "#102030" });
        let shown = dialog("1", &known, &[]);
        assert_eq!(
            (&shown["filament"], &shown["color"]),
            (&json!("ELEGOO 0x0003"), &json!("#102030"))
        );
        let all = ids(&shown);
        assert_eq!(all.len(), 75);
        assert!(!all.contains(&"held".into()));
        let mut once = all.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), all.len());
        let other = json!({ "filament_type": "PLA", "filament_name": "PolyTerra", "brand": "Polymaker", "filament_color": "#102030" });
        let shown = dialog("1", &other, &[]);
        assert_eq!(
            (shown["filament"].as_str(), ids(&shown)[0].as_str()),
            (Some("held"), "held")
        );
        // An empty slot has none picked.
        let shown = dialog(
            "1",
            &json!({ "filament_type": "", "filament_color": "" }),
            &[],
        );
        assert_eq!(
            (&shown["filament"], &shown["color"]),
            (&Value::Null, &Value::Null)
        );
    }
}
