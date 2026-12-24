//! Filaments with a temperature of 0 on the plate in use (Print.cpp
//! `validate`). A Bambu Lab profile says so that a filament is not for a
//! plate, and the print is refused. Other printers' profiles say it of a bed
//! that is not heated too, so there it is a remark, on a printer that is said
//! to take several plates (`support_multi_bed_types`).

use edge_config::{ConfigError, Settings};

use crate::Names;

/// What a person can do about a refusal; the reference says nothing of it.
pub(crate) const WHAT_TO_DO: &str = "Choose another bed type, or another filament.";

/// What is to be said of each of `used`, the filaments the plate prints in,
/// that has no temperature on it. The reference refuses at the first; here
/// each is named.
pub(crate) fn filaments(
    settings: &Settings,
    used: &[usize],
    bambu: bool,
    plate: usize,
    names: Names,
) -> Result<Vec<String>, ConfigError> {
    if !bambu && settings.flag("support_multi_bed_types")? != Some(true) {
        return Ok(Vec::new());
    }
    let Some(bed) = settings.text("curr_bed_type") else {
        return Ok(Vec::new());
    };
    let Some(key) = crate::model::arrange::first_layer_bed_key(bed)
        .and_then(|first| first.strip_suffix("_initial_layer"))
    else {
        return Ok(Vec::new());
    };
    let heats = settings.floats(key)?.unwrap_or_default();
    let of = |filament: usize| *heats.get(filament.wrapping_sub(1)).or(heats.first())?;
    let presets = settings.texts("filament_settings_id");
    let preset = |filament: usize| {
        let name = presets?.get(filament.wrapping_sub(1))?;
        (!name.is_empty()).then(|| format!(" ({name})"))
    };
    Ok((used.iter())
        .filter(|filament| of(**filament).is_some_and(|heat| heat as i64 == 0))
        .map(|filament| {
            format!(
                "Plate {}: {bed} does not support filament {}{}: its {key} is 0.",
                plate + 1,
                names.of(*filament),
                preset(*filament).unwrap_or_default()
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(json: &str, used: &[usize], bambu: bool) -> Vec<String> {
        let settings = Settings::from_json(json).unwrap();
        filaments(&settings, used, bambu, 1, Names::new(None)).unwrap()
    }

    #[test]
    fn a_plate_a_filament_has_no_temperature_for_is_named() {
        let two = r#"{"curr_bed_type": "Textured PEI Plate", "textured_plate_temp": ["0", "60"],
            "textured_plate_temp_initial_layer": ["60", "0"], "hot_plate_temp": ["0", "0"]}"#;
        assert_eq!(
            said(two, &[1, 2], true),
            [
                "Plate 2: Textured PEI Plate does not support filament 1: its textured_plate_temp is 0."
            ]
        );
        // By its preset too, where it has one.
        let named = two.replacen('{', r#"{"filament_settings_id": ["Bambu ABS", ""], "#, 1);
        assert_eq!(
            said(&named, &[1], true),
            [
                "Plate 2: Textured PEI Plate does not support filament 1 (Bambu ABS): its textured_plate_temp is 0."
            ]
        );
        // Only what the plate prints in; one past the list has the first's.
        assert!(said(two, &[2], true).is_empty());
        assert_eq!(said(two, &[2, 3], true).len(), 1);
        // Another printer has to say that it takes several plates.
        assert!(said(two, &[1], false).is_empty());
        let several = two.replacen('{', r#"{"support_multi_bed_types": "1", "#, 1);
        assert_eq!(said(&several, &[1], false).len(), 1);
        // No plate chosen, or one without a temperature of its own.
        assert!(said(r#"{"hot_plate_temp": ["0"]}"#, &[1], true).is_empty());
        assert!(said(r#"{"curr_bed_type": "Default Plate"}"#, &[1], true).is_empty());
    }
}
