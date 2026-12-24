//! Every setting a filament has of its own is asked of the second filament
//! of a plate as well as of the first: changed for that one alone it
//! changes the G-code, or a note says that it is not followed. A setting
//! read for the first filament and taken for all of them passes every
//! other test there is.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use edge_config::{Kind, Settings, Value, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// The settings the second filament's value of which changes nothing here,
/// and why that is no fault.
const LEFT_OUT: &[(&str, &[&str])] = &[
    (
        "read by the reference only where rack hotends count as extruders (`handle_hotend_as_extruder`), which is said as not followed",
        &["min_temperature_when_ec"],
    ),
    (
        "names, colours and prices, said in the file's comments alone, and how lists are laid out",
        &[
            "default_filament_colour",
            "filament_colour",
            "filament_colour_type",
            "filament_cost",
            "filament_density",
            "filament_extruder_variant",
            "filament_flow_step_size",
            "filament_ids",
            "filament_multi_colors",
            "filament_notes",
            "filament_self_index",
            "filament_settings_id",
            "filament_vendor",
        ],
    ),
    (
        "the first printing filament's is the whole print's, as in the reference",
        &["filament_z_offset"],
    ),
    (
        "the plate has no round hole (edge-engine's holes.rs reads them by the wall's filament)",
        &[
            "circle_compensation_speed",
            "counter_coef_1",
            "counter_coef_2",
            "counter_coef_3",
            "counter_limit_max",
            "counter_limit_min",
            "diameter_limit",
            "hole_coef_1",
            "hole_coef_2",
            "hole_coef_3",
            "hole_limit_max",
            "hole_limit_min",
        ],
    ),
    (
        "for changes on a rack of hotends (H2C) or which nozzle a filament may be put on",
        &[
            "filament_change_length_nc",
            "filament_idle_travel_cooling_enabled",
            "filament_nozzle_map",
            "filament_pre_cooling_temperature_nc",
            "filament_pre_heating_enabled",
            "filament_prime_volume_nc",
            "filament_printable",
            "filament_ramming_travel_time_nc",
            "filament_ramming_volumetric_speed_nc",
            "filament_retract_length_nc",
            "filament_side_pin",
        ],
    ),
    (
        "for a purge in the fast mode",
        &["filament_flush_temp_fast"],
    ),
    (
        "no material meets another on the tower here (edge-tower's type1/settings.rs)",
        &[
            "filament_tower_interface_pre_extrusion_dist",
            "filament_tower_interface_pre_extrusion_length",
            "filament_tower_interface_print_temp",
            "filament_tower_interface_purge_volume",
            "nozzle_temperature_range_low",
        ],
    ),
    (
        "told to templates, or checked for a warning, alone (edge-engine's unfollowed.rs)",
        &[
            "chamber_minimal_temperature",
            "filament_is_high_temperature",
            "fins_extrude_safe_temp",
            "pellet_flow_coefficient",
            "required_nozzle_HRC",
            "temperature_vitrification",
        ],
    ),
    (
        "Bambu Studio's, which the reference reads nowhere",
        &[
            "filament_scarf_gap",
            "filament_scarf_height",
            "filament_scarf_length",
            "filament_scarf_seam_type",
        ],
    ),
];

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two small tables side by side, each a slab on two legs with two posts
/// on it, the second table in filament 2: walls, solid and sparse fill, a
/// bridge, overhangs and small layers for each filament, which take turns on
/// every layer.
fn tables(dir: &Path) -> Model {
    let table = |x: f32| {
        [
            ([x, 126.0, 0.0], [x + 3.0, 134.0, 1.6]),
            ([x + 9.0, 126.0, 0.0], [x + 12.0, 134.0, 1.6]),
            ([x - 1.5, 126.0, 1.6], [x + 12.0, 134.0, 3.6]),
            ([x + 3.0, 128.0, 3.6], [x + 6.0, 131.0, 4.6]),
            // Steps out by a quarter of a line and by three.
            ([x + 7.5, 128.0, 3.6], [x + 10.5, 131.0, 4.0]),
            ([x + 7.5, 127.86, 4.0], [x + 10.5, 131.0, 4.2]),
            ([x + 7.5, 127.56, 4.2], [x + 10.5, 131.0, 4.6]),
        ]
    };
    let soup = [120.0f32, 140.0]
        .into_iter()
        .flat_map(table)
        .flat_map(|(low, high)| cuboid(low, high));
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("tables.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let shape = model.objects()[0].shape().clone();
    let second: Vec<u64> = (shape.parts().iter())
        .zip(shape.part_ids())
        .filter(|(part, _)| part.mesh.bounds().unwrap().0[0] > 135.0)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(second.len(), 7);
    model
        .set_part_filament(None, object, &second, Some(2))
        .unwrap();
    model
}

/// A printer, its process and the filament both tools have, as shipped,
/// with what is set on top.
struct Printer {
    chosen: Chosen,
    process: Settings,
}

fn printer(vendor: &str, names: [&str; 3], process: &str) -> Printer {
    let vendor = Vendor::open(&reference("resources/profiles"), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, names[2]);
    Printer {
        chosen: Chosen {
            machine: Some(preset(Kind::Machine, names[0])),
            process: Some(preset(Kind::Process, names[1])),
            filaments: vec![filament.clone(), filament],
        },
        process: Settings::from_json(process).unwrap(),
    }
}

/// What a slice says: every line of G-code without its comment, then the
/// notes. None where the settings are refused, which is no silence. `on`
/// is what the setting tried needs on, for both filaments.
fn sliced(
    model: &Model,
    printer: &Printer,
    on: &str,
    second: Option<(&str, &str)>,
) -> Option<String> {
    let mut chosen = printer.chosen.clone();
    let mut process = printer.process.clone();
    let on = Settings::from_json(on).unwrap();
    for (key, value) in on.iter() {
        process.insert(key, value.clone());
    }
    if let Some((key, value)) = second {
        // Where the plate sets it for both, the second's of that.
        match process.texts(key).map(<[String]>::to_vec) {
            Some(mut entries) => {
                entries.resize(2, entries[0].clone());
                entries[1] = value.to_owned();
                process.insert(key, Value::Many(entries));
            }
            None => {
                (chosen.filaments[1].1).insert(key, Value::Many(vec![value.to_owned()]));
            }
        }
    }
    let overrides = Overrides {
        settings: process,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).ok()?, &chosen, &overrides).ok()?;
    let sliced = edge_engine::slice(job, &Unwatched).ok()?;
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").ok()?;
    let mut said: String = (std::str::from_utf8(&gcode.text).unwrap().lines())
        .map(|line| line.split(';').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    for note in sliced.remarks.iter().chain(sliced.notes()) {
        said.push_str("\nnote: ");
        said.push_str(note);
    }
    Some(said)
}

/// What a setting needs on to do anything, for both filaments.
fn on(key: &str) -> &'static str {
    match key {
        "pressure_advance" => r#"{"enable_pressure_advance": ["1", "1"]}"#,
        "adaptive_pressure_advance"
        | "adaptive_pressure_advance_model"
        | "adaptive_pressure_advance_overhangs"
        | "adaptive_pressure_advance_bridges" => {
            r#"{"enable_pressure_advance": ["1", "1"], "adaptive_pressure_advance": ["1", "1"],
                "adaptive_pressure_advance_model": ["0.04,3,1000\n0.02,9,1000\n0.05,3,5000\n0.03,9,5000", "0.04,3,1000\n0.02,9,1000\n0.05,3,5000\n0.03,9,5000"]}"#
        }
        // Only where the fan is not kept off the first layer.
        "initial_layer_fan_speed" => {
            r#"{"close_fan_the_first_x_layers": ["0", "0"], "full_fan_speed_layer": ["0", "0"],
                "fan_min_speed": ["20", "20"], "fan_max_speed": ["60", "60"]}"#
        }
        // The part's fan neither off nor at its most, layers too short for
        // it, and the other fans there.
        "overhang_fan_speed"
        | "overhang_fan_threshold"
        | "enable_overhang_bridge_fan"
        | "internal_bridge_fan_speed"
        | "support_material_interface_fan_speed"
        | "pre_start_fan_time"
        | "fan_cooling_layer_time"
        | "additional_cooling_fan_speed"
        | "additional_fan_full_speed_layer"
        | "close_additional_fan_first_x_layers"
        | "first_x_layer_fan_speed"
        | "optional_cooling_fan_speed"
        | "optional_fan_full_speed_layer"
        | "close_optional_fan_first_x_layers"
        | "first_x_layer_optional_fan_speed" => {
            r#"{"fan_min_speed": ["20", "20"], "fan_max_speed": ["60", "60"],
                "slow_down_layer_time": ["1", "1"], "fan_cooling_layer_time": ["30", "30"],
                "close_fan_the_first_x_layers": ["1", "1"], "full_fan_speed_layer": ["0", "0"],
                "enable_overhang_bridge_fan": ["1", "1"], "overhang_fan_speed": ["80", "80"],
                "overhang_fan_threshold": ["25%", "25%"], "fan_speedup_time": "0",
                "auxiliary_fan": "1", "aux_fan_independent_control": "1",
                "additional_cooling_fan_speed": ["70", "70"],
                "optional_cooling_fan_speed": ["70", "70"],
                "close_optional_fan_first_x_layers": ["2", "2"],
                "close_additional_fan_first_x_layers": ["2", "2"],
                "enable_support": "1", "support_type": "normal(auto)", "support_threshold_angle": "40"}"#
        }
        // The most any filament asks for is written.
        "activate_air_filtration_during_print" | "activate_air_filtration_on_completion" => {
            r#"{"activate_air_filtration": ["1", "1"], "support_air_filtration": "1",
                "activate_air_filtration_during_print": ["0", "0"],
                "activate_air_filtration_on_completion": ["0", "0"]}"#
        }
        "activate_chamber_temp_control" => {
            r#"{"support_chamber_temp_control": "1", "chamber_temperature": ["0", "50"]}"#
        }
        "during_print_exhaust_fan_speed" | "complete_print_exhaust_fan_speed" => {
            r#"{"activate_air_filtration": ["1", "1"], "support_air_filtration": "1",
                "activate_air_filtration_during_print": ["1", "1"],
                "activate_air_filtration_on_completion": ["1", "1"]}"#
        }
        "filament_enable_overhang_speed"
        | "filament_overhang_1_4_speed"
        | "filament_overhang_2_4_speed"
        | "filament_overhang_3_4_speed"
        | "filament_overhang_4_4_speed"
        | "filament_overhang_totally_speed"
        | "filament_bridge_speed" => {
            r#"{"override_process_overhang_speed": ["1", "1"],
                "filament_enable_overhang_speed": ["1", "1"],
                "filament_bridge_speed": ["30", "30"], "slow_down_layer_time": ["1", "1"]}"#
        }
        "filament_adaptive_volumetric_speed" | "volumetric_speed_coefficients" => {
            r#"{"filament_adaptive_volumetric_speed": ["1", "1"], "slow_down_layer_time": ["1", "1"],
                "volumetric_speed_coefficients": ["2 0 0 0 0 1", "2 0 0 0 0 1"]}"#
        }
        "filament_adaptive_flow_table" => {
            r#"{"filament_adaptive_volumetric_speed": ["1", "1"], "slow_down_layer_time": ["1", "1"]}"#
        }
        "filament_retraction_distances_when_cut" => {
            r#"{"filament_long_retractions_when_cut": ["1", "1"]}"#
        }
        "retraction_distances_when_ec" => r#"{"long_retractions_when_ec": ["1", "1"]}"#,
        "filament_tower_interface_pre_extrusion_dist"
        | "filament_tower_interface_pre_extrusion_length"
        | "filament_tower_interface_print_temp"
        | "filament_tower_interface_purge_volume"
        | "nozzle_temperature_range_low" => {
            r#"{"enable_tower_interface_features": "1", "filament_type": ["PLA", "PETG"],
                "filament_adhesiveness_category": ["100", "300"]}"#
        }
        "cool_plate_temp" | "cool_plate_temp_initial_layer" => r#"{"curr_bed_type": "Cool Plate"}"#,
        "eng_plate_temp" | "eng_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "Engineering Plate"}"#
        }
        "hot_plate_temp" | "hot_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "High Temp Plate"}"#
        }
        "textured_plate_temp" | "textured_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "Textured PEI Plate"}"#
        }
        "textured_cool_plate_temp" | "textured_cool_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "Textured Cool Plate"}"#
        }
        "supertack_plate_temp" | "supertack_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "Supertack Plate"}"#
        }
        "graphic_effect_plate_temp" | "graphic_effect_plate_temp_initial_layer" => {
            r#"{"curr_bed_type": "Graphic Effect Plate"}"#
        }
        "filament_pre_cooling_temperature"
        | "filament_pre_cooling_temperature_nc"
        | "filament_preheat_temperature_delta" => {
            r#"{"enable_pre_heating": "1", "filament_pre_cooling_temperature": ["180", "180"]}"#
        }
        _ => "{}",
    }
}

/// Values to try for a setting, one of which is bound to be another than
/// the preset's and one it can have.
fn values(key: &str) -> &'static [&'static str] {
    match key {
        "filament_type" => &["TPU", "ABS"],
        "filament_z_hop_types" => &["Normal Lift", "Spiral Lift"],
        "filament_retract_lift_enforce" => &["Top Only"],
        "filament_start_gcode" | "filament_end_gcode" | "filament_change_extrusion_role_gcode" => {
            &["M118 changed"]
        }
        "overhang_fan_threshold" => &["0%", "10%", "25%", "95%"],
        "adaptive_pressure_advance_model" => {
            &["0.08,3,1000\n0.06,9,1000\n0.09,3,5000\n0.07,9,5000"]
        }
        "filament_metal_stickiness" => &["High", "Low"],
        "filament_flow_support" => &["high_flow"],
        "filament_volume_type" => &["high_flow"],
        "filament_ramming_parameters" => &["60 100 3 3 3 3| 0.05 3 0.45 3"],
        "volumetric_speed_coefficients" => &["4 0 0 0 0 3"],
        "filament_adaptive_flow_table" => &["0.1=1 0.3=3"],
        "filament_scarf_seam_type" => &["all", "external"],
        "filament_colour" | "default_filament_colour" => &["#102030"],
        "filament_bridge_speed"
        | "filament_overhang_1_4_speed"
        | "filament_overhang_2_4_speed"
        | "filament_overhang_3_4_speed"
        | "filament_overhang_4_4_speed"
        | "filament_overhang_totally_speed" => &["12"],
        // The highest of the filaments' is taken, up to 100.
        "during_print_exhaust_fan_speed" | "complete_print_exhaust_fan_speed" => &["100", "0"],
        // The likeliest to change something first.
        _ => &["55", "0", "1", "3", "20%", "210", "0.5", "nil"],
    }
}

/// Every setting a filament has of its own, and every retraction setting
/// of the printer's it can have in its place.
fn keys() -> BTreeSet<String> {
    let overrides = edge_config::filaments::RETRACTION_OVERRIDES
        .iter()
        .map(|key| format!("filament_{key}"));
    edge_config::filaments::per_filament()
        .iter()
        .map(|key| (*key).to_owned())
        .chain(overrides)
        .collect()
}

#[test]
fn the_second_filaments_settings_are_followed_or_said() {
    let dir = tempfile::tempdir().unwrap();
    let model = tables(dir.path());
    let common = r#""brim_type": "no_brim", "sparse_infill_density": "15%", "ironing_type": "top",
        "enable_support": "0", "ooze_prevention": "1", "standby_temperature_delta": "-40""#;
    let printers = [
        // A tool for each filament, idle ones kept cooler.
        printer(
            "Snapmaker",
            [
                "Snapmaker U1 (0.4 nozzle)",
                "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
                "Generic PLA @U1 0.4 nozzle",
            ],
            &format!("{{{common}, \"enable_prime_tower\": \"0\"}}"),
        ),
        // The same with a prime tower.
        printer(
            "Snapmaker",
            [
                "Snapmaker U1 (0.4 nozzle)",
                "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
                "Generic PLA @U1 0.4 nozzle",
            ],
            &format!("{{{common}, \"enable_prime_tower\": \"1\"}}"),
        ),
        // One nozzle for all, on Bambu's tower.
        printer(
            "BBL",
            [
                "Bambu Lab X1 Carbon 0.4 nozzle",
                "0.20mm Standard @BBL X1C",
                "Generic PLA",
            ],
            r#"{"brim_type": "no_brim", "ironing_type": "top", "enable_prime_tower": "1"}"#,
        ),
        // One nozzle that rams, on the tower.
        printer(
            "Elegoo",
            [
                "Elegoo Centauri Carbon 0.4 nozzle",
                "0.20mm Standard @Elegoo CC 0.4 nozzle",
                "Elegoo PLA @ECC",
            ],
            r#"{"brim_type": "no_brim", "enable_prime_tower": "1", "enable_filament_ramming": "1",
                "purge_in_prime_tower": "1", "single_extruder_multi_material": "1",
                "cooling_tube_length": "5", "cooling_tube_retraction": "91.5",
                "parking_pos_retraction": "92", "filament_stamping_distance": ["5", "5"],
                "filament_stamping_loading_speed": ["20", "20"]}"#,
        ),
        // Two nozzles, a filament on each.
        printer(
            "BBL",
            [
                "Bambu Lab H2D 0.4 nozzle",
                "0.20mm Standard @BBL H2D",
                "Bambu PLA Basic @BBL H2D",
            ],
            r#"{"brim_type": "no_brim", "enable_prime_tower": "1", "filament_map": ["1", "2"],
                "filament_map_mode": "Manual"}"#,
        ),
    ];
    let before: Vec<String> = (printers.iter())
        .map(|printer| sliced(&model, printer, "{}", None).expect("the plate as it is"))
        .collect();
    let keys: Vec<String> = keys().into_iter().collect();
    let listed: BTreeSet<&str> = (LEFT_OUT.iter())
        .flat_map(|(_, keys)| keys.iter().copied())
        .collect();
    let silent = |key: &str| -> bool {
        // Two values will do for one that is listed as silent.
        let few = match listed.contains(key) {
            true => 2,
            false => usize::MAX,
        };
        let on = on(key);
        !(printers.iter().zip(&before)).any(|(printer, plain)| {
            let before = match on {
                "{}" => Some(plain.clone()),
                on => sliced(&model, printer, on, None),
            };
            // Not a plate it can be tried on.
            let Some(before) = before else {
                return false;
            };
            (values(key).iter().take(few))
                .filter_map(|value| sliced(&model, printer, on, Some((key, value))))
                .any(|after| after != before)
        })
    };
    let next = AtomicUsize::new(0);
    let found: BTreeSet<&str> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut found = Vec::new();
                    while let Some(key) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if silent(key) {
                            found.push(key.as_str());
                        }
                    }
                    found
                })
            })
            .collect();
        (workers.into_iter())
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    let unsaid: Vec<&&str> = found.difference(&listed).collect();
    assert!(
        unsaid.is_empty(),
        "the second filament's value of these changes neither the G-code nor the notes \
         (follow it, note it, or list it here with the reason): {unsaid:#?}"
    );
    let stale: Vec<&&str> = listed.difference(&found).collect();
    assert!(
        stale.is_empty(),
        "listed as changing nothing, but they do: {stale:#?}"
    );
}
