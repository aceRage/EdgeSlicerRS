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

use crate::{Chosen, Failure, Overrides};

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

/// Refuses a layer higher than a nozzle that prints it is wide, as the
/// reference does (Print.cpp `validate`, NozzleProcess.cpp
/// `nozzle_layer_height_error`): a 0.25 mm first layer from a 0.2 mm nozzle.
/// `used` are the filaments, from 1, that print at `height`.
pub(crate) fn check_height(
    settings: &Settings,
    used: &[usize],
    height: f64,
    first: bool,
) -> Result<(), Failure> {
    let nozzles = crate::nozzle_process::nozzles_of(settings, used)?;
    let Some((tool, size)) = (nozzles.into_iter())
        .filter(|(_, size)| *size > 0.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return Ok(());
    };
    if height <= size + 1e-9 {
        return Ok(());
    }
    let what = if first {
        "first layer height"
    } else {
        "layer height"
    };
    let (height, size) = (text((height * 1000.0).round() / 1000.0), text(size));
    Err(if tool.is_empty() {
        format!(
            "The nozzle is {size} mm; {what} {height} mm is too high (max {size} mm). Lower the \
             {what}, or use a larger nozzle."
        )
    } else {
        format!(
            "{tool} has a {size} mm nozzle; {what} {height} mm is too high (max {size} mm). Lower \
             it on Plate, or change {tool}'s nozzle."
        )
    }
    .into())
}

/// Whether a slice declares them ([`declare_flows`]): as the reference does
/// to a preset, never to a project's settings as they are
/// (BambuFlowSupport.cpp `derive`).
pub(crate) fn declares_flows(chosen: &Chosen, overrides: &Overrides) -> bool {
    chosen.process.is_some() || overrides.settings.get("filament_volume_type").is_some()
}

/// Declares the flows a process has values for, where it names them only by
/// its slots (Bambu's: "Direct Drive Standard", "Direct Drive High Flow",
/// ..), so that a filament at High Flow reads the High Flow ones
/// (BambuFlowSupport.cpp `derive`).
pub(crate) fn declare_flows(settings: &mut Settings) {
    let some =
        |key: &str| (settings.texts(key)).is_some_and(|all| all.iter().any(|one| !one.is_empty()));
    let high = (settings
        .texts("filament_volume_type")
        .unwrap_or_default()
        .iter())
    .any(|flow| flow.trim() == "high_flow");
    // The default, "standard" alone, says nothing either
    // (`flow_support_unauthored`).
    let said = some("process_flow_support")
        && settings.texts("process_flow_support") != Some(&["standard".to_owned()][..]);
    if !high || said {
        return;
    }
    let kind = |slot: usize, flow: &str| {
        let slots = settings.texts("print_extruder_variant")?;
        slots
            .get(slot)?
            .trim()
            .strip_suffix(flow)
            .map(str::to_owned)
    };
    if let (Some(standard), Some(high)) = (kind(0, " Standard"), kind(1, " High Flow"))
        && standard == high
        && ["Direct Drive", "Bowden"].contains(&high.as_str())
    {
        settings.insert(
            "process_flow_support",
            Value::Many(vec!["standard".into(), "high_flow".into()]),
        );
    }
}

/// Said where a printer of the grouping kind has nozzles of different flow
/// and the filaments are shared out over them while slicing: all print at
/// Standard flow, which no nozzle is harmed by. The reference takes each
/// filament's flow from the nozzle it lands on (ToolOrdering.cpp
/// `apply_filament_volume_types_from_map`).
pub(crate) fn flow_note(settings: &Settings) -> Option<String> {
    let mode = settings
        .text("filament_map_mode")
        .unwrap_or("Auto For Flush");
    if !crate::pipeline::groups_onto_nozzles(settings) || crate::rack::hand_set(mode) {
        return None;
    }
    let kinds = settings.texts("nozzle_volume_type")?;
    let high = |kind: &String| kind.contains("High Flow");
    let raised = (settings
        .texts("filament_volume_type")
        .unwrap_or_default()
        .iter())
    .any(|flow| flow.trim() == "high_flow");
    (kinds.iter().any(high) && !kinds.iter().all(high) && !raised).then(|| {
        "nozzle_volume_type: the filaments are shared out over nozzles of different flow while \
         slicing (filament_map_mode), so all print at Standard flow; put them on nozzles by hand \
         to print at High Flow"
            .to_owned()
    })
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
    fn a_layer_higher_than_its_nozzle_is_refused() {
        let mut settings = u1(["0", "0.2", "0", "0"]);
        settings.insert("filament_diameter", Value::Many(vec!["1.75".into(); 4]));
        settle(&mut settings).unwrap();
        // Word for word what the reference says of the same project.
        assert_eq!(
            check_height(&settings, &[1, 2], 0.25, true)
                .unwrap_err()
                .to_string(),
            "T2 has a 0.2 mm nozzle; first layer height 0.25 mm is too high (max 0.2 mm). Lower \
             it on Plate, or change T2's nozzle."
        );
        // Not where nothing prints from it, nor at its own width.
        assert!(check_height(&settings, &[1, 3], 0.25, true).is_ok());
        assert!(check_height(&settings, &[1, 2], 0.2, false).is_ok());
    }

    #[test]
    fn a_process_that_names_its_flows_by_slot_declares_them() {
        let read = |flow: &str, slots: &str| {
            let mut settings = Settings::from_json(&format!(
                r#"{{"filament_volume_type": ["standard", "{flow}"],
                    "print_extruder_id": ["1", "1", "2", "2"],
                    "print_extruder_variant": [{slots}],
                    "outer_wall_speed": ["200", "300", "200", "300"]}}"#
            ))
            .unwrap();
            declare_flows(&mut settings);
            edge_config::variants::process_for(&settings, 1)
                .text("outer_wall_speed")
                .unwrap()
                .to_owned()
        };
        let both = r#""Direct Drive Standard", "Direct Drive High Flow", "Direct Drive Standard", "Direct Drive High Flow""#;
        assert_eq!(read("high_flow", both), "300");
        assert_eq!(read("standard", both), "200");
        let one = r#""Direct Drive Standard", "Direct Drive Standard", "Direct Drive Standard", "Direct Drive Standard""#;
        assert_eq!(read("high_flow", one), "200");
    }

    #[test]
    fn standard_alone_says_no_flows_and_a_list_with_both_is_kept() {
        let declared = |support: &str| {
            let mut settings = Settings::from_json(&format!(
                r#"{{"filament_volume_type": ["high_flow"], "process_flow_support": [{support}],
                    "print_extruder_variant": ["Bowden Standard", "Bowden High Flow"]}}"#
            ))
            .unwrap();
            declare_flows(&mut settings);
            settings.texts("process_flow_support").unwrap().to_vec()
        };
        assert_eq!(declared(r#""standard""#), ["standard", "high_flow"]);
        // What a process says of its own stays, in its own order.
        let turned = r#""high_flow", "standard""#;
        assert_eq!(declared(turned), ["high_flow", "standard"]);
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
