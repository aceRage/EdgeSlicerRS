//! The nozzles a project has fitted, over the ones its printer preset is
//! made for: the size of each (`nozzle_diameter_override`), set from the
//! tile of a nozzle in the Printer section without another printer preset
//! (the reference's NozzleOverride.cpp, `Print::apply`).
//!
//! On a printer of several extruders each nozzle then prints with a process
//! of its own size (`crate::nozzle_process`), also when they all come out
//! of one size the preset is not made for. A single nozzle prints the
//! plate's process with its widths scaled to its size ([`settle`]).

use edge_config::{Settings, Value};

use crate::Failure;

/// Two nozzle sizes that are the same (ToolSlots.cpp `same_nozzle_diameter`).
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

/// A number as a setting holds it.
fn text(value: f64) -> String {
    format!("{value}")
}

/// Puts the project's nozzle sizes in the printer's place, before anything
/// reads them (NozzleOverride.cpp `apply_nozzle_diameter_override`): the
/// greatest layer height of an extruder goes with its nozzle, as the
/// preset's is for the preset's size. Returns notes.
///
/// 0 is the preset's own size, and what is not a size is refused, where the
/// reference would print with it.
pub(crate) fn settle(settings: &mut Settings) -> Result<Vec<String>, Failure> {
    let numbers = |key: &str| -> Result<Vec<f64>, Failure> {
        Ok((settings.floats(key)?.unwrap_or_default().into_iter())
            .map(|value| value.unwrap_or(0.0))
            .collect())
    };
    let wanted = numbers("nozzle_diameter_override")?;
    if wanted.iter().all(|size| *size == 0.0) {
        return Ok(Vec::new());
    }
    let before = numbers("nozzle_diameter")?;
    for (extruder, size) in wanted.iter().enumerate().take(before.len()) {
        // NozzleOverride.cpp `plausible_size`.
        if *size != 0.0 && !(*size > 0.05 && *size < 3.0) {
            return Err(format!(
                "nozzle_diameter_override: {size} mm is no nozzle size (extruder {})",
                extruder + 1
            )
            .into());
        }
    }
    let after: Vec<f64> = (before.iter().enumerate())
        .map(|(extruder, preset)| match wanted.get(extruder) {
            Some(size) if *size > 0.0 => *size,
            _ => *preset,
        })
        .collect();
    if before.iter().zip(&after).all(|(a, b)| same(*a, *b)) {
        // As the reference stores it: no size of the project's own.
        settings.insert("nozzle_diameter_override", Value::Many(vec!["0".into()]));
        return Ok(Vec::new());
    }
    let (mut most, mut least) = (numbers("max_layer_height")?, numbers("min_layer_height")?);
    for (extruder, (before, after)) in before.iter().zip(&after).enumerate() {
        if same(*before, *after) || *before <= 0.0 {
            continue;
        }
        if let Some(most) = most.get_mut(extruder).filter(|most| **most > 0.0) {
            *most = (*most * (after / before) * 1000.0).round() / 1000.0;
            if let Some(least) = least.get_mut(extruder) {
                *least = least.min(*most);
            }
        }
    }
    let many = |values: &[f64]| Value::Many(values.iter().map(|value| text(*value)).collect());
    // Lists of another length are not laid out one entry an extruder.
    if most.len() == after.len() {
        settings.insert("max_layer_height", many(&most));
        if least.len() == after.len() {
            settings.insert("min_layer_height", many(&least));
        }
    }
    let mut notes = Vec::new();
    if after.len() == 1 || settings.flag("single_extruder_multi_material")? == Some(true) {
        // Every width in mm is for the preset's size (NozzleProcess.cpp
        // `nozzle_width_for`, rule 4).
        if crate::nozzle_process::scale_widths(settings, after[0], &before) {
            notes.push(format!(
                "nozzle_diameter_override: the nozzle is {} mm; the process's line widths in mm, made \
                 for {} mm, are scaled to it",
                text(after[0]),
                text(before[0])
            ));
        }
    }
    settings.insert("nozzle_diameter", many(&after));
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printer(preset: &str, sizes: &str) -> Settings {
        let four = |value: &str| vec![value; preset.split(',').count()].join(", ");
        Settings::from_json(&format!(
            r#"{{"nozzle_diameter": [{preset}],
                "printer_variant": "0.4", "line_width": "0.42",
                "outer_wall_line_width": "105%", "inner_wall_line_width": "0",
                "max_layer_height": [{}], "min_layer_height": [{}],
                "nozzle_diameter_override": [{sizes}]}}"#,
            four(r#""0.32""#),
            four(r#""0.2""#),
        ))
        .unwrap()
    }

    fn u1(sizes: [&str; 4]) -> Settings {
        let sizes = sizes.map(|size| format!("{size:?}")).join(",");
        printer(r#""0.4", "0.4", "0.4", "0.4""#, &sizes)
    }

    #[test]
    fn a_size_of_the_projects_takes_the_printers_place() {
        let mut settings = u1(["0", "0", "0.6", "0.2"]);
        assert!(settle(&mut settings).unwrap().is_empty());
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("nozzle_diameter"), ["0.4", "0.4", "0.6", "0.2"]);
        // 0.32 mm at 0.4 is 0.48 at 0.6 and 0.16 at 0.2, where the least
        // comes down with it.
        assert_eq!(texts("max_layer_height"), ["0.32", "0.32", "0.48", "0.16"]);
        assert_eq!(texts("min_layer_height"), ["0.2", "0.2", "0.2", "0.16"]);
        // Widths are each nozzle's own (`crate::nozzle_process`).
        assert_eq!(settings.text("line_width"), Some("0.42"));
    }

    #[test]
    fn nothing_changes_without_another_size() {
        for sizes in [["0", "0", "0", "0"], ["0.4", "0", "0.4", "0"]] {
            let mut settings = u1(sizes);
            assert!(settle(&mut settings).unwrap().is_empty());
            assert_eq!(
                settings.texts("max_layer_height").unwrap(),
                ["0.32", "0.32", "0.32", "0.32"]
            );
        }
    }

    #[test]
    fn a_single_nozzle_of_another_size_scales_the_widths() {
        let mut settings = printer(r#""0.4""#, r#""0.6""#);
        let notes = settle(&mut settings).unwrap();
        assert!(notes[0].contains("the nozzle is 0.6 mm"), "{notes:?}");
        // 0.42 mm at 0.4; a share of the nozzle and "as line_width" stay.
        assert_eq!(settings.text("line_width"), Some("0.63"));
        assert_eq!(settings.text("outer_wall_line_width"), Some("105%"));
        assert_eq!(settings.text("inner_wall_line_width"), Some("0"));
    }

    #[test]
    fn what_is_no_size_is_refused() {
        let said = settle(&mut u1(["0", "6", "0", "0"]))
            .unwrap_err()
            .to_string();
        assert!(
            said.contains("6 mm is no nozzle size (extruder 2)"),
            "{said}"
        );
    }
}
