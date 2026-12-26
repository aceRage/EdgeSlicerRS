//! A project's settings laid out for another list of filaments: one taken
//! away, one added, the list put in another order.
//!
//! The reference keeps a project's filaments as a list of filament presets
//! (`PresetBundle::filament_presets`) and the project's own lists beside it
//! (`project_config`: `filament_colour` and the rest), and builds the flat
//! settings a print reads from them (PresetBundle.cpp `full_fff_config`):
//! every filament option a list with an entry for each filament. A filament
//! added takes the preset of the last (`set_num_filaments`, `resize(n,
//! filament_presets.back())`), so its entries are the last filament's; one
//! taken away takes its entries with it (`update_num_filaments`). Here a
//! project's own settings, which hold that flat list already, are laid out
//! anew by saying, for each filament of the new list, which filament of the
//! old one it is ([`reslot`]).

use std::borrow::Cow;

use crate::{Settings, Value};

/// The options a filament preset holds (Preset.cpp `s_Preset_filament_options`),
/// each a list with an entry for each filament in a project's settings.
/// Left out: what names the presets a filament suits (`compatible_prints`,
/// `compatible_printers` and their conditions) and `inherits`, which a
/// project holds otherwise.
const FILAMENT_OPTIONS: &[&str] = &[
    "filament_extruder_variant",
    "filament_self_index",
    "filament_nozzle_variants",
    "default_filament_colour",
    "required_nozzle_HRC",
    "filament_diameter",
    "pellet_flow_coefficient",
    "filament_type",
    "filament_soluble",
    "filament_is_support",
    "filament_max_volumetric_speed",
    "filament_max_print_speed",
    "filament_adaptive_flow_table",
    "filament_flow_ratio",
    "filament_density",
    "filament_cost",
    "filament_z_offset",
    "filament_minimal_purge_on_wipe_tower",
    "nozzle_temperature",
    "nozzle_temperature_initial_layer",
    "cool_plate_temp",
    "textured_cool_plate_temp",
    "eng_plate_temp",
    "hot_plate_temp",
    "textured_plate_temp",
    "cool_plate_temp_initial_layer",
    "textured_cool_plate_temp_initial_layer",
    "eng_plate_temp_initial_layer",
    "hot_plate_temp_initial_layer",
    "textured_plate_temp_initial_layer",
    "supertack_plate_temp_initial_layer",
    "supertack_plate_temp",
    "graphic_effect_plate_temp",
    "graphic_effect_plate_temp_initial_layer",
    "temperature_vitrification",
    "fins_extrude_safe_temp",
    "filament_prime_volume",
    "filament_prime_volume_nc",
    "filament_prime_tower_speed_factor_curve",
    "filament_is_high_temperature",
    "reduce_fan_stop_start_freq",
    "dont_slow_down_outer_wall",
    "slow_down_for_layer_cooling",
    "fan_min_speed",
    "fan_max_speed",
    "enable_overhang_bridge_fan",
    "overhang_fan_speed",
    "overhang_fan_threshold",
    "close_fan_the_first_x_layers",
    "full_fan_speed_layer",
    "initial_layer_fan_speed",
    "fan_cooling_layer_time",
    "slow_down_layer_time",
    "slow_down_min_speed",
    "filament_start_gcode",
    "filament_end_gcode",
    "filament_change_extrusion_role_gcode",
    "activate_air_filtration",
    "activate_air_filtration_during_print",
    "activate_air_filtration_on_completion",
    "during_print_exhaust_fan_speed",
    "complete_print_exhaust_fan_speed",
    "filament_retraction_length",
    "filament_z_hop",
    "filament_z_hop_types",
    "filament_retract_lift_above",
    "filament_retract_lift_below",
    "filament_retract_lift_enforce",
    "filament_retraction_speed",
    "filament_deretraction_speed",
    "filament_retract_restart_extra",
    "filament_retraction_minimum_travel",
    "filament_retract_when_changing_layer",
    "filament_wipe",
    "filament_retract_before_wipe",
    "filament_retract_after_wipe",
    "filament_retract_length_toolchange",
    "filament_retract_restart_extra_toolchange",
    "filament_vendor",
    "filament_wipe_distance",
    "additional_cooling_fan_speed",
    "nozzle_temperature_range_low",
    "nozzle_temperature_range_high",
    "enable_pressure_advance",
    "pressure_advance",
    "adaptive_pressure_advance",
    "adaptive_pressure_advance_model",
    "adaptive_pressure_advance_overhangs",
    "adaptive_pressure_advance_bridges",
    "chamber_temperature",
    "chamber_minimal_temperature",
    "filament_shrink",
    "filament_shrinkage_compensation_z",
    "support_material_interface_fan_speed",
    "internal_bridge_fan_speed",
    "filament_notes",
    "ironing_fan_speed",
    "filament_ironing_flow",
    "filament_ironing_spacing",
    "filament_ironing_inset",
    "filament_ironing_speed",
    "filament_loading_speed",
    "filament_loading_speed_start",
    "filament_unloading_speed",
    "filament_unloading_speed_start",
    "filament_toolchange_delay",
    "filament_cooling_moves",
    "filament_stamping_loading_speed",
    "filament_stamping_distance",
    "filament_cooling_initial_speed",
    "filament_cooling_final_speed",
    "filament_ramming_parameters",
    "filament_multitool_ramming",
    "filament_multitool_ramming_volume",
    "filament_multitool_ramming_flow",
    "activate_chamber_temp_control",
    "filament_long_retractions_when_cut",
    "filament_retraction_distances_when_cut",
    "idle_temperature",
    "long_retractions_when_ec",
    "retraction_distances_when_ec",
    "filament_tower_ironing_area",
    "filament_tower_interface_print_temp",
    "filament_tower_interface_pre_extrusion_dist",
    "filament_tower_interface_pre_extrusion_length",
    "filament_tower_interface_purge_volume",
    "circle_compensation_speed",
    "counter_coef_1",
    "counter_coef_2",
    "counter_coef_3",
    "hole_coef_1",
    "hole_coef_2",
    "hole_coef_3",
    "counter_limit_min",
    "counter_limit_max",
    "hole_limit_min",
    "hole_limit_max",
    "diameter_limit",
    "filament_pre_cooling_temperature_nc",
    "filament_retract_length_nc",
    "filament_pre_cooling_temperature",
    "filament_preheat_temperature_delta",
    "filament_pre_heating_enabled",
    "filament_change_length",
    "filament_change_length_nc",
    "filament_ramming_travel_time",
    "filament_ramming_travel_time_nc",
    "filament_ramming_volumetric_speed",
    "filament_ramming_volumetric_speed_nc",
    "filament_idle_travel_cooling_enabled",
    "filament_flush_volumetric_speed",
    "filament_flush_temp",
    "filament_flush_temp_fast",
    "filament_cooling_before_tower",
    "filament_flow_support",
    // What a project holds for each filament beside its preset's options
    // (PresetBundle.cpp `full_fff_config`, `project_config`): its name,
    // colour, flow, the nozzle it is put on.
    "filament_settings_id",
    "filament_ids",
    "filament_colour",
    "filament_multi_colors",
    "filament_colour_type",
    "filament_map",
    "filament_nozzle_map",
    "filament_volume_type",
    "filament_nozzle_assignment",
    "filament_rack_nozzle_diameter",
    "filament_rack_nozzle_slot",
    "filament_side_pin",
    "filament_flow_step_size",
    "filament_adhesiveness_category",
    "filament_printable",
    "filament_scarf_seam_type",
    "filament_scarf_height",
    "filament_scarf_gap",
    "filament_scarf_length",
    "additional_fan_full_speed_layer",
    "close_additional_fan_first_x_layers",
    "close_optional_fan_first_x_layers",
    "filament_adaptive_volumetric_speed",
    "filament_bridge_speed",
    "filament_enable_overhang_speed",
    "filament_metal_stickiness",
    "filament_overhang_1_4_speed",
    "filament_overhang_2_4_speed",
    "filament_overhang_3_4_speed",
    "filament_overhang_4_4_speed",
    "filament_overhang_totally_speed",
    "first_x_layer_fan_speed",
    "first_x_layer_optional_fan_speed",
    "min_temperature_when_ec",
    "optional_cooling_fan_speed",
    "optional_fan_full_speed_layer",
    "override_process_overhang_speed",
    "pre_start_fan_time",
    "volumetric_speed_coefficients",
];

/// The lists with an entry for the process, one for each filament and one
/// for the printer (PresetBundle.cpp `full_fff_config`).
const GROUPS: [&str; 2] = ["different_settings_to_system", "inherits_group"];

/// Process settings that name a filament (MixedFilamentConfigRemap.hpp
/// `mixed_filament_feature_keys`): 0 is "default". The prime tower's is
/// not among the reference's, which leaves the old number there when a
/// filament is deleted.
pub const FILAMENT_NUMBERS: [&str; 12] = [
    "wall_filament",
    "outer_wall_filament",
    "sparse_infill_filament",
    "solid_infill_filament",
    "top_surface_filament",
    "bottom_surface_filament",
    "ironing_filament",
    "support_filament",
    "support_interface_filament",
    "brim_filament_id",
    "obj_override_filament",
    "wipe_tower_filament",
];

/// Those of [`FILAMENT_NUMBERS`] that have no 0, which the reference refuses
/// to read (PrintConfig.cpp, their least is 1): once their filament is gone
/// they are filament 1, their default.
const NEVER_DEFAULT: [&str; 3] = [
    "wall_filament",
    "sparse_infill_filament",
    "solid_infill_filament",
];

/// The printer's retraction settings a filament may set for itself, under
/// `filament_` and the same name (PrintConfig.cpp
/// `m_extruder_retract_keys`). The two for the long retraction before a
/// cut, which count only where the printer lets the filament say
/// (`enable_long_retraction_when_cut`), are not among them.
pub const RETRACTION_OVERRIDES: &[&str] = &[
    "deretraction_speed",
    "retract_after_wipe",
    "retract_before_wipe",
    "retract_length_toolchange",
    "retract_lift_above",
    "retract_lift_below",
    "retract_lift_enforce",
    "retract_restart_extra",
    "retract_restart_extra_toolchange",
    "retract_when_changing_layer",
    "retraction_length",
    "retraction_minimum_travel",
    "retraction_speed",
    "travel_slope",
    "wipe",
    "wipe_distance",
    "z_hop",
    "z_hop_types",
];

/// The settings as one filament (from 0) prints with them: its own
/// retraction settings in the place of the printer's (PrintApply.cpp
/// `print_config_diffs`). An entry of `nil`, or none, leaves the printer's
/// for the tool the filament prints with.
pub fn with_own_retraction(settings: &Settings, filament: usize) -> Cow<'_, Settings> {
    let mut own = Cow::Borrowed(settings);
    for key in RETRACTION_OVERRIDES {
        let Some(entry) = settings
            .texts(&format!("filament_{key}"))
            .and_then(|entries| entries.get(filament).or(entries.first()))
            .filter(|entry| !matches!(entry.trim(), "nil" | ""))
        else {
            continue;
        };
        // For every tool, so that this filament's entry is its own.
        let count = settings.texts(key).map_or(1, <[String]>::len);
        let entries = vec![entry.clone(); count.max(filament + 1)];
        own.to_mut().insert(*key, Value::Many(entries));
    }
    own
}

/// Every setting of a filament's.
pub fn per_filament() -> &'static [&'static str] {
    FILAMENT_OPTIONS
}

/// Whether a setting is one of a filament's, a list with an entry for each.
pub fn is_per_filament(key: &str) -> bool {
    FILAMENT_OPTIONS.contains(&key)
}

/// How many filaments a project's settings describe: the entries of
/// `filament_settings_id`, else of `filament_colour`, else of the
/// filaments' diameters; one when they say nothing.
pub fn count(settings: &Settings) -> usize {
    described(settings).unwrap_or(1)
}

/// [`count`], none when the settings say nothing of their filaments.
pub fn described(settings: &Settings) -> Option<usize> {
    [
        "filament_settings_id",
        "filament_colour",
        "filament_diameter",
    ]
    .iter()
    .find_map(
        |key| match settings.iter().find(|(name, _)| name == key)?.1 {
            Value::Many(items) if !items.is_empty() => Some(items.len()),
            Value::Many(_) => None,
            Value::One(_) => Some(1),
        },
    )
}

/// A first filament's colour when the settings give none (PrintConfig.cpp
/// `filament_colour`'s default), and any other's (PresetBundle.cpp
/// `update_multi_material_filament_presets`, `resize(n, "#26A69A")`).
pub const FIRST_COLOUR: &str = "#F2754E";
pub const OTHER_COLOUR: &str = "#26A69A";

/// Gives every filament a colour where the settings hold fewer colours than
/// filaments, or none. The reference counts a project's filaments by its
/// colours (PresetBundle.cpp `load_config_file_config`): one with a colour
/// too few loses the filaments past the last, and prints what is in them
/// with the first. With none held they are the ones its app starts with; with
/// some, the rest have the first again, as its command line writes them into
/// the G-code of such a project. Whether any was missing.
pub fn fill_colours(settings: &mut Settings) -> bool {
    let filaments = count(settings);
    let mut colours = match settings.iter().find(|(key, _)| *key == "filament_colour") {
        Some((_, Value::One(colour))) => vec![colour.clone()],
        Some((_, Value::Many(colours))) => colours.clone(),
        None => Vec::new(),
    };
    if filaments < 2 || colours.len() >= filaments {
        return false;
    }
    let rest = match colours.first() {
        Some(first) => first.clone(),
        None => {
            colours.push(FIRST_COLOUR.to_owned());
            OTHER_COLOUR.to_owned()
        }
    };
    colours.resize(filaments, rest);
    settings.insert("filament_colour", Value::Many(colours));
    true
}

/// Lists each filament's options to a filament, as the reference's app saves
/// them (PresetBundle.cpp `full_fff_config`): one no preset sets has the
/// reference's default just once in settings settled here. With a colour to
/// each filament ([`fill_colours`]).
pub fn list_each(settings: &mut Settings) {
    let filaments = count(settings);
    if filaments < 2 {
        return;
    }
    fill_colours(settings);
    for key in FILAMENT_OPTIONS {
        let one = match settings.get(key) {
            Some(Value::One(value)) => value.clone(),
            Some(Value::Many(values)) if values.len() == 1 => values[0].clone(),
            _ => continue,
        };
        settings.insert(*key, Value::Many(vec![one; filaments]));
    }
}

/// Where each filament's entries are in the filament lists of a project
/// Bambu Studio saved, which holds each filament's values for every kind of
/// nozzle side by side: `filament_self_index` names the filament of each
/// entry, `filament_extruder_variant` the kind of nozzle. None where a list
/// is one entry per filament, and where the indexes say another number of
/// filaments than there are, as in the reference's own projects (`1` for
/// every entry).
pub fn nozzle_slots(settings: &Settings) -> Option<Vec<Vec<usize>>> {
    let of = |key: &str| match settings.iter().find(|(name, _)| *name == key)?.1 {
        Value::Many(items) => Some(items),
        Value::One(_) => None,
    };
    let ids = of("filament_self_index")?;
    let filaments = count(settings);
    if ids.len() == filaments || ids.len() != of("filament_extruder_variant")?.len() {
        return None;
    }
    let mut slots = vec![Vec::new(); filaments];
    for (slot, id) in ids.iter().enumerate() {
        let filament = id.trim().parse::<usize>().ok()?.checked_sub(1)?;
        slots.get_mut(filament)?.push(slot);
    }
    slots.iter().all(|own| !own.is_empty()).then_some(slots)
}

/// Settings laid out for another list of filaments: filament n + 1 of the
/// new list is filament `sources[n]` + 1 of the old one, and takes its
/// entry of every filament's list. A list that is not one entry for each
/// old filament is left as it is. A project the reference's application
/// saved with each filament's flow variants side by side
/// (`filament_flow_step_size`) has each filament's whole run of them moved,
/// and one of Bambu Studio's its values for each kind of nozzle.
/// The process settings that name a filament are renumbered by `number`
/// (old number from 1 to new, 0 for none: "default").
pub fn reslot(settings: &Settings, sources: &[usize], number: impl Fn(usize) -> usize) -> Settings {
    let old = count(settings);
    let steps: Option<Vec<usize>> = settings
        .iter()
        .find(|(key, _)| *key == "filament_flow_step_size")
        .map(|(_, value)| match value {
            Value::One(text) => vec![text.trim().parse::<usize>().unwrap_or(1).max(1)],
            Value::Many(texts) => texts
                .iter()
                .map(|text| text.trim().parse::<usize>().unwrap_or(1).max(1))
                .collect(),
        })
        .filter(|steps| steps.len() == old && steps.iter().any(|step| *step != 1));
    let starts: Vec<usize> = steps
        .as_ref()
        .map(|steps| {
            steps
                .iter()
                .scan(0, |start, step| {
                    let this = *start;
                    *start += step;
                    Some(this)
                })
                .collect()
        })
        .unwrap_or_default();
    let packed_len = steps.as_ref().map(|steps| steps.iter().sum::<usize>());
    let by_nozzle = nozzle_slots(settings);
    let nozzle_len = (by_nozzle.as_ref()).map(|slots| slots.iter().map(Vec::len).sum::<usize>());
    let mut out = Settings::default();
    for (key, value) in settings.iter() {
        let laid = match value {
            Value::Many(items) if is_per_filament(key) && items.len() == old => Value::Many(
                sources
                    .iter()
                    .map(|source| items[*source].clone())
                    .collect(),
            ),
            // Each filament's values for the kinds of nozzle.
            Value::Many(items) if is_per_filament(key) && Some(items.len()) == nozzle_len => {
                let slots = by_nozzle.as_ref().expect("by nozzle");
                let laid = sources.iter().enumerate().flat_map(|(filament, source)| {
                    slots[*source].iter().map(move |slot| match key {
                        "filament_self_index" => (filament + 1).to_string(),
                        _ => items[*slot].clone(),
                    })
                });
                Value::Many(laid.collect())
            }
            // Each filament's run of flow variants.
            Value::Many(items)
                if is_per_filament(key)
                    && Some(items.len()) == packed_len
                    && key != "filament_flow_step_size" =>
            {
                let steps = steps.as_ref().expect("packed");
                Value::Many(
                    sources
                        .iter()
                        .flat_map(|source| {
                            items[starts[*source]..starts[*source] + steps[*source]]
                                .iter()
                                .cloned()
                        })
                        .collect(),
                )
            }
            Value::Many(items) if GROUPS.contains(&key) && items.len() == old + 2 => {
                let mut groups = vec![items[0].clone()];
                groups.extend(sources.iter().map(|source| items[source + 1].clone()));
                groups.push(items[old + 1].clone());
                Value::Many(groups)
            }
            Value::One(text) if FILAMENT_NUMBERS.contains(&key) => {
                match text.trim().parse::<usize>() {
                    Ok(0) | Err(_) => value.clone(),
                    Ok(at) => match number(at) {
                        0 if NEVER_DEFAULT.contains(&key) => Value::One("1".to_owned()),
                        new => Value::One(new.to_string()),
                    },
                }
            }
            // A list of one, where a project of one filament may write a
            // filament's option as a single value.
            Value::One(text) if is_per_filament(key) && old == 1 && sources.len() != 1 => {
                Value::Many(vec![text.clone(); sources.len()])
            }
            _ => value.clone(),
        };
        out.insert(key, laid);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(json: &str) -> Settings {
        Settings::from_json(json).unwrap()
    }

    #[test]
    fn a_filament_added_takes_the_last_ones_entries_and_one_taken_away_takes_its_own() {
        let three = settings(
            r##"{"filament_settings_id": ["A", "B", "C"], "nozzle_temperature": ["200", "210", "220"],
                "filament_colour": ["#111111", "#222222", "#333333"], "nozzle_diameter": ["0.4", "0.4", "0.4"],
                "different_settings_to_system": ["p", "a", "b", "c", "m"], "support_filament": "3",
                "wall_filament": "2", "ironing_filament": "2"}"##,
        );
        assert_eq!(count(&three), 3);
        // Filament 2 taken away: 3 becomes 2, what named 2 names none, or the
        // first where the reference reads no 0.
        let renumber = |at: usize| match at {
            2 => 0,
            3 => 2,
            other => other,
        };
        let two = reslot(&three, &[0, 2], renumber);
        assert_eq!(two.texts("filament_settings_id").unwrap(), ["A", "C"]);
        assert_eq!(two.texts("nozzle_temperature").unwrap(), ["200", "220"]);
        assert_eq!(
            two.texts("filament_colour").unwrap(),
            ["#111111", "#333333"]
        );
        // The printer's lists are the printer's.
        assert_eq!(two.texts("nozzle_diameter").unwrap(), ["0.4", "0.4", "0.4"]);
        assert_eq!(
            two.texts("different_settings_to_system").unwrap(),
            ["p", "a", "c", "m"]
        );
        assert_eq!(two.text("support_filament"), Some("2"));
        assert_eq!(two.text("wall_filament"), Some("1"));
        assert_eq!(two.text("ironing_filament"), Some("0"));
        // One added: the last again.
        let four = reslot(&three, &[0, 1, 2, 2], |at| at);
        assert_eq!(
            four.texts("nozzle_temperature").unwrap(),
            ["200", "210", "220", "220"]
        );
        assert_eq!(count(&four), 4);
    }

    #[test]
    fn a_filaments_run_of_flow_variants_goes_with_it() {
        let packed = settings(
            r#"{"filament_settings_id": ["A", "B"], "filament_flow_step_size": ["2", "1"],
                "nozzle_temperature": ["220", "230", "240"],
                "filament_flow_support": ["standard", "high_flow", "standard"]}"#,
        );
        let swapped = reslot(&packed, &[1, 0, 0], |at| at);
        assert_eq!(
            swapped.texts("nozzle_temperature").unwrap(),
            ["240", "220", "230", "220", "230"]
        );
        assert_eq!(
            swapped.texts("filament_flow_step_size").unwrap(),
            ["1", "2", "2"]
        );
        assert_eq!(
            swapped.texts("filament_settings_id").unwrap(),
            ["B", "A", "A"]
        );
    }

    /// A project of Bambu Studio's: a filament added or taken away takes its
    /// values for every kind of nozzle with it, and the list still says
    /// whose each is.
    #[test]
    fn a_bambu_projects_filaments_move_with_their_values_for_each_nozzle() {
        let packed = settings(
            r#"{"filament_settings_id": ["A", "B"], "filament_self_index": ["1", "1", "1", "2", "2"],
                "filament_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                    "Direct Drive E3D High Flow", "Direct Drive Standard", "Direct Drive High Flow"],
                "filament_max_volumetric_speed": ["21", "40", "22", "12", "15"],
                "filament_type": ["PLA", "PETG"], "flush_volumes_vector": ["1", "2", "3", "4", "5"]}"#,
        );
        let of = |settings: &Settings, key: &str| settings.texts(key).unwrap().to_vec();
        let second = reslot(&packed, &[1], |at| at);
        assert_eq!(of(&second, "filament_max_volumetric_speed"), ["12", "15"]);
        assert_eq!(of(&second, "filament_self_index"), ["1", "1"]);
        assert_eq!(of(&second, "filament_type"), ["PETG"]);
        assert_eq!(of(&second, "flush_volumes_vector").len(), 5);
        let three = reslot(&packed, &[0, 1, 1], |at| at);
        assert_eq!(
            of(&three, "filament_max_volumetric_speed"),
            ["21", "40", "22", "12", "15", "12", "15"]
        );
        assert_eq!(
            of(&three, "filament_self_index"),
            ["1", "1", "1", "2", "2", "3", "3"]
        );
    }
}
