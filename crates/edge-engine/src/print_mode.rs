//! Print modes ([`edge_config::PrintMode`], Sovol M1D): one tool for
//! everything, or a copy laid by the printer's second head. Either way there
//! is one filament: what names others is set aside before anything is cut,
//! as if the project had never said it.
//!
//! Ported from PrintMode.cpp (`apply_print_mode_to_config`,
//! `force_print_mode_filaments`) and what asks for a forced filament in
//! PrintApply.cpp, PrintObject.cpp, Print.cpp and ToolOrdering.cpp.

use edge_config::{PrintMode, Settings, Value};

use crate::Failure;
use crate::features::KEYS;
use crate::load::Loaded;

/// What besides the features' own filaments names one, or has supports take
/// up the model's colours.
const OTHERS: [&str; 4] = [
    "support_filament",
    "support_interface_filament",
    "brim_filament_id",
    "support_filament_matching",
];

/// What was made of a print in a mode.
#[derive(Debug)]
pub(crate) struct InMode {
    pub(crate) mode: PrintMode,
    /// What the project says of the filaments that were set aside, as the
    /// file lists its settings: they are still the project's.
    pub(crate) stated: Vec<(&'static str, Option<String>)>,
    pub(crate) notes: Vec<String>,
}

/// Has a printer's mode take hold of the plate: everything in the one
/// filament, no prime tower, and the copy's part of the bed kept clear.
pub(crate) fn apply(
    settings: &mut Settings,
    loaded: &mut Loaded,
    calibrating: bool,
) -> Result<Option<InMode>, Failure> {
    let Some(mode) = PrintMode::of(settings)? else {
        return Ok(None);
    };
    let filaments = (settings.texts("filament_diameter")).map_or(0, <[String]>::len);
    if !mode.copies() && mode.filament >= filaments {
        return Err(format!(
            "Single mode prints with tool {}, but the project has no filament for that slot. Add \
             filaments up to slot {} or pick another tool.",
            mode.tool,
            mode.tool + 1
        )
        .into());
    }
    if mode.copies() && calibrating {
        // A calibration that changes the temperature as it goes tells the
        // one head alone.
        return Err(format!(
            "print_mode: a calibration is printed by one head, not in {} mode; set the print mode \
             to Multi or Single",
            mode.name()
        )
        .into());
    }
    lay_out(settings)?;

    let one = mode.filament + 1;
    let mut stated = Vec::new();
    for key in KEYS.into_iter().chain(OTHERS) {
        let was = (settings.get(key)).map(|value| edge_config::serialized(key, value));
        stated.push((key, was));
        let now = match key {
            "wall_filament" | "sparse_infill_filament" | "solid_infill_filament" => one,
            // As the walls, the object, or not at all.
            _ => 0,
        };
        settings.insert(key, Value::One(now.to_string()));
    }
    for body in &mut loaded.bodies {
        body.filament = one;
        body.given = true;
        body.of_object = body.of_object.map(|_| one);
    }
    loaded.painted.clear();
    loaded.first_layer_sequence.clear();
    if let Some(own) = &mut loaded.custom_gcode {
        (own.items).retain(|item| item.kind != edge_3mf::CustomKind::ToolChange);
    }
    let names_filament = |key: &str| {
        key == "extruder" || key == "override_paint" || KEYS.contains(&key) || OTHERS.contains(&key)
    };
    for object in &mut loaded.own {
        object.filament = object.filament.map(|_| one);
        (object.settings).retain(|(key, _)| !names_filament(key));
        for volume in &mut object.volumes {
            volume.filament = volume.filament.map(|_| one);
            volume.settings.retain(|(key, _)| !names_filament(key));
        }
        for range in &mut object.ranges {
            range.settings.retain(|(key, _)| !names_filament(key));
        }
    }

    let mut notes = Vec::new();
    if mode.copies() {
        let slot = mode.tool + 1;
        notes.push(format!(
            "print_mode \"{}\": the second head lays the same in filament {slot} as filament 1 is \
             laid here; the file counts filament 1 alone, so there is as much again used",
            mode.name().to_lowercase()
        ));
        if mode.copy_fan(settings).is_none() {
            notes.push(format!(
                "{} mode: the part fan of tool {} will not run. Its fan is switched with a Klipper \
                 SET_FAN_SPEED command, which needs the Klipper G-code flavor and a part fan name \
                 for that tool.",
                mode.name(),
                mode.tool
            ));
        }
        let advances = (settings.texts("enable_pressure_advance"))
            .and_then(|own| own.first())
            .is_some_and(|on| on.trim() == "1");
        if advances {
            notes.push(format!(
                "enable_pressure_advance: in {} mode it is set for the head the firmware has in \
                 hand; the other keeps the printer's own",
                mode.name()
            ));
        }
    }
    Ok(Some(InMode {
        mode,
        stated,
        notes,
    }))
}

/// What a mode takes of the bed, for the arranger and the slice alike: no
/// prime tower, as there is no change of filament, and in the place of
/// `bed_exclude_area` the part a copy is laid on.
pub(crate) fn lay_out(settings: &mut Settings) -> Result<(), Failure> {
    let Some(mode) = PrintMode::of(settings)? else {
        return Ok(());
    };
    settings.insert("enable_prime_tower", Value::One("0".into()));
    let Some(key) = mode.area_key() else {
        return Ok(());
    };
    // Where the two heads or the two prints would meet is known from that
    // part alone. The reference prints with nothing kept clear where the
    // printer does not name it.
    let bed = edge_gcode::PrintSettings::from_settings(settings)?.bed;
    let area = mode.area(settings).map(<[String]>::to_vec);
    match (area, bed) {
        (Some(area), Some(bed)) if mode.free_bed(settings, bed).is_some() => {
            settings.insert("bed_exclude_area", Value::Many(area));
            Ok(())
        }
        _ => Err(format!(
            "{key}: {} mode needs the part of the bed the copy is laid on, one strip along a side \
             of the bed, and the printer does not give it so",
            mode.name()
        )
        .into()),
    }
}

/// What of its bed a printer keeps clear for a project, in the place of its
/// `bed_exclude_area`: the part a copy is laid on where `project` is printed
/// in such a mode, as it is shown and arranged by (Plater.cpp
/// `set_bed_shape`). None where the printer's own holds.
pub fn kept_for_a_copy(printer: &Settings, project: &Settings) -> Option<Vec<String>> {
    // Most projects are not.
    project.text("print_mode")?;
    let mut both = printer.clone();
    for key in ["print_mode", "print_mode_tool"] {
        if let Some(value) = project.get(key) {
            both.insert(key, value.clone());
        }
    }
    let mode = PrintMode::of(&both).ok()??;
    mode.area(&both).map(<[String]>::to_vec)
}

/// `bed` as far as the head that prints may go over it.
pub(crate) fn bed_of(settings: &Settings, bed: [f64; 4]) -> Result<[f64; 4], Failure> {
    Ok(PrintMode::of(settings)?
        .and_then(|mode| mode.free_bed(settings, bed))
        .unwrap_or(bed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(rest: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4"], "filament_diameter": ["1.75", "1.75"],
                "print_mode_support": "1", "enable_prime_tower": "1",
                "printable_area": ["0x0", "360x0", "360x300", "0x300"],
                "bed_exclude_area": ["0x0"]{rest}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_copy_takes_its_part_of_the_bed_and_the_tower() {
        let area = r#""178x0", "360x0", "360x300", "178x300""#;
        let mut copy = printer(&format!(
            r#", "print_mode": "copy", "print_mode_copy_exclude_area": [{area}]"#
        ));
        lay_out(&mut copy).unwrap();
        assert_eq!(copy.flag("enable_prime_tower").unwrap(), Some(false));
        assert_eq!(copy.texts("bed_exclude_area").unwrap().len(), 4);
        let bed = [0.0, 0.0, 360.0, 300.0];
        assert_eq!(bed_of(&copy, bed).unwrap(), [0.0, 0.0, 178.0, 300.0]);

        let mut single = printer(r#", "print_mode": "single""#);
        lay_out(&mut single).unwrap();
        assert_eq!(single.flag("enable_prime_tower").unwrap(), Some(false));
        assert_eq!(single.texts("bed_exclude_area").unwrap().len(), 1);

        let mut multi = printer("");
        lay_out(&mut multi).unwrap();
        assert_eq!(multi.flag("enable_prime_tower").unwrap(), Some(true));
        assert_eq!(bed_of(&multi, bed).unwrap(), bed);
    }

    /// The reference prints with nothing kept clear there.
    #[test]
    fn a_copy_without_a_part_of_the_bed_is_refused() {
        for area in [r#"["0x0"]"#, r#"["100x0", "200x0", "200x300", "100x300"]"#] {
            let mut mirror = printer(&format!(
                r#", "print_mode": "mirror", "print_mode_mirror_exclude_area": {area}"#
            ));
            let error = lay_out(&mut mirror).unwrap_err().to_string();
            assert!(
                error.starts_with("print_mode_mirror_exclude_area: Mirror mode"),
                "{error}"
            );
        }
    }
}
