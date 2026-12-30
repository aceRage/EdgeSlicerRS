//! What a Bambu Studio project asks for that has no counterpart here: the
//! settings only Bambu Studio has, and the values it alone gives a setting
//! both have.
//!
//! A project of Bambu Studio's holds all of its settings, most of them at
//! the value it always has them at, so only one that is set to something
//! else is said. What Bambu Studio does by itself at those values (it
//! smooths the change of speed along an outer wall, say) is Bambu Studio's
//! own way of printing, not something the project asks for.

use crate::{Settings, Value, legacy, reference_defaults};

/// A setting only Bambu Studio has.
struct Missing {
    key: &'static str,
    /// Its value where the project asks for nothing (Bambu Studio's
    /// default).
    usual: &'static str,
    /// The value at which Bambu Studio prints as this engine does anyway,
    /// where that is another.
    ours: Option<&'static str>,
    /// Other settings, and the value of each at which this one matters: one
    /// of them is enough. None for one that always does.
    with: &'static [(&'static str, &'static str)],
    /// Other settings, and the value of each at which this one does not.
    unless: &'static [(&'static str, &'static str)],
    /// Whether it matters only with more than one filament.
    many: bool,
    /// Those that say more of it, and nothing without it: said with it.
    covers: &'static [&'static str],
}

const fn missing(key: &'static str, usual: &'static str) -> Missing {
    covering(key, usual, &[])
}

const fn covering(
    key: &'static str,
    usual: &'static str,
    covers: &'static [&'static str],
) -> Missing {
    Missing {
        key,
        usual,
        ours: None,
        with: &[],
        unless: &[],
        many: false,
        covers,
    }
}

const MISSING: &[Missing] = &[
    missing("avoid_crossing_wall_includes_support", "0"),
    covering(
        "conformal_infill",
        "0",
        &[
            "conformal_hub_radius",
            "conformal_link_flip_layers",
            "conformal_link_keep_layers",
            "conformal_pole",
            "conformal_ray_count",
            "conformal_stagger",
        ],
    ),
    covering(
        "cooling_slowdown_logic",
        "uniform_cooling",
        &["cooling_perimeter_transition_distance"],
    ),
    missing("embedding_wall_into_infill", "0"),
    covering(
        "enable_wrapping_detection",
        "0",
        &[
            "wrapping_detection_gcode",
            "wrapping_detection_layers",
            "wrapping_exclude_area",
        ],
    ),
    // Colours made of several filaments in Bambu Studio's own way.
    covering(
        "filament_is_mixed",
        "0",
        &[
            "filament_mixed_components",
            "filament_mixed_gradient",
            "filament_mixed_gradient_curve",
            "filament_mixed_gradient_per_part",
            "filament_mixed_gradient_range",
            "filament_mixed_sublayer_ratios",
        ],
    ),
    // The inner wall cut back at the scarf seam a filament asks for, unless
    // the process has its own way: `seam_slope_gap` by filament.
    Missing {
        unless: &[
            ("filament_scarf_seam_type", "none"),
            ("override_filament_scarf_seam_setting", "1"),
        ],
        ..missing("filament_scarf_gap", "0")
    },
    missing("filament_velocity_adaptation_factor", "1"),
    missing("first_x_layer_part_fan_speed", "0"),
    missing("infill_rotate_step", "0"),
    missing("modifier_ignore_infill", "0"),
    // How far the nozzle goes on into the wall at the end of a line, laying
    // nothing, in that pattern alone. At 0 it turns where the line ends.
    Missing {
        ours: Some("0"),
        with: &[
            ("top_surface_pattern", "monotonicline"),
            ("bottom_surface_pattern", "monotonicline"),
        ],
        ..missing("monotonic_travel_into_wall", "45%")
    },
    covering(
        "multi_nozzle_diameter_mode",
        "0",
        &["filament_diameter_map", "printer_nozzle_diameter_mode"],
    ),
    // Up to how much a wall may hang out and still be slowed for a short
    // layer. All of a layer's lines are here, which is 100%.
    Missing {
        ours: Some("100%"),
        ..missing("overhang_threshold_participating_cooling", "95%")
    },
    covering(
        "periodic_modifier",
        "0",
        &[
            "periodic_modifier_apply_layers",
            "periodic_modifier_skip_layers",
        ],
    ),
    covering("prime_tower_lift_height", "-1", &["prime_tower_lift_speed"]),
    missing("prime_tower_ramming_line_width", "0"),
    missing("print_in_clockwise", "0"),
    missing("seam_slope_gap", "0"),
    // `undertop_surface_pattern` here, which the reference has found to be
    // the same but does not read it as (Format/BambuUiKeys.cpp
    // `inferred_equivalents`).
    missing("sub_top_surface_pattern", "monotonic"),
    missing("support_object_skip_flush", "0"),
    missing("top_area_threshold", "200%"),
    missing("travel_short_distance_acceleration", "250"),
    missing("z_direction_outwall_speed_continuous", "0"),
];

/// Settings only Bambu Studio has that a project loses nothing by here, and
/// that go with it all the same when it is exported again. They have no
/// place among our settings: a project or a preset of Bambu Studio's brings
/// them.
const FOLLOWED: &[&str] = &[
    // Followed beyond the reference (`edge_gcode`'s seam_plan.rs).
    "seam_placement_away_from_overhangs",
    // Our `seam_slope_type`, `seam_slope_start_height` and
    // `seam_slope_min_length` by filament, unless the process has its own way
    // (`edge_gcode`'s scarf.rs).
    "filament_scarf_height",
    "filament_scarf_length",
    "filament_scarf_seam_type",
    "override_filament_scarf_seam_setting",
    // "by_highest_temp" is what the bed is heated by here whatever this says,
    // as in the reference (GCode.cpp `get_bed_temperature_max`).
    "bed_temperature_formula",
    // Each is on where a project asks for nothing, and set otherwise turns
    // off something of Bambu Studio's own that is not done here to begin
    // with: a wall over air found and laid slower, an outer wall's change of
    // speed drawn out, and a skirt round each object printing object by
    // object, for which `skirt_type` here is "perobject".
    "detect_floating_vertical_shell",
    "vertical_shell_speed",
    "smooth_speed_discontinuity_area",
    "smooth_coefficient",
    "skirt_per_object",
];

/// Whether `key` is one of the settings only Bambu Studio has that say
/// something of the print, followed here or not.
pub(super) fn is_bambus(key: &str) -> bool {
    FOLLOWED.contains(&key)
        || (MISSING.iter()).any(|missing| missing.key == key || missing.covers.contains(&key))
}

fn texts(value: &Value) -> &[String] {
    match value {
        Value::One(text) => std::slice::from_ref(text),
        Value::Many(items) => items,
    }
}

fn alike(value: &str, usual: &str) -> bool {
    let number = |text: &str| text.trim().trim_end_matches('%').parse::<f64>().ok();
    match (number(value), number(usual)) {
        (Some(value), Some(usual)) => value == usual,
        _ => value.trim() == usual,
    }
}

/// What `settings`, read from a project or a preset of Bambu Studio's, ask
/// for that has no counterpart here, for a print in `printing` filaments:
/// a sentence for each value not read, and one naming the settings only
/// Bambu Studio has. Nothing is looked at as read
/// ([`Settings::unnoted`]).
pub fn without_counterpart(settings: &Settings, printing: usize) -> Vec<String> {
    let mut notes: Vec<String> = settings
        .iter()
        .filter_map(|(key, value)| {
            let key = legacy::unread(key)?;
            let value = texts(value).join(",");
            Some(not_read(key, &value, None))
        })
        .collect();
    let on = |missing: &Missing| -> Option<String> {
        let value = settings.unnoted(missing.key)?;
        let entries = |key: &str| settings.unnoted(key).map(texts);
        let matters = (missing.with.is_empty()
            || missing.with.iter().any(|(other, at)| {
                entries(other).is_some_and(|value| value.iter().any(|text| alike(text, at)))
            }))
            && !missing.unless.iter().any(|(other, at)| {
                entries(other).is_some_and(|value| value.iter().all(|text| alike(text, at)))
            });
        if !matters || (missing.many && printing < 2) {
            return None;
        }
        (texts(value).iter())
            .find(|text| {
                !matches!(text.as_str(), "" | "nil")
                    && !alike(text, missing.usual)
                    && !missing.ours.is_some_and(|ours| alike(text, ours))
            })
            .map(|text| format!("{} \"{text}\"", missing.key))
    };
    let only: Vec<String> = MISSING.iter().filter_map(on).collect();
    if !only.is_empty() {
        notes.push(format!(
            "only Bambu Studio has these settings, and they are not followed: {}",
            only.join(", ")
        ));
    }
    notes
}

/// The note on a value of Bambu Studio's that was not read, or only nearly:
/// the project's or, with `on`, one its objects, parts or height ranges set.
pub fn not_read(key: &str, value: &str, on: Option<&str>) -> String {
    let ours = legacy::name(key);
    let on_what = on.map(|on| format!(" on {on}")).unwrap_or_default();
    if key == "top_one_wall_type" && value == "topmost" {
        return format!(
            "{key} \"{value}\"{on_what}: read as {ours} on, which lays one wall on every top \
             surface, not on the topmost alone"
        );
    }
    let of = if ours == key {
        String::new()
    } else {
        format!(" ({ours} here)")
    };
    let used = match reference_defaults().get(ours) {
        _ if on.is_some() => "; the project's value is used".to_owned(),
        Some(value) if !texts(value).concat().is_empty() => {
            format!("; \"{}\" is used unless a preset sets it", texts(value)[0])
        }
        _ => String::new(),
    };
    format!(
        "{key}{of} \"{value}\"{on_what}: Bambu Studio's value has no counterpart here and was \
         not read{used}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bambu::known, reference_knows};

    /// Bambu's keys that change nothing of the print, or whose value is
    /// taken from elsewhere: what a machine or a filament is, times, and
    /// numbers for the page.
    const SAY_NOTHING: &[&str] = &[
        "ams_filament_load_time_ams",
        "ams_filament_load_time_ams_lite",
        "ams_filament_load_time_n3f_s",
        "ams_filament_unload_time_ams",
        "ams_filament_unload_time_ams_lite",
        "ams_filament_unload_time_n3f_s",
        "ams_nozzle_idx",
        "bed_heat_soak_area",
        "default_ams_type",
        "default_wipe_tower_pos",
        "extruder_nozzle_diameter",
        "extruder_nozzle_slot",
        "extruder_nozzle_stats_new",
        "fan_direction",
        "filament_dev_ams_drying_ams_limitations",
        "filament_dev_ams_drying_heat_distortion_temperature",
        "filament_dev_ams_drying_temperature",
        "filament_dev_ams_drying_time",
        "filament_dev_chamber_drying_bed_temperature",
        "filament_dev_chamber_drying_time",
        "filament_dev_drying_cooling_temperature",
        "filament_dev_drying_softening_temperature",
        "filament_extruder_compatibility",
        "filament_printable",
        "impact_strength_z",
        "machine_hotend_change_time",
        "machine_max_printed_mass",
        "machine_prepare_compensation_time",
        // Dropped by the reference as obsolete (`handle_legacy`).
        "internal_bridge_support_thickness",
        "overhang_totally_speed",
    ];

    /// Settings the reference has too, though its G-code does not list them
    /// (`reference_knows` goes by that).
    const OURS_TOO: &[&str] = &[
        "compatible_printers",
        "compatible_prints",
        "compatible_prints_condition",
        "enable_pre_heating",
        "extruder",
        "filament_deretraction_speed",
        "filament_extruder_id",
        "filament_long_retractions_when_cut",
        "filament_pre_cooling_temperature",
        "filament_preheat_temperature_delta",
        "filament_retract_before_wipe",
        "filament_retract_length_toolchange",
        "filament_retract_lift_above",
        "filament_retract_lift_below",
        "filament_retract_restart_extra",
        "filament_retract_restart_extra_toolchange",
        "filament_retract_when_changing_layer",
        "filament_retraction_distances_when_cut",
        "filament_retraction_length",
        "filament_retraction_minimum_travel",
        "filament_retraction_speed",
        "filament_wipe",
        "filament_wipe_distance",
        "filament_z_hop",
        "filament_z_hop_types",
        "first_layer_sequence_choice",
        "inherits",
        "machine_bed_mass_Y",
        "machine_max_force_Y",
        "min_temperature_when_ec",
        "other_layers_sequence_choice",
        "preset_name",
        "preset_names",
        "print_host",
        "print_host_webui",
        "printhost_apikey",
        "printhost_cafile",
        "printhost_password",
        "printhost_port",
        "printhost_user",
    ];

    /// Every setting only Bambu Studio has is looked at: said when set, or
    /// listed as saying nothing of the print. A new one of a new pin fails
    /// here.
    #[test]
    fn every_setting_only_bambu_studio_has_is_looked_at() {
        let said = |key: &str| is_bambus(key) || SAY_NOTHING.contains(&key);
        let ours =
            |key: &str| reference_knows(key) || OURS_TOO.contains(&key) || legacy::name(key) != key;
        let left: Vec<&str> = (known::KEYS.iter().map(|def| def.key))
            .chain(known::REVIEWED_MISSING.iter().copied())
            .filter(|key| !ours(key) && !said(key))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        for key in FOLLOWED {
            assert!(!ours(key), "{key} has a counterpart");
            assert!(super::super::find_key(key).is_some(), "{key} is Bambu's");
            let missing = |missing: &Missing| missing.key == *key || missing.covers.contains(key);
            assert!(!MISSING.iter().any(missing), "{key} is followed");
        }
        for missing in MISSING {
            for key in missing.covers.iter().chain([&missing.key]) {
                assert!(!ours(key), "{key} has a counterpart");
                assert!(super::super::find_key(key).is_some(), "{key} is Bambu's");
            }
        }
    }
}
