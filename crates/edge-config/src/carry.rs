//! The process settings that go along to another printer (PresetBundle.hpp
//! `PrintSettingsCarry`, PresetBundle.cpp `carry_print_settings`).
//!
//! On a change of printer the process preset is matched to the new one; the
//! settings the project printed with are then set over it, each of them as
//! if by hand. What belongs to the machine and not to the way a part is
//! printed stays the new preset's: its prime tower, its idle tools, the
//! words of its firmware; the accelerations and the travel where the model
//! is another; line widths, layer heights and what is tuned to them where a
//! nozzle is of another size.

use std::collections::BTreeMap;

use crate::{
    Kind, Settings, Value, preset_options, reference_defaults, user,
    variants::{PER_NOZZLE_PROCESS_KEYS, PRINT_WIDE_PROCESS_KEYS, place_sizes},
};

/// `s_print_carry_printer_coupled_keys`; those that start with `wipe_tower_`
/// or `prime_tower_` besides.
const PRINTERS_OWN: [&str; 54] = [
    "inherits",
    "compatible_printers",
    "compatible_printers_condition",
    "compatible_prints",
    "compatible_prints_condition",
    "notes",
    "print_extruder_id",
    "print_extruder_variant",
    "process_flow_support",
    "ooze_prevention",
    "standby_temperature_delta",
    "preheat_time",
    "preheat_steps",
    "delta_temperature",
    "elefant_foot_compensation",
    "elefant_foot_compensation_layers",
    "elefant_foot_layers_density",
    "xy_contour_compensation",
    "xy_hole_compensation",
    "enable_prime_tower",
    "prime_volume",
    "prime_volume_mode",
    "preload_all_filaments",
    "enable_tower_interface_features",
    "local_z_wipe_tower_purge_lines",
    "wiping_volumes_extruders",
    "single_extruder_multi_material_priming",
    "flush_into_infill",
    "flush_into_objects",
    "flush_into_support",
    "toolchange_ordering",
    "toolchange_cyclic_order",
    "toolchange_cyclic_first_layer",
    "timelapse_type",
    "exclude_object",
    "exclude_object_tolerance",
    "gcode_label_objects",
    "enable_arc_fitting",
    "gcode_add_line_number",
    "gcode_comments",
    "filename_format",
    "post_process",
    "default_jerk",
    "outer_wall_jerk",
    "inner_wall_jerk",
    "infill_jerk",
    "top_surface_jerk",
    "initial_layer_jerk",
    "travel_jerk",
    "first_layer_travel_jerk",
    "default_junction_deviation",
    "accel_to_decel_enable",
    "accel_to_decel_factor",
    "calib_flowrate_topinfill_special_order",
];

/// `s_print_carry_nozzle_geometry_keys`; those that end in `line_width`
/// besides.
const NOZZLES_OWN: [&str; 12] = [
    "layer_height",
    "initial_layer_print_height",
    "support_top_z_distance",
    "support_bottom_z_distance",
    "raft_contact_distance",
    "infill_combination_max_layer_height",
    "zaa_min_z",
    "ironing_spacing",
    "support_ironing_spacing",
    "seam_gap",
    "wipe_inward_distance",
    "tree_support_tip_diameter",
];

/// Off in every preset shipped: on, it follows the person to every printer;
/// off, it leaves a printer's own preset alone (`print_carry_is_opt_in`).
const CHOSEN_ON: &str = "overhang_ramp_acceleration";

/// `print_carry_is_printer_coupled`.
pub fn is_printers_own(key: &str) -> bool {
    PRINTERS_OWN.contains(&key) || key.starts_with("wipe_tower_") || key.starts_with("prime_tower_")
}

/// `print_carry_is_motion_key`: goes along only within one printer model.
pub fn is_motion(key: &str) -> bool {
    (key.ends_with("_acceleration") && key != CHOSEN_ON)
        || [
            "travel_speed",
            "travel_speed_z",
            "initial_layer_travel_speed",
            "travel_jerk",
            "first_layer_travel_jerk",
        ]
        .contains(&key)
}

/// `print_carry_is_nozzle_geometry`.
pub fn is_nozzles_own(key: &str) -> bool {
    NOZZLES_OWN.contains(&key) || key.ends_with("line_width")
}

/// Every nozzle of both printers has one size
/// (`print_carry_same_nozzle_size`); no nozzles never match.
pub fn same_nozzle_size(old: &[f64], new: &[f64]) -> bool {
    match (old.first(), new.first()) {
        (Some(first), Some(_)) => old.iter().chain(new).all(|own| (own - first).abs() <= 1e-6),
        _ => false,
    }
}

/// A setting, or the reference's default where a preset names none.
fn held<'a>(settings: &'a Settings, key: &str) -> Option<&'a Value> {
    settings.get(key).or_else(|| reference_defaults().get(key))
}

/// The first text of it.
fn first<'a>(settings: &'a Settings, key: &str) -> &'a str {
    match held(settings, key) {
        Some(Value::One(text)) => text.trim(),
        Some(Value::Many(items)) => items.first().map_or("", |text| text.trim()),
        None => "",
    }
}

/// Whether its values are told apart by the nozzle's flow
/// (PrintConfig.cpp `process_flow_variant_options`).
fn by_flow(key: &str) -> bool {
    PER_NOZZLE_PROCESS_KEYS.contains(&key) || PRINT_WIDE_PROCESS_KEYS.contains(&key)
}

/// Where a list of a preset holds which nozzle's and flow's value: "extruder
/// | variant" by entry, empty where its length follows no layout; and
/// whether that was only taken for granted (`print_carry_variant_labels`).
fn labels(process: &Settings, key: &str, size: usize) -> (Vec<String>, bool) {
    let variants = process.texts("print_extruder_variant").unwrap_or_default();
    let ids = process.texts("print_extruder_id").unwrap_or_default();
    if variants.len() == size && size > 0 && (size > 1 || !by_flow(key)) {
        let named = variants
            .iter()
            .enumerate()
            .map(|(at, variant)| format!("{}|{variant}", ids.get(at).map_or("1", |id| id.trim())));
        return (named.collect(), false);
    }
    if !by_flow(key) {
        return (Vec::new(), false);
    }
    let flows = process.texts("process_flow_support").unwrap_or_default();
    let flows: Vec<&str> = match flows {
        [] => vec!["standard"],
        flows => flows.iter().map(String::as_str).collect(),
    };
    if flows.len() == size {
        let named = flows.iter().map(|flow| match *flow {
            "high_flow" => "1|Direct Drive High Flow".to_owned(),
            "standard" => "1|Direct Drive Standard".to_owned(),
            other => format!("1|{other}"),
        });
        return (named.collect(), false);
    }
    // The first is the standard flow's whatever the length.
    let named = (0..size).map(|at| match at {
        0 => "1|Direct Drive Standard".to_owned(),
        at => format!("?|{at}"),
    });
    (named.collect(), size > 0)
}

fn items(value: &Value) -> Vec<String> {
    match value {
        Value::One(text) => vec![text.clone()],
        Value::Many(items) => items.clone(),
    }
}

/// A list where the setting is one, a single value where it is one.
fn like(value: &Value, items: Vec<String>) -> Value {
    match (value, items.as_slice()) {
        (Value::One(_), [one]) => Value::One(one.clone()),
        _ => Value::Many(items),
    }
}

fn above_none(text: &str) -> bool {
    let text = text.trim().trim_end_matches('%');
    text.parse().is_ok_and(|own: f64| own > 0.0)
}

fn number(settings: &Settings, key: &str) -> f64 {
    let text = first(settings, key).trim_end_matches('%');
    text.parse().unwrap_or(0.0)
}

fn on(settings: &Settings, key: &str) -> bool {
    first(settings, key) == "1"
}

fn is(settings: &Settings, key: &str, one_of: &[&str]) -> bool {
    one_of.contains(&first(settings, key))
}

/// The patterns whose lines may be drawn as several
/// (`print_carry_multiline_pattern`).
const MULTILINE: [&str; 16] = [
    "gyroid",
    "grid",
    "rectilinear",
    "tpmsd",
    "tpmsfk",
    "crosshatch",
    "honeycomb",
    "lateral-lattice",
    "lateral-honeycomb",
    "cubic",
    "tri-hexagon",
    "alignedrectilinear",
    "lightning",
    "3dhoneycomb",
    "adaptivecubic",
    "supportcubic",
];

/// A combination the settings page changes or asks about as soon as it is
/// shown (`print_carry_conflicts`): what makes it, and the settings given
/// back to the new preset, one after another, until it holds no more.
struct Conflict {
    give_back: &'static [&'static str],
    broken: fn(&Settings, &Settings) -> bool,
}

const CONFLICTS: [Conflict; 11] = [
    // The support's style is not one of its type's.
    Conflict {
        give_back: &["support_style", "support_type"],
        broken: |process, _| {
            let tree = first(process, "support_type").starts_with("tree");
            let of_type: &[&str] = match tree {
                true => &[
                    "default",
                    "tree_slim",
                    "tree_strong",
                    "tree_hybrid",
                    "tree_organic",
                    "organic",
                ],
                false => &["default", "grid", "snug"],
            };
            on(process, "enable_support") && !is(process, "support_style", of_type)
        },
    },
    // What a vase needs.
    Conflict {
        give_back: &["spiral_mode", "stabilizer_supports", "support_fins"],
        broken: |process, _| {
            on(process, "spiral_mode")
                && !(number(process, "wall_loops") == 1.0
                    && number(process, "top_shell_layers") == 0.0
                    && number(process, "sparse_infill_density") == 0.0
                    && !on(process, "enable_support")
                    && number(process, "enforce_support_layers") == 0.0
                    && !on(process, "detect_thin_wall")
                    && !on(process, "overhang_reverse")
                    && is(process, "stabilizer_supports", &["off"])
                    && is(process, "support_fins", &["off"])
                    && is(process, "wall_direction", &["auto"])
                    && is(process, "timelapse_type", &["0"]))
        },
    },
    Conflict {
        give_back: &["alternate_extra_wall", "ensure_vertical_shell_thickness"],
        broken: |process, _| {
            on(process, "alternate_extra_wall")
                && is(process, "ensure_vertical_shell_thickness", &["ensure_all"])
        },
    },
    // A scarf seam that starts no lower than the layer is high.
    Conflict {
        give_back: &["seam_slope_start_height", "seam_slope_type"],
        broken: |process, _| {
            let layer = number(process, "layer_height");
            let start = number(process, "seam_slope_start_height");
            let share = first(process, "seam_slope_start_height").ends_with('%');
            let start = if share { start / 100.0 * layer } else { start };
            !is(process, "seam_slope_type", &["none"]) && start >= layer
        },
    },
    Conflict {
        give_back: &["infill_lock_depth", "skin_infill_depth"],
        broken: |process, _| {
            number(process, "infill_lock_depth") > number(process, "skin_infill_depth")
        },
    },
    Conflict {
        give_back: &["offset_layers"],
        broken: |process, _| {
            let heights =
                ["initial_layer_print_height", "layer_height"].map(|key| number(process, key));
            let same_width = match (
                held(process, "top_surface_line_width"),
                held(process, "outer_wall_line_width"),
            ) {
                (Some(top), Some(outer)) => user::same(top, outer),
                _ => true,
            };
            on(process, "offset_layers")
                && ((heights[0] - heights[1]).abs() > 1e-4
                    || !same_width
                    || on(process, "spiral_mode"))
        },
    },
    Conflict {
        give_back: &["fuzzy_skin_mode", "wall_generator"],
        broken: |process, _| {
            !is(process, "fuzzy_skin_mode", &["displacement"])
                && !is(process, "wall_generator", &["arachne"])
        },
    },
    Conflict {
        give_back: &["layer_height"],
        broken: |process, printer| {
            let most = number(printer, "max_layer_height");
            most > 0.2 && number(process, "layer_height") > most + 1e-4
        },
    },
    Conflict {
        give_back: &["fill_multiline", "sparse_infill_pattern"],
        broken: |process, _| {
            number(process, "fill_multiline") != 1.0
                && !is(process, "sparse_infill_pattern", &MULTILINE)
        },
    },
    Conflict {
        give_back: &[
            "overhang_reverse_threshold",
            "overhang_reverse_internal_only",
        ],
        broken: |process, _| {
            on(process, "overhang_reverse_internal_only")
                && !(first(process, "overhang_reverse_threshold").strip_suffix('%'))
                    .is_some_and(|share| share.trim().parse() == Ok(0.0))
        },
    },
    // Smoothing the extrusion rate turns arcs off.
    Conflict {
        give_back: &["max_volumetric_extrusion_rate_slope"],
        broken: |process, _| {
            let smooths = held(process, "max_volumetric_extrusion_rate_slope");
            on(process, "enable_arc_fitting")
                && smooths.is_some_and(|own| items(own).iter().any(|own| above_none(own)))
        },
    },
];

/// What goes along ([`carry`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    /// The settings that change what the new preset says, with their values.
    pub set: BTreeMap<String, Value>,
    /// Those that would have made a combination the page rewrites, given
    /// back to the new preset: the value they had. They go along to the
    /// printer after this one, where they fit again
    /// (`m_print_carry_deferred`).
    pub put_off: BTreeMap<String, Value>,
}

/// The process settings of `from`, the process the project was on with all
/// that is set over it, that go along onto `to`, the new printer's process
/// preset (`carry_print_settings`). Both hold every setting of a process.
/// `printer` is the new printer's; `same_size` and `same_model` say whether
/// all nozzles are of one size and the printers of one model.
pub fn carry(
    from: &Settings,
    to: &Settings,
    printer: &Settings,
    same_size: bool,
    same_model: bool,
) -> Carried {
    let mut now = to.clone();
    let mut out = Carried::default();
    for key in preset_options(Kind::Process) {
        let (Some(old), Some(new)) = (held(from, key), held(to, key)) else {
            continue;
        };
        if user::same(old, new)
            || is_printers_own(key)
            || (!same_model && is_motion(key))
            || (!same_size && is_nozzles_own(key))
        {
            continue;
        }
        let (theirs, ours) = (items(old), items(new));
        let chosen_on = key == CHOSEN_ON;
        if chosen_on && !theirs.iter().any(|own| above_none(own)) {
            continue;
        }
        let ((mut from_names, from_guessed), (mut to_names, to_guessed)) =
            (labels(from, key, theirs.len()), labels(to, key, ours.len()));
        // Not as the reference, which has no size in its labels: between
        // two processes by nozzle size, each size's own.
        if let (Some(old), Some(new)) = (place_sizes(from), place_sizes(to))
            && old.len() == from_names.len()
            && new.len() == to_names.len()
        {
            for (names, sizes) in [(&mut from_names, old), (&mut to_names, new)] {
                for (name, size) in names.iter_mut().zip(sizes) {
                    name.push_str(&format!(" {size}"));
                }
            }
        }
        // One value of a setting that is no list has no place to be told by.
        let single = !by_flow(key) && theirs.len() == 1 && ours.len() == 1;
        let as_it_is = single
            || from_names.is_empty()
            || to_names.is_empty()
            || from_names == to_names
            || ((from_guessed || to_guessed) && theirs.len() == ours.len());
        let value = if as_it_is {
            // As many as the printer has nozzles, and no layout known: the
            // new preset's.
            if theirs.len() != ours.len() {
                continue;
            }
            like(new, theirs)
        } else {
            // Entry by entry: the same nozzle's and flow's first, then the
            // same flow's on any nozzle; one the old printer had none of
            // stays the new preset's.
            let mut value = ours;
            for (own, name) in value.iter_mut().zip(&to_names) {
                let flow = |name: &str| name.split_once('|').map(|(_, flow)| flow.to_owned());
                let found = (!name.starts_with('?')).then(|| {
                    (from_names.iter().position(|theirs| theirs == name)).or_else(|| {
                        from_names
                            .iter()
                            .position(|theirs| flow(theirs) == flow(name))
                    })
                });
                match found.flatten() {
                    Some(at) => own.clone_from(&theirs[at]),
                    // On for a flow the old printer had none of as well.
                    None if chosen_on => own.clone_from(&theirs[0]),
                    None => {}
                }
            }
            like(new, value)
        };
        if !user::same(&value, new) {
            now.insert(key, value.clone());
            out.set.insert(key.to_owned(), value);
        }
    }
    // Never a combination the settings page would rewrite or ask about.
    for _ in 0..3 {
        let mut given_back = false;
        for conflict in &CONFLICTS {
            if !(conflict.broken)(&now, printer) || (conflict.broken)(to, printer) {
                continue;
            }
            for key in conflict.give_back {
                let (Some(_), Some(new)) = (out.set.remove(*key), held(to, key)) else {
                    continue;
                };
                now.insert(*key, new.clone());
                if let Some(old) = held(from, key) {
                    out.put_off.insert((*key).to_owned(), old.clone());
                }
                given_back = true;
                if !(conflict.broken)(&now, printer) {
                    break;
                }
            }
        }
        if !given_back {
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "carry/tests.rs"]
mod tests;
