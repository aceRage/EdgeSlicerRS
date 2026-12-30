//! What a Snapmaker U1's toolhead is said to hold, changed from here: the
//! edit icon of "Filament" on the U1's own page (the reference's bundled
//! resources/web/flutter_web, main.18a21b35cff8a197.js,
//! `setPrintFilamentConfig`). It sends the printer
//! `SET_PRINT_FILAMENT_CONFIG CONFIG_EXTRUDER='0' FILAMENT_TYPE='PLA' ...`
//! with the toolhead's number from 0, the colour as `RRGGBBAA` and `SAVE='1'`,
//! and offers it only where `print_task_config.filament_edit` says so: a
//! spool the printer has read itself is not changed.

use serde_json::{Value, json};

/// A type and its kinds.
type Type = (&'static str, &'static [&'static str]);

/// The filaments that page offers: by maker, each type with its kinds
/// (packages/lava_device_control/assets/files/filament.json). An empty kind
/// is the type alone.
const FILAMENTS: [(&str, &[Type]); 3] = [
    (
        "Snapmaker",
        &[
            ("PLA", &["Matte", "SnapSpeed", "Silk", "Basic", "Support"]),
            ("ABS", &[""]),
            ("PVA", &[""]),
            ("PETG", &["", "HF"]),
            ("TPU", &["90A", "95A", "95A HF"]),
        ],
    ),
    (
        "Polymaker",
        &[
            ("PLA", &["PolyLite", "PolyTerra", "PolySonic"]),
            ("PETG", &["PolyLite"]),
            ("ABS", &["PolyLite"]),
        ],
    ),
    (
        "Generic",
        &[
            ("PLA", &["", "Support", "Silk"]),
            ("PETG", &["", "HF"]),
            ("ABS", &[""]),
            ("TPU", &["95A", "95A HF", "90A"]),
            ("ASA", &[""]),
            ("BVOH", &[""]),
            ("EVA", &[""]),
            ("HIPS", &[""]),
            ("PA", &[""]),
            ("PA-CF", &[""]),
            ("PC", &[""]),
            ("PCTG", &[""]),
            ("PE", &[""]),
            ("PE-CF", &[""]),
            ("PETG-CF", &[""]),
            ("PHA", &[""]),
            ("PLA-CF", &[""]),
            ("PVA", &[""]),
        ],
    ),
];

/// A filament of that list and its colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    pub vendor: &'static str,
    pub kind: &'static str,
    pub sub: &'static str,
    /// "RRGGBB".
    pub color: String,
}

impl Filament {
    /// From the page's arguments; only what is on the list goes on, so
    /// nothing else can stand between the command's quotes.
    pub fn read(args: &Value) -> Result<Self, String> {
        let text = |key: &str| args[key].as_str().unwrap_or_default();
        let color = text("color").trim_start_matches('#').to_uppercase();
        if color.len() != 6 || !color.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("The colour is not one of six hexadecimal digits.".into());
        }
        FILAMENTS
            .iter()
            .filter(|(vendor, _)| *vendor == text("vendor"))
            .flat_map(|(vendor, types)| types.iter().map(move |(kind, subs)| (vendor, kind, subs)))
            .filter(|(_, kind, _)| **kind == text("type"))
            .find_map(|(vendor, kind, subs)| {
                let sub = subs.iter().find(|sub| **sub == text("sub"))?;
                Some(Self {
                    vendor,
                    kind,
                    sub,
                    color: color.clone(),
                })
            })
            .ok_or_else(|| "The printer does not know this filament.".into())
    }

    pub fn name(&self) -> String {
        format!("{} {}", self.vendor, named(self.kind, self.sub))
    }

    /// The command for the toolhead `index`, from 0.
    pub fn script(&self, index: usize) -> String {
        format!(
            "SET_PRINT_FILAMENT_CONFIG CONFIG_EXTRUDER='{index}' FILAMENT_TYPE='{}' \
             FILAMENT_SUBTYPE='{}' FILAMENT_COLOR_RGBA='{}FF' SAVE='1' VENDOR='{}'",
            self.kind, self.sub, self.color, self.vendor
        )
    }
}

/// A type and its kind as the U1's page writes them: "Silk PLA", "TPU 95A",
/// "Support for PLA" (its `filament_special_series` stand after the type).
fn named(kind: &str, sub: &str) -> String {
    match sub {
        "" => kind.to_owned(),
        "Support" => format!("Support for {kind}"),
        "85A" | "90A" | "95A" | "95A HF" | "HF" => format!("{kind} {sub}"),
        _ => format!("{sub} {kind}"),
    }
}

/// The list for the page: `[{ vendor, type, sub, name }]`.
pub fn list() -> Value {
    FILAMENTS
        .iter()
        .flat_map(|(vendor, types)| types.iter().map(move |(kind, subs)| (vendor, kind, subs)))
        .flat_map(|(vendor, kind, subs)| {
            subs.iter().map(move |sub| {
                json!({ "vendor": vendor, "type": kind, "sub": sub, "name": named(kind, sub) })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_filament_of_the_list_and_a_colour_go_into_the_command() {
        let read = |vendor: &str, kind: &str, sub: &str, color: &str| {
            Filament::read(&json!({ "vendor": vendor, "type": kind, "sub": sub, "color": color }))
        };
        let silk = read("Generic", "PLA", "Silk", "#e26228").unwrap();
        assert_eq!(silk.name(), "Generic Silk PLA");
        assert_eq!(
            silk.script(1),
            "SET_PRINT_FILAMENT_CONFIG CONFIG_EXTRUDER='1' FILAMENT_TYPE='PLA' FILAMENT_SUBTYPE='Silk' FILAMENT_COLOR_RGBA='E26228FF' SAVE='1' VENDOR='Generic'"
        );
        assert_eq!(
            read("Generic", "TPU", "95A HF", "#000000").unwrap().name(),
            "Generic TPU 95A HF"
        );
        for (vendor, kind, sub, color) in [
            ("Generic", "PLA", "Silk' SAVE='0", "#000000"),
            ("Generic", "PLA", "Matte", "#000000"),
            ("Polymaker", "TPU", "95A", "#000000"),
            ("Generic", "PLA", "", "#0000"),
            ("Generic", "PLA", "", "red\nG28"),
        ] {
            assert!(read(vendor, kind, sub, color).is_err(), "{sub} {color}");
        }
        assert_eq!(list().as_array().unwrap().len(), 40);
    }
}
