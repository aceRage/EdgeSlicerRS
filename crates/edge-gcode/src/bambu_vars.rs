//! The names Bambu Studio 2.x machine templates use that are worked out
//! rather than set, as the reference gives them to the start G-code and
//! keeps them for the rest of the print (GCode.cpp `_do_export`, the
//! "Ultra: publish BambuStudio 2.x placeholder vars" block, and
//! `bambu_flush_placeholders`). The Bambu Lab A2L, H2S and P2S start
//! G-codes cannot be filled without them.

use edge_template::{Value, Variables};

/// The flush placeholders: for each filament the volumetric speed it is
/// flushed at (`filament_flush_volumetric_speed`, its
/// `filament_max_volumetric_speed` where 0) and the temperature
/// (`filament_flush_temp`, or `filament_flush_temp_fast` with
/// `prime_volume_mode` fast on a printer with
/// `support_fast_purge_mode`; the top of its recommended range,
/// `nozzle_temperature_range_high`, where 0). The four lists are one
/// entry per filament here already, at each filament's flow variant
/// (`edge_config::variants`); an entry that is not a number (`nil`) reads
/// as the setting's default, 0, as in the reference's
/// `filament_variant_value`.
pub(crate) fn flush(variables: &mut Variables, filaments: usize) {
    let is = |name: &str, what: [&str; 2]| {
        (variables.value(name)).is_some_and(|value| what.contains(&value.to_string().trim()))
    };
    let fast =
        is("prime_volume_mode", ["Fast", "2"]) && is("support_fast_purge_mode", ["1", "true"]);
    // A filament's entry, the first past the list's end (`get_at`).
    let at = |variables: &Variables, name: &str, filament: usize| -> f64 {
        let value = match variables.list(name) {
            Some(list) => list.get(filament).or(list.first()).cloned(),
            None => variables.value(name),
        };
        value
            .and_then(|value| value.to_string().trim().parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    };
    let mut speeds = Vec::with_capacity(filaments);
    let mut temperatures = Vec::with_capacity(filaments);
    for filament in 0..filaments {
        let mut speed = at(variables, "filament_flush_volumetric_speed", filament);
        if speed <= 0.0 {
            speed = at(variables, "filament_max_volumetric_speed", filament);
        }
        speeds.push(Value::Float(speed));
        let key = if fast {
            "filament_flush_temp_fast"
        } else {
            "filament_flush_temp"
        };
        // An integer setting: a fraction is cut off, as the reference
        // reads `ConfigOptionInts`.
        let mut temperature = at(variables, key, filament) as i64;
        if temperature == 0 {
            temperature = at(variables, "nozzle_temperature_range_high", filament) as i64;
        }
        temperatures.push(Value::Int(temperature));
    }
    variables.set_list("flush_volumetric_speeds", speeds);
    variables.set_list("flush_temperatures", temperatures);
}

/// The flow each filament has in the templates where its
/// `filament_max_volumetric_speed` is 0, no limit: what its outer wall takes
/// (`walls`, one a filament). An entry no filament prints with has the
/// first's (GCode.cpp `_do_export`, `m_no_limit_flow`,
/// aceRage/EdgeSlicer#1800). The settings at the file's end keep the 0.
pub(crate) fn without_limit(variables: &mut Variables, walls: &[f64], first: usize) {
    const KEY: &str = "filament_max_volumetric_speed";
    let Some(limits) = variables.list(KEY).map(<[Value]>::to_vec) else {
        return;
    };
    let limited =
        |value: &Value| (value.to_string().trim().parse::<f64>()).is_ok_and(|limit| limit > 0.0);
    if (0..walls.len()).all(|own| limits.get(own).or(limits.first()).is_none_or(limited)) {
        return;
    }
    let of_first = walls.get(first).copied().unwrap_or(0.0);
    let filled = (limits.into_iter().enumerate())
        .map(|(own, limit)| match limited(&limit) {
            true => limit,
            false => Value::Float(walls.get(own).copied().unwrap_or(of_first)),
        })
        .collect();
    variables.set_list(KEY, filled);
}

/// What the reference gives the templates of a printer of one nozzle for
/// the names Bambu Studio works out from its filament grouping and its own
/// checks (GCode.cpp `_do_export`). Several are fixed values there, which
/// are kept: `hold_chamber_temp_for_flat_print` false, of which a note
/// says so where a template uses it ([`FIXED`]), and the prime tower
/// interface and wipe-avoid ones off. Two more are fixed there and worked
/// out here ([`of_the_print`]). The timelapse
/// spot Bambu Studio picks (`has_timelapse_safe_pos`, `timelapse_pos_x`,
/// `timelapse_pos_y`) is given to `time_lapse_gcode` alone
/// (`timelapse::photos`), so that another template which uses it is
/// refused; and `clear_to_x0` too printing object by object.
pub(crate) fn single_nozzle(
    variables: &mut Variables,
    filaments: usize,
    first: usize,
    used: &[usize],
    by_layer: bool,
) {
    let nozzles = variables
        .list("nozzle_diameter")
        .map_or(1, <[Value]>::len)
        .max(1);
    let filaments = filaments.max(1);
    let first = first as i64;
    let int = Value::Int;
    if by_layer {
        variables.set("clear_to_x0", Value::Bool(true));
    }
    // Every filament on the one nozzle; with more, as the settings have it.
    if nozzles == 1 {
        variables.set_list("filament_map", vec![int(1); filaments]);
    }
    let vendors = variables.list("filament_vendor").unwrap_or(&[]);
    let all_bambu = used.iter().all(|filament| {
        vendors
            .get(*filament)
            .is_none_or(|vendor| vendor.to_string().contains("Bambu"))
    });
    variables.set("is_all_bbl_filament", Value::Bool(all_bambu));
    for name in FIXED
        .iter()
        .chain(["is_prime_tower_interface", "wipe_avoid_perimeter"].iter())
    {
        variables.set(*name, Value::Bool(false));
    }
    // The printer's own setting, off where it has none (PrintConfig.cpp).
    if variables.value("cooling_filter_enabled").is_none() {
        variables.set("cooling_filter_enabled", Value::Bool(false));
    }
    variables.set("filament_tower_interface_purge_volume", Value::Float(0.0));
    variables.set("filament_tower_interface_print_temp", int(0));
    variables.set("wipe_avoid_pos_x", Value::Float(0.0));
    // Per nozzle: each one's diameter and volume type (the type's number).
    let diameters: Vec<Value> = variables.list("nozzle_diameter").map_or_else(
        || vec![Value::Float(0.4)],
        |list| {
            list.iter()
                .map(|value| Value::text(value.to_string()))
                .collect()
        },
    );
    variables.set_list("nozzle_diameter_at_nozzle_id", diameters);
    let volume_types = (0..nozzles)
        .map(|nozzle| {
            variables
                .list("nozzle_volume_type")
                .and_then(|list| list.get(nozzle))
                .and_then(|value| value.to_string().trim().parse::<i64>().ok())
                .map_or(int(0), int)
        })
        .collect();
    variables.set_list("nozzle_volume_types", volume_types);
    for name in [
        "current_nozzle_id",
        "next_nozzle_id",
        "initial_nozzle_id",
        "initial_no_support_nozzle_id",
        "curr_physical_extruder_id",
        "most_used_physical_extruder_id",
    ] {
        variables.set(name, int(0));
    }
    variables.set("new_extruder_retracted_length", Value::Float(0.0));
    variables.set("initial_no_support_filament_id", int(first));
    variables.set("initial_filament_id", int(first));
    for name in [
        "initial_no_support_hotend",
        "initial_hotend",
        "current_hotend",
        "next_hotend",
    ] {
        variables.set(name, int(-1));
    }
    variables.set("farthest_point_timelapse_enabled", Value::Bool(false));
    variables.set("timelapse_inline_photo", Value::Bool(false));
    variables.set_list("first_filaments", vec![int(first); nozzles]);
    variables.set_list("first_non_support_filaments", vec![int(first); nozzles]);
    variables.set_list("first_non_support_hotend", vec![int(-1); nozzles]);
    variables.set("wipe_tower_center_pos_valid", Value::Bool(false));
    variables.set("wipe_tower_center_pos_x", Value::Float(0.0));
    variables.set("wipe_tower_center_pos_y", Value::Float(0.0));
    // The change G-code's own are set at each change; these stand until then.
    if !variables.contains("current_filament_id") {
        variables.set("current_filament_id", int(0));
    }
    if !variables.contains("next_filament_id") {
        variables.set("next_filament_id", int(0));
    }
    // The chamber fan at full.
    variables.set("max_additional_fan", int(100));
    // The auxiliary fan's closed layers, those of the part fan where they
    // are negative (`aux_fan_initial_layers`); its ramp's other settings
    // are the filaments' own.
    let number = |name: &str, filament: usize, default: i64| {
        let value = match variables.list(name) {
            Some(list) => list.get(filament).or(list.first()).cloned(),
            None => variables.value(name),
        };
        value
            .and_then(|value| value.to_string().trim().parse::<i64>().ok())
            .unwrap_or(default)
    };
    let closed = (0..filaments)
        .map(
            |filament| match number("close_additional_fan_first_x_layers", filament, -1) {
                own @ 0.. => int(own),
                _ => int(number("close_fan_the_first_x_layers", filament, 1)),
            },
        )
        .collect();
    variables.set_list("close_additional_fan_first_x_layers", closed);
}

/// What a Bambu start G-code asks of the print itself: how tall it is
/// (`max_print_z`), by which the H2, P2S, X2D and H3C look for something in
/// the bed's way under it where it goes down 145 mm or more (`G3811`), and
/// whether a TPU is printed on the bed (`has_tpu_in_first_layer`), for
/// which the bed is measured another way (`G29.20 A3`, `G29 A1`). The
/// reference always gives 0 and false (GCode.cpp `_do_export`), so that its
/// files never look under the bed: that is not copied.
pub(crate) fn of_the_print(variables: &mut Variables, top: f64, on_bed: &[usize]) {
    let kinds = variables.list("filament_type").unwrap_or(&[]);
    // "TPU", and its kinds ("TPU-AMS").
    let tpu = on_bed.iter().any(|filament| {
        (kinds.get(*filament).or(kinds.first()))
            .is_some_and(|kind| kind.to_string().trim().starts_with("TPU"))
    });
    variables.set("has_tpu_in_first_layer", Value::Bool(tpu));
    // Without what adding up the layers leaves behind the micrometre.
    let top = (top * 1000.0).round() / 1000.0;
    variables.set("max_print_z", Value::Float(top));
}

/// The names the reference gives a fixed value where Bambu Studio works
/// one out: a template that uses one gets a note ([`fixed_note`]).
pub(crate) const FIXED: [&str; 1] = ["hold_chamber_temp_for_flat_print"];

/// A note naming the fixed values of [`single_nozzle`] the printer's
/// start G-code uses, None where it uses none.
pub(crate) fn fixed_note(settings: &edge_config::Settings) -> Option<String> {
    let start = settings
        .texts("machine_start_gcode")
        .and_then(|texts| texts.first())?;
    let used: Vec<String> = FIXED
        .iter()
        .map(|name| format!("{name} false"))
        .filter(|named| start.contains(named.split(' ').next().unwrap_or_default()))
        .collect();
    (!used.is_empty()).then(|| {
        format!(
            "machine_start_gcode: {} as the reference gives them; Bambu Studio works them out",
            used.join(", ")
        )
    })
}

/// Whether the reference works out a filament grouping for the print
/// (ToolOrdering.cpp `reorder_extruders_for_minimum_flush_volume`, gated
/// on PrintConfig.cpp `support_different_extruders`): a printer of one or
/// two extruders whose `extruder_variant_list` names more than one
/// variant (the H2S, P2S and two-nozzle Bambu Lab printers), unless a
/// printer of one extruder prints more than one object one after another
/// (one whose rack hotends count as extruders is grouped then too);
/// on two the reference groups those by the plate's own map (GCode.cpp
/// `_do_export`, `group_by_plate_map`). Such a print's file
/// marks its first filament after the start G-code (`;VT<filament> H-1`,
/// GCode.cpp `_do_export`; H is -1 with no nozzle rack).
pub(crate) fn nozzle_grouping(variables: &Variables, objects_in_turn: usize) -> bool {
    let extruders = variables.list("nozzle_diameter").map_or(0, <[Value]>::len);
    let by_object = variables
        .value("print_sequence")
        .is_some_and(|sequence| sequence.to_string() == "by object");
    if extruders == 0 || extruders > 2 || (by_object && objects_in_turn > 1 && extruders < 2) {
        return false;
    }
    let mut variants: Vec<String> = variables
        .list("extruder_variant_list")
        .unwrap_or(&[])
        .iter()
        .take(extruders)
        .flat_map(|list| {
            list.to_string()
                .split(',')
                .filter(|variant| !variant.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    variants.sort();
    variants.dedup();
    variants.len() > 1
}

/// `filament_cooling_before_tower` for a change on Bambu's tower, a value for
/// each of `filaments`: with what a filament switcher adds where the tower
/// heats the nozzle back up, else none (GCode.cpp `append_tcr`,
/// `bambu_flush_placeholders`).
pub(crate) fn cooling_before_tower(
    variables: &Variables,
    filaments: usize,
    reheats: bool,
) -> Vec<Value> {
    const KEY: &str = "filament_cooling_before_tower";
    let texts = |key: &str| -> Vec<String> {
        let list = variables.list(key).unwrap_or_default();
        list.iter().map(Value::to_string).collect()
    };
    let (kinds, lists) = (texts("extruder_type"), texts("extruder_variant_list"));
    let switcher = (variables.value("has_filament_switcher"))
        .is_some_and(|value| ["1", "true"].contains(&value.to_string().trim()));
    let more = edge_config::variants::switcher_cooling(
        switcher,
        |key| match key {
            "extruder_type" => &kinds,
            _ => &lists,
        },
        variables.list("nozzle_diameter").map_or(1, <[Value]>::len),
    );
    let own = texts(KEY);
    let degrees = |filament: usize| {
        (own.get(filament).or(own.first()))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    };
    (0..filaments.max(own.len()))
        .map(|filament| {
            Value::Float(if reheats {
                degrees(filament) + more
            } else {
                0.0
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(values: &[&str]) -> Vec<Value> {
        values.iter().map(|text| Value::text(*text)).collect()
    }

    /// The flush placeholders as the reference works them out: the
    /// filament's own value, its maximum volumetric speed or the top of its
    /// temperature range where that is 0 (or `nil`), the fast temperature
    /// with `prime_volume_mode` Fast.
    #[test]
    fn a_switcher_on_two_kinds_of_drive_cools_ten_degrees_more_before_the_tower() {
        let texts = |items: &[&str]| {
            items
                .iter()
                .map(|item| Value::Text((*item).into()))
                .collect()
        };
        let mut variables = Variables::default();
        variables.set_list("nozzle_diameter", texts(&["0.4", "0.4"]));
        variables.set_list("filament_cooling_before_tower", texts(&["5", "nil"]));
        variables.set("has_filament_switcher", Value::Text("1".into()));
        let cooling = |variables: &Variables, reheats| -> Vec<String> {
            let list = cooling_before_tower(variables, 2, reheats);
            list.iter().map(Value::to_string).collect()
        };
        assert_eq!(cooling(&variables, true), ["5", "0"]);
        variables.set_list("extruder_type", texts(&["Direct Drive", "Bowden"]));
        assert_eq!(cooling(&variables, true), ["15", "10"]);
        // Where the tower does not heat the nozzle back up nothing cools it.
        assert_eq!(cooling(&variables, false), ["0", "0"]);
        variables.set("has_filament_switcher", Value::Text("0".into()));
        assert_eq!(cooling(&variables, true), ["5", "0"]);
    }

    #[test]
    fn a_filament_without_a_flow_limit_gets_its_walls_flow() {
        let key = "filament_max_volumetric_speed";
        let mut variables = Variables::default();
        variables.set_list(key, texts(&["0", "12", "0"]));
        without_limit(&mut variables, &[9.5, 7.0], 1);
        let read = |variables: &Variables, name: &str| -> Vec<String> {
            (variables.list(name).unwrap().iter())
                .map(Value::to_string)
                .collect()
        };
        // The third is no filament's.
        assert_eq!(read(&variables, key), ["9.5", "12", "7"]);
        flush(&mut variables, 2);
        assert_eq!(read(&variables, "flush_volumetric_speeds"), ["9.5", "12"]);
        // With a limit each they stay as written.
        variables.set_list(key, texts(&["21", "12"]));
        without_limit(&mut variables, &[9.5, 7.0], 1);
        assert_eq!(read(&variables, key), ["21", "12"]);
    }

    #[test]
    fn flush_placeholders_fall_back_as_the_reference_does() {
        let mut variables = Variables::default();
        variables.set_list(
            "filament_flush_volumetric_speed",
            texts(&["0", "18", "nil"]),
        );
        variables.set_list(
            "filament_max_volumetric_speed",
            texts(&["21", "40", "12.5"]),
        );
        variables.set_list("filament_flush_temp", texts(&["0", "250", "nil"]));
        variables.set_list("filament_flush_temp_fast", texts(&["260", "0", "0"]));
        variables.set_list(
            "nozzle_temperature_range_high",
            texts(&["240", "270", "230"]),
        );
        flush(&mut variables, 3);
        fn read(variables: &Variables, name: &str) -> Vec<String> {
            variables
                .list(name)
                .unwrap()
                .iter()
                .map(Value::to_string)
                .collect()
        }
        assert_eq!(
            read(&variables, "flush_volumetric_speeds"),
            ["21", "18", "12.5"]
        );
        assert_eq!(
            read(&variables, "flush_temperatures"),
            ["240", "250", "230"]
        );
        // A template divides the speed as a decimal.
        assert_eq!(
            edge_template::expand("{flush_volumetric_speeds[0]/2}", &variables).unwrap(),
            "10.5"
        );
        variables.set("prime_volume_mode", Value::text("Fast"));
        variables.set("support_fast_purge_mode", Value::Bool(true));
        flush(&mut variables, 3);
        assert_eq!(
            read(&variables, "flush_temperatures"),
            ["260", "270", "230"]
        );
    }

    /// One nozzle: every filament on it, the first filament named as the
    /// first, the spots that need Bambu Studio's picker left out.
    #[test]
    fn one_nozzle_names() {
        let mut variables = Variables::default();
        variables.set_list("nozzle_diameter", texts(&["0.4"]));
        variables.set_list("filament_vendor", texts(&["Generic", "Bambu Lab"]));
        variables.set("print_sequence", Value::text("by layer"));
        single_nozzle(&mut variables, 2, 1, &[1], true);
        let expand =
            |variables: &Variables, text: &str| edge_template::expand(text, variables).unwrap();
        assert_eq!(
            expand(
                &variables,
                "{filament_map[1]} {initial_no_support_filament_id} {nozzle_diameter_at_nozzle_id[initial_nozzle_id]}"
            ),
            "1 1 0.4"
        );
        assert_eq!(
            expand(&variables, "{is_all_bbl_filament} {clear_to_x0}"),
            "true true"
        );
        assert!(edge_template::expand("{has_timelapse_safe_pos}", &variables).is_err());
        single_nozzle(&mut variables, 2, 0, &[0, 1], false);
        assert_eq!(expand(&variables, "{is_all_bbl_filament}"), "false");
    }

    /// The height and the TPU a Bambu start G-code asks about: one that is
    /// not on the bed does not count.
    #[test]
    fn the_prints_height_and_its_tpu() {
        let start = "{if max_print_z >= 145}G3811 Z{max_print_z}{endif}\
                     {if has_tpu_in_first_layer} A3{else} A4{endif}";
        let mut variables = Variables::default();
        variables.set_list("filament_type", texts(&["PLA", "TPU-AMS"]));
        for (top, on_bed, said) in [
            (20.0, [0].as_slice(), " A4"),
            (144.999, &[0, 1], " A3"),
            (0.2 + 724.0 * 0.2, &[0], "G3811 Z145 A4"),
            (210.28, &[1], "G3811 Z210.28 A3"),
        ] {
            of_the_print(&mut variables, top, on_bed);
            assert_eq!(edge_template::expand(start, &variables).unwrap(), said);
        }
    }

    /// The H2S and P2S list three extruder variants: the reference groups
    /// their filaments and marks the first; an X1 Carbon lists one.
    #[test]
    fn grouping_printers() {
        let mut variables = Variables::default();
        variables.set_list("nozzle_diameter", texts(&["0.4"]));
        variables.set_list(
            "extruder_variant_list",
            texts(&["Direct Drive Standard,Direct Drive High Flow"]),
        );
        assert!(nozzle_grouping(&variables, 1));
        variables.set("print_sequence", Value::text("by object"));
        assert!(nozzle_grouping(&variables, 1));
        assert!(!nozzle_grouping(&variables, 2));
        // Two nozzles: objects one after another are grouped by the
        // plate's own map, and marked.
        variables.set_list("nozzle_diameter", texts(&["0.4", "0.4"]));
        variables.set_list(
            "extruder_variant_list",
            texts(&["Direct Drive Standard", "Direct Drive High Flow"]),
        );
        assert!(nozzle_grouping(&variables, 2));
        variables.set_list("extruder_variant_list", texts(&["Direct Drive Standard"]));
        assert!(!nozzle_grouping(&variables, 1));
    }
}
/// Whether `key` is one of the bed-slinger mass model's two settings and
/// the printer models it: the reference lists them in the file's settings
/// only then (GCode.cpp, `dump_mass_model_keys`; the A2L sets both).
pub(crate) fn listed_mass_model(settings: &edge_config::Settings, key: &str) -> bool {
    const KEYS: [&str; 2] = ["machine_max_force_Y", "machine_bed_mass_Y"];
    KEYS.contains(&key)
        && KEYS.iter().any(|key| {
            settings
                .float(key)
                .ok()
                .flatten()
                .is_some_and(|value| value > 0.0)
        })
}

/// The Y acceleration a bed-slinger's motor can give the bed and the part
/// on it (GCode.cpp `mass_load_limited_machine_acceleration`, Bambu
/// Studio's): `machine_max_force_Y` (N) over `machine_bed_mass_Y` plus the
/// mass printed so far (g), at most the lowest `machine_max_acceleration_y`;
/// that lowest alone where either is unset (0) or nothing is printed yet.
/// In mm/s².
pub(crate) fn y_acceleration_limit(force: f64, bed_mass: f64, printed: f64, limit_y: f64) -> f64 {
    const EPSILON: f64 = 1e-4;
    if force > EPSILON && bed_mass > EPSILON && printed > EPSILON {
        // 1 N = 1e6 g mm/s².
        (force * 1e6 / (bed_mass + printed)).min(limit_y)
    } else {
        limit_y
    }
}

#[cfg(test)]
mod mass_tests {
    use super::y_acceleration_limit;

    #[test]
    fn the_y_limit_falls_as_the_part_grows() {
        // The A2L: 29 N over its 2700 g bed.
        assert_eq!(y_acceleration_limit(29.0, 2700.0, 0.0, 8000.0), 8000.0);
        assert_eq!(y_acceleration_limit(29.0, 2700.0, 900.0, 8000.0), 8000.0);
        let heavy = y_acceleration_limit(29.0, 2700.0, 1300.0, 8000.0);
        assert!((heavy - 29e6 / 4000.0).abs() < 1e-9);
        // Either setting unset: the machine's limit.
        assert_eq!(y_acceleration_limit(0.0, 2700.0, 1300.0, 8000.0), 8000.0);
        assert_eq!(y_acceleration_limit(29.0, 0.0, 1300.0, 8000.0), 8000.0);
    }
}

/// Where a layer reaches farthest from the camera, at the bed's origin
/// (GCode.cpp `compute_farthest_point`, Bambu Studio 2.8's): the point of
/// an outer wall farthest from it, or, with no outer wall on the layer,
/// of the sparse, solid and top fill and the support. None on a layer
/// with none of these. The first of equally far points.
pub(crate) fn farthest_point(parts: &[crate::Layer<'_>]) -> Option<edge_geom::Point2> {
    farthest_point_of(parts).map(|(point, _)| point)
}

/// [`farthest_point`] and the filament that prints it, the part's.
pub(crate) fn farthest_point_of(parts: &[crate::Layer<'_>]) -> Option<(edge_geom::Point2, usize)> {
    use edge_extrusion::Role;
    type Best = Option<(i128, edge_geom::Point2, usize)>;
    fn farther(best: &mut Best, point: edge_geom::Point2, filament: usize) {
        let squared = i128::from(point.x).pow(2) + i128::from(point.y).pow(2);
        if squared > 0 && best.is_none_or(|(most, _, _)| squared > most) {
            *best = Some((squared, point, filament));
        }
    }
    let mut walls = None;
    let mut rest = None;
    for part in parts {
        for wall in part
            .loops
            .iter()
            .filter(|wall| wall.role == Role::ExternalPerimeter)
        {
            for point in &wall.polygon.points {
                farther(&mut walls, *point, part.filament);
            }
        }
        let fill = part.paths.iter().filter(|path| {
            matches!(
                path.role,
                Role::SparseInfill | Role::SolidInfill | Role::TopSolidInfill
            )
        });
        let support = part
            .support
            .iter()
            .filter(|path| matches!(path.role, Role::Support | Role::SupportInterface));
        for path in fill.chain(support) {
            for point in &path.points {
                farther(&mut rest, *point, part.filament);
            }
        }
    }
    walls.or(rest).map(|(_, point, filament)| (point, filament))
}

/// Where Bambu's H2C change G-code is told the nozzle waits to heat
/// (`M620.14 X[wipe_tower_center_pos_x] Y[wipe_tower_center_pos_y]`): the
/// tower's box on the bed (its first layer, brim included), the bed's
/// (`printable_area`) and the bed every nozzle reaches (the extruders'
/// `extruder_printable_area` in common, else the bed), as GCode.cpp
/// `bambu_wipe_tower_plate_bbx` and `bambu_shared_printable_bbx` have them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeatingBoxes {
    tower: [f64; 4],
    bed: [f64; 4],
    shared: [f64; 4],
}

fn box_of(points: impl IntoIterator<Item = [f64; 2]>) -> Option<[f64; 4]> {
    points.into_iter().fold(None, |acc, [x, y]| {
        Some(match acc {
            None => [x, y, x, y],
            Some([a, b, c, d]) => [a.min(x), b.min(y), c.max(x), d.max(y)],
        })
    })
}

impl HeatingBoxes {
    pub(crate) fn new(variables: &Variables, tower: Option<[f64; 4]>) -> Option<Self> {
        let tower = tower?;
        let corners = (variables.list("printable_area").unwrap_or(&[]).iter()).filter_map(|v| {
            let text = v.to_string();
            let (x, y) = text.trim().split_once('x')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        });
        let bed = box_of(corners)?;
        let areas =
            crate::timelapse::areas_of(variables.list("extruder_printable_area").unwrap_or(&[]));
        let shared = if areas.len() > 1 {
            (areas.iter().filter_map(|area| box_of(area.iter().copied()))).fold(
                None,
                |acc: Option<[f64; 4]>, [a, b, c, d]| {
                    Some(match acc {
                        None => [a, b, c, d],
                        Some([e, f, g, h]) => [a.max(e), b.max(f), c.min(g), d.min(h)],
                    })
                },
            )?
        } else {
            bed
        };
        Some(Self { tower, bed, shared })
    }

    fn clamp_x(&self, x: f64) -> f64 {
        x.clamp(self.shared[0], self.shared[0].max(self.shared[2]))
    }

    /// At the print's start: 2 mm beside the tower on the side facing the
    /// bed's middle, at the tower's middle y (GCode.cpp
    /// `bambu_heating_stop_at_print_start`).
    pub(crate) fn at_start(&self) -> [f64; 2] {
        let [a, b, c, d] = self.tower;
        let (cx, cy) = ((a + c) / 2.0, (b + d) / 2.0);
        let x = if cx < (self.bed[0] + self.bed[2]) / 2.0 {
            c + 2.0
        } else {
            a - 2.0
        };
        [self.clamp_x(x), cy]
    }

    /// At a change on the tower: 2 mm out from where its purge starts,
    /// away from the tower's middle (`bambu_heating_stop_at_toolchange`).
    pub(crate) fn at_change(&self, start: [f64; 2]) -> [f64; 2] {
        let centre = (self.tower[0] + self.tower[2]) / 2.0;
        let x = start[0] + if start[0] < centre { -2.0 } else { 2.0 };
        [self.clamp_x(x), start[1]]
    }
}

#[cfg(test)]
mod heating_tests {
    use super::*;

    #[test]
    fn the_heating_point_is_beside_the_tower_inside_the_shared_bed() {
        let mut variables = Variables::default();
        let corners = ["0x0", "330x0", "330x320", "0x320"];
        variables.set_list(
            "printable_area",
            corners.iter().map(|c| Value::text(*c)).collect(),
        );
        variables.set_list(
            "extruder_printable_area",
            vec![
                Value::text("0x0,325x0,325x320,0x320"),
                Value::text("25x0,330x0,330x320,25x320"),
            ],
        );
        assert!(HeatingBoxes::new(&variables, None).is_none());
        // A tower left of the middle: 2 mm right of it, at its middle y
        // (measured: work/tower/h2c, h2c_two_12 prints M620.14 X... Y...).
        let boxes = HeatingBoxes::new(&variables, Some([40.0, 220.0, 80.0, 260.0])).unwrap();
        assert_eq!(boxes.at_start(), [82.0, 240.0]);
        // At a change: 2 mm out from the purge start, away from the middle.
        assert_eq!(boxes.at_change([43.0, 243.0]), [41.0, 243.0]);
        assert_eq!(boxes.at_change([79.0, 226.0]), [81.0, 226.0]);
        // Never off the bed both nozzles reach.
        let edge = HeatingBoxes::new(&variables, Some([10.0, 220.0, 50.0, 260.0])).unwrap();
        assert_eq!(edge.at_change([12.0, 230.0]), [25.0, 230.0]);
    }

    /// The filaments' own ramp of the auxiliary fan, its closed layers the
    /// part fan's where they are negative.
    #[test]
    fn the_auxiliary_fans_first_layers_are_the_filaments() {
        let mut variables = Variables::default();
        let ints = |values: [i64; 2]| values.map(Value::Int).to_vec();
        variables.set_list("close_additional_fan_first_x_layers", ints([-1, 3]));
        variables.set_list("close_fan_the_first_x_layers", ints([2, 1]));
        variables.set_list("first_x_layer_fan_speed", ints([40, 0]));
        single_nozzle(&mut variables, 2, 0, &[0, 1], true);
        let read = |name: &str| {
            let list = variables.list(name).unwrap();
            list.iter().map(ToString::to_string).collect::<Vec<_>>()
        };
        assert_eq!(read("close_additional_fan_first_x_layers"), ["2", "3"]);
        assert_eq!(read("first_x_layer_fan_speed"), ["40", "0"]);
    }
}
