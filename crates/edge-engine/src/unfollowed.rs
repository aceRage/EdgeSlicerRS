//! Settings no stage reads yet: each is said when it is set to a value
//! that would change the print, so that a profile which asks for one is
//! not followed in silence. An entry goes when the stage that should
//! follow it does.
//!
//! The table holds, for each setting, the value at which the reference
//! does nothing with it (its default, for nearly all; for some, only
//! while another setting is on), taken from the reference's
//! PrintConfig.cpp and the code that reads it. A setting that only
//! matters with another on is listed under that one (`covers`): the note
//! on the one that turns it on says it all. Settings are looked at here
//! unnoted ([`Settings::unnoted`]): saying that a setting is not followed
//! is no reading of it for the print, and what a slice reads is how the
//! desktop app tells which settings change nothing ([`crate::followed`]).

use edge_config::{Settings, Value};

/// The value at which the reference does nothing with a setting.
#[derive(Clone, Copy, Debug)]
enum Off {
    /// This value: numbers compared as numbers (with or without `%`), a
    /// flag's 0 as false; every entry of a list.
    Is(&'static str),
    /// No text: empty, or every entry empty or 0.
    Blank,
    /// Anything but the first; the second is shown as the value that
    /// does nothing.
    Unless(&'static str, &'static str),
}

/// A setting no stage reads, when it would change the print.
#[derive(Clone, Copy, Debug)]
struct Silent {
    key: &'static str,
    off: Off,
    /// Another setting it needs on (not at its value here) to change the
    /// print at all.
    with: Option<(&'static str, Off)>,
    /// What only changes the print with this one on, and so is said with it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the list the guard test checks every setting against"
        )
    )]
    covers: &'static [&'static str],
    /// Whether it changes anything with one filament.
    many: Many,
}

/// How many filaments a setting needs to change anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Many {
    /// One is enough.
    One,
    /// More than one in the project: a filament it names past the
    /// project's is taken as the first (PrintObject.cpp
    /// `clamp_exturder_to_default`).
    InProject,
    /// More than one printing: it is about changing from one to another.
    Printing,
}

impl Silent {
    const fn many(self, many: Many) -> Self {
        Silent { many, ..self }
    }
}

const fn silent(key: &'static str, off: Off) -> Silent {
    Silent {
        key,
        off,
        with: None,
        covers: &[],
        many: Many::One,
    }
}

const fn gate(key: &'static str, off: Off, covers: &'static [&'static str]) -> Silent {
    Silent {
        key,
        off,
        with: None,
        covers,
        many: Many::One,
    }
}

const fn with(key: &'static str, off: Off, other: &'static str, other_off: Off) -> Silent {
    Silent {
        key,
        off,
        with: Some((other, other_off)),
        covers: &[],
        many: Many::One,
    }
}

use Off::{Blank, Is, Unless};

/// What the reference does with each is in the comment over it (line
/// numbers in the pinned reference's `src/libslic3r`).
const SILENT: &[Silent] = &[
    // Speed and motion.
    // LayerTimeSpeedSmoothingFilter.
    gate(
        "layer_time_speed_smoothing",
        Is("off"),
        &[
            "layer_time_speed_max_slowdown",
            "layer_time_speed_max_speedup",
            "layer_time_speed_max_time_increase",
            "layer_time_speed_max_variation",
            "layer_time_speed_slowdown_scope",
        ],
    ),
    // CoolingBuffer.cpp, ConsistentLayerTime.cpp: every layer brought
    // towards one time.
    gate(
        "consistent_layer_time",
        Is("0"),
        &[
            "consistent_layer_time_auto_percentile",
            "consistent_layer_time_max_slowdown",
            "consistent_layer_time_max_speedup",
            "consistent_layer_time_max_time_increase",
            "consistent_layer_time_start_layer",
            "consistent_layer_time_target",
            "consistent_layer_time_tolerance",
            "consistent_layer_time_tower",
            "consistent_layer_time_tower_loops",
            "consistent_layer_time_tower_min_speed",
            "consistent_layer_time_wait",
            "consistent_layer_time_wait_retract",
        ],
    ),
    // GCode.cpp l.13030 `height_slowdown_limits`.
    gate(
        "enable_height_slowdown",
        Is("0"),
        &[
            "slowdown_end_acc",
            "slowdown_end_height",
            "slowdown_end_speed",
            "slowdown_start_acc",
            "slowdown_start_height",
            "slowdown_start_speed",
        ],
    ),
    // GCode.cpp l.13306 `filament_overhang_override`: the filament's
    // overhang and bridge speeds in place of the process's.
    gate(
        "override_process_overhang_speed",
        Is("0"),
        &[
            "filament_bridge_speed",
            "filament_enable_overhang_speed",
            "filament_overhang_1_4_speed",
            "filament_overhang_2_4_speed",
            "filament_overhang_3_4_speed",
            "filament_overhang_4_4_speed",
            "filament_overhang_totally_speed",
        ],
    ),
    // PrintConfig.cpp l.14244: the volumetric limit fitted to a line's
    // width and height.
    gate(
        "filament_adaptive_volumetric_speed",
        Is("0"),
        &["volumetric_speed_coefficients"],
    ),
    // Fans: CoolingBuffer.cpp l.1689, l.1831.
    with(
        "close_additional_fan_first_x_layers",
        Is("-1"),
        "auxiliary_fan",
        Is("0"),
    ),
    with("first_x_layer_fan_speed", Is("0"), "auxiliary_fan", Is("0")),
    with(
        "additional_fan_full_speed_layer",
        Is("0"),
        "auxiliary_fan",
        Is("0"),
    ),
    // The second auxiliary fan (P10), of its own or in step with the first.
    gate(
        "aux_fan_independent_control",
        Is("0"),
        &[
            "close_optional_fan_first_x_layers",
            "first_x_layer_optional_fan_speed",
            "optional_cooling_fan_speed",
            "optional_fan_full_speed_layer",
        ],
    ),
    silent("sync_auxiliary_fan_to_second_fan", Is("0")),
    with(
        "pre_start_fan_time",
        Is("0"),
        "enable_overhang_bridge_fan",
        Is("0"),
    ),
    // CoolingBuffer.cpp l.84: a part fan for each tool, on Klipper.
    silent("tool_part_fan_name", Blank),
    // PrintMode.cpp: one of two nozzles, or both at once.
    Silent {
        key: "print_mode",
        off: Is("multi"),
        with: Some(("print_mode_support", Is("0"))),
        covers: &[
            "print_mode_copy_exclude_area",
            "print_mode_mirror_exclude_area",
            "print_mode_support",
            "print_mode_tool",
        ],
        many: Many::One,
    },
    // Extrusion.
    // PerimeterGenerator.hpp l.149: surfaces and walls over support,
    // printed with their own speed and flow (GCode.cpp l.11261, l.11371).
    gate(
        "over_support_surfaces",
        Is("0"),
        &["over_support_speed", "over_support_flow"],
    ),
    // Absolute E (M82) when off.
    silent("use_relative_e_distances", Is("1")),
    // GCode.cpp l.11720: with pressure advance on.
    Silent {
        key: "adaptive_pressure_advance",
        off: Is("0"),
        with: Some(("enable_pressure_advance", Is("0"))),
        covers: &[
            "adaptive_pressure_advance_model",
            "adaptive_pressure_advance_bridges",
            "adaptive_pressure_advance_overhangs",
        ],
        many: Many::One,
    },
    // PressureEqualizer.
    gate(
        "max_volumetric_extrusion_rate_slope",
        Is("0"),
        &[
            "max_volumetric_extrusion_rate_slope_segment_length",
            "extrusion_rate_smoothing_external_perimeter_only",
        ],
    ),
    // Geometry.
    // PrintObjectSlice.cpp l.319.
    silent("enable_order_independent_overlap_carving", Is("0")),
    // PrintApply.cpp l.1476: the model scaled in XY, and in Z.
    silent("filament_shrink", Is("100%")),
    silent("filament_shrinkage_compensation_z", Is("100%")),
    // PrintObjectSlice.cpp l.198.
    silent("slicing_mode", Is("regular")),
    // FDMHollowing.cpp.
    gate("hollow_interior", Is("0"), &["hollow_shell_thickness"]),
    // Tool changes.
    // ToolOrdering.cpp l.1617, GCode.cpp l.493: flushing for "Fast"; ours
    // follows "Saving" alone. flush_multiplier_fast scales only the flush
    // matrices the nozzle grouping weighs (`prepare_flush_matrices`, for
    // `build_filament_group_context`), on printers of two extruders or a
    // nozzle rack; not the tower's flushes nor the order of tools on a
    // layer. That grouping is worked out here (`crate::grouping`), with it,
    // but two-nozzle Bambu printers are still refused at the tower and the
    // writer, so it stays said with "Fast". Measured: on the U1
    // (mcbrim_test.3mf) the reference's G-code is the same with it at 3.
    gate(
        "prime_volume_mode",
        Unless("Fast", "Default"),
        &["flush_multiplier_fast"],
    )
    .many(Many::Printing),
    // The prime tower: WipeTower2.cpp's bands of one material each, the
    // flush laid in the tower and not dropped at the chute, a tower for
    // each object printed by object, and the nozzle's run-in.
    silent("wipe_tower_material_blocks", Is("0")).many(Many::Printing),
    silent("flush_into_prime_tower", Is("0")).many(Many::Printing),
    gate(
        "prime_tower_per_object",
        Is("0"),
        &[
            "object_prime_tower",
            "prime_tower_offset_x",
            "prime_tower_offset_y",
        ],
    )
    .many(Many::Printing),
    with(
        "wipe_tower_run_in_trigger",
        Is("interface"),
        "wipe_tower_interface_run_in",
        Is("0"),
    )
    .many(Many::Printing),
    // WipeTower2.cpp: with ooze prevention the outgoing tool is cooled over
    // the tower to its filament's pre-cooling temperature. Followed on
    // Bambu printers of two nozzles (edge-gcode's `pre_heating`), which
    // have no ooze prevention.
    with("enable_pre_heating", Is("0"), "ooze_prevention", Is("0")).many(Many::Printing),
    // MultiAcePurge.cpp.
    silent("multiace_purge_from_flush_volumes", Is("0")).many(Many::Printing),
    // PrintRegion.cpp l.58: walls and fill in a filament of their own.
    // An object that names its own filament sets these over the plate's
    // (PrintObject.cpp `apply_to_print_region_config`); said all the same,
    // as a model that names none prints them in it.
    silent("wall_filament", Is("1")).many(Many::InProject),
    silent("outer_wall_filament", Is("0")).many(Many::InProject),
    silent("sparse_infill_filament", Is("1")).many(Many::InProject),
    silent("solid_infill_filament", Is("1")).many(Many::InProject),
    // Mixed (virtual) filaments: PrintApply.cpp l.1808-1831.
    gate(
        "mixed_filament_definitions",
        Blank,
        &[
            "mixed_color_layer_height_a",
            "mixed_color_layer_height_b",
            "mixed_filament_advanced_dithering",
            "mixed_filament_component_bias_enabled",
            "mixed_filament_gradient_mode",
            "mixed_filament_height_lower_bound",
            "mixed_filament_height_upper_bound",
            "mixed_filament_pointillism_line_gap",
            "mixed_filament_pointillism_pixel_size",
            "mixed_filament_region_collapse",
            "mixed_filament_surface_indentation",
            // MixedSublayer.cpp `mixed_sublayer_effective_method`: how a
            // mixed filament's rows are split into sublayers.
            "enable_mixed_color_sublayer",
        ],
    ),
    // EdgeSlicer's per-nozzle processes and nozzle rack (NozzleProcess.cpp,
    // ToolSlots.cpp); not in edge-config's lists of settings.
    gate(
        "nozzle_process_presets",
        Blank,
        &["nozzle_process_missing", "nozzle_process_edits"],
    ),
    gate(
        "nozzle_slot_process_presets",
        Blank,
        &["nozzle_slot_process_missing"],
    ),
    silent("nozzle_region_values", Blank),
    silent("process_extruder_values", Blank),
    silent("process_nozzle_line_widths", Blank),
    silent("line_width_nozzle_diameter", Blank),
    silent("print_extruder_nozzle_diameter", Blank),
    silent("nozzle_diameter_override", Blank),
    silent("nozzle_layer_height", Blank),
    silent("nozzle_filament_tool", Blank),
    silent("filament_nozzle_variants", Blank),
    silent("tool_slot_model", Blank),
    silent("support_filament_nozzle_mapping", Blank),
    silent("extruder_rack_nozzle_diameter", Blank),
    silent("extruder_rack_nozzle_override", Blank),
    silent("filament_rack_nozzle_diameter", Blank),
    silent("filament_rack_nozzle_slot", Blank),
    silent("filament_side_pin", Blank),
    // Rack hotends taken one by one as extruders (Bambu Lab H3C): the
    // pre-cooling, tool change and time estimate of GCode.cpp,
    // PreCoolingInjector.cpp and GCodeProcessor.cpp. The reference also
    // takes a printer of one extruder and more than one rack nozzle so
    // (PrintConfig.cpp `hotend_as_extruder`); that is said by its rack
    // settings.
    silent("handle_hotend_as_extruder", Is("0")),
    // Support.
    // Print.cpp `resolve_support_interface_temperatures`: the interface
    // filament printed at this temperature, only where it prints nothing
    // but support, so never with one filament printing.
    silent("support_interface_nozzle_temperature", Is("0")).many(Many::Printing),
    // SupportParameters.hpp l.237: woven interface layers.
    gate(
        "support_interface_interlock",
        Is("0"),
        &[
            "support_interface_interlock_beam_lines",
            "support_interface_interlock_layers",
        ],
    ),
    // Stabilizers.cpp: read here only to keep vase mode and arranging
    // right; no stabilizer is built.
    gate(
        "stabilizer_supports",
        Is("off"),
        &[
            "stabilizer_brace_max_span",
            "stabilizer_brace_max_unbraced",
            "stabilizer_bracing",
            "stabilizer_column_length",
            "stabilizer_column_min_height",
            "stabilizer_column_shape",
            "stabilizer_column_width",
            "stabilizer_infill_density",
            "stabilizer_infill_pattern",
            "stabilizer_max_island_width",
            "stabilizer_pillar_base_diameter",
            "stabilizer_pillar_diameter",
            "stabilizer_points_per_ring",
            "stabilizer_rib_grip_from",
            "stabilizer_rib_tine_spacing",
            "stabilizer_ring_spacing",
            "stabilizer_tip_diameter",
            "stabilizer_tip_gap",
            "stabilizer_wall_loops",
        ],
    ),
    // Fins.cpp, FinWalls.cpp, SupportAnchors.cpp: thin fins, fin walls and
    // anchor points as support.
    gate(
        "support_fins",
        Is("off"),
        &[
            "support_fin_depth",
            "support_fin_gap",
            "support_fin_height",
            "support_fin_lean_side_only",
            "support_fin_spacing",
            "support_fin_thickness",
            "support_fin_tine_base_rows",
            "support_fin_tine_depth",
            "support_fin_tine_spacing",
        ],
    ),
    gate(
        "support_fin_walls",
        Is("off"),
        &["support_fin_wall_cutouts", "support_fin_wall_spacing"],
    ),
    gate(
        "support_anchors",
        Is("off"),
        &[
            "support_anchor_count",
            "support_anchor_direction",
            "support_anchor_gap",
            "support_anchor_spacing",
            "support_anchor_tip_diameter",
        ],
    ),
    // Brim and adhesion.
    // BrimFins.cpp.
    gate(
        "brim_fins",
        Is("off"),
        &[
            "brim_fin_corner_angle",
            "brim_fin_corner_radius",
            "brim_fin_count",
            "brim_fin_gap",
            "brim_fin_height",
            "brim_fin_radius",
            "brim_fin_web_gap",
            "brim_fin_web_layout",
            "brim_fin_web_offset",
            "brim_fin_web_width",
        ],
    ),
    // GCode.cpp l.11107: the brim in a filament of its own.
    silent("brim_filament_id", Is("0")).many(Many::InProject),
    // Fill.
    // Flow.cpp l.49 (`use_initial_layer_infill_width`): the first layer's
    // fill at a width of its own.
    silent("initial_layer_infill_line_width", Is("0")),
    // PrintRegion.cpp `top_surface_filament_1based`, `ironing_filament`:
    // at 0 they follow the outer wall's filament, and the ironed surface's.
    silent("top_surface_filament", Is("0")).many(Many::InProject),
    silent("bottom_surface_filament", Is("0")).many(Many::InProject),
    silent("ironing_filament", Is("0")).many(Many::InProject),
    // Fill.cpp l.1526: one pattern over a layer's whole surface.
    silent("top_surface_global_fill", Is("0")),
    silent("bottom_surface_global_fill", Is("0")),
    // Fill.cpp l.1541: sparse fill that doesn't cross itself.
    silent("sparse_infill_strategy", Is("default")),
    // PrintObject.cpp l.3293.
    gate(
        "bottom_surface_expansion",
        Is("0"),
        &[
            "bottom_surface_expansion_direction",
            "bottom_surface_expansion_margin",
        ],
    ),
    // PrintObject.cpp: sparse fill made denser right below top shells.
    gate(
        "under_top_infill_layers",
        Is("0"),
        &[
            "under_top_infill_density",
            "under_top_infill_min_width",
            "under_top_infill_scope",
        ],
    ),
    // PrintObject.cpp l.2289: with top surface expansion on.
    with(
        "top_surface_expansion_margin",
        Is("0"),
        "top_surface_expansion",
        Is("0"),
    ),
    with(
        "top_surface_expansion_direction",
        Is("inward_and_outward"),
        "top_surface_expansion",
        Is("0"),
    ),
    // PrintObject.cpp l.554.
    silent("separated_infills", Is("0")),
    // CurvedTops.cpp: top surfaces bent to follow the model's slope.
    gate(
        "curved_tops_enabled",
        Is("0"),
        &[
            "curved_tops_layers",
            "curved_tops_max_angle",
            "curved_tops_nozzle_tolerance",
            "curved_tops_pattern",
            // HeadClearance.cpp: what of the head may touch the slope.
            "head_max_surface_angle",
            "head_nozzle_contact_record",
            "head_nozzle_protrusion",
            // Developer overrides of its limits.
            "curved_tops_dev_allow_by_object",
            "curved_tops_dev_allow_material_beside",
            "curved_tops_dev_allow_multi_filament",
            "curved_tops_dev_allow_multiple_objects",
            "curved_tops_dev_allow_raft",
            "curved_tops_dev_allow_supports_in_reach",
            "curved_tops_dev_allow_tall_skirt",
            "curved_tops_dev_allow_unverified_head",
            "curved_tops_dev_allow_variable_layer_height",
            "curved_tops_dev_allow_z_contouring",
            "curved_tops_dev_angle_ceiling",
            "curved_tops_dev_clearance_margin",
            "curved_tops_dev_contact_warning_only",
            "curved_tops_dev_flank_margin",
            "curved_tops_dev_head_lowest_part",
            "curved_tops_dev_land_tolerance",
            "curved_tops_dev_nozzle_tolerance_unrecorded",
            "curved_tops_dev_reach_margin",
            "curved_tops_dev_safe_lift",
            "curved_tops_dev_speed_cap",
            "curved_tops_dev_wipe_speed_cap",
        ],
    ),
    // ContourZ.cpp l.416: the Z contour's added points thinned to a
    // number of moves a second.
    with("zaa_max_segment_rate", Is("0"), "zaa_enabled", Is("0")),
    // Walls.
    // PerimeterGenerator.cpp l.857, l.2022.
    silent("only_one_wall_bottom", Is("0")),
    // PrintObject.cpp: walls alone on the layers above a real top surface.
    gate("resin_rim_layers", Is("0"), &["resin_rim_wall_loops"]),
    // FineDetail.cpp, WallToolPaths.cpp l.69: narrower Arachne lines.
    gate(
        "fine_detail",
        Is("off"),
        &[
            "fine_detail_speed",
            "thin_feature_line_width",
            "thin_feature_min_size",
        ],
    ),
    silent("min_even_wall_line_width", Is("0%")),
    silent("min_odd_wall_line_width", Is("0%")),
    // PerimeterGenerator.cpp l.346.
    silent("offset_layers", Is("0")),
    // Travel: GCode.cpp l.13362, a retraction on leaving an outer wall
    // however short the travel.
    silent("retract_after_outer_wall", Is("0")),
    // Order of objects: GCode.cpp l.3711.
    silent("print_order", Is("default")),
    // G-code of the profile's own: GCode.cpp l.11741, l.4345.
    silent("change_extrusion_role_gcode", Blank),
    silent("filament_change_extrusion_role_gcode", Blank),
    silent("process_change_extrusion_role_gcode", Blank),
    silent("file_start_gcode", Blank),
    // What the file carries besides moves: GCodeWriter l.688, GCode.cpp
    // l.3429.
    silent("disable_m73", Is("0")),
    silent("gcode_skip_config_block", Is("0")),
];

/// Two numbers or two texts alike, as the reference would read them.
fn alike(value: &str, off: &str) -> bool {
    let (value, off) = (value.trim(), off.trim());
    let number = |text: &str| text.strip_suffix('%').unwrap_or(text).parse::<f64>();
    value == off
        || matches!((number(value), number(off)), (Ok(x), Ok(y)) if x == y)
        || matches!(
            (value, off),
            ("1" | "true", "1" | "true") | ("0" | "false", "0" | "false")
        )
}

impl Off {
    /// Whether one entry is at the value that does nothing.
    fn holds(self, entry: &str) -> bool {
        match self {
            Is(off) => alike(entry, off),
            Blank => matches!(entry.trim(), "" | "0" | "\"\""),
            Unless(on, _) => entry.trim() != on,
        }
    }

    /// The value that does nothing, as the note gives it.
    fn shown(self) -> &'static str {
        match self {
            Is(off) | Unless(_, off) => off,
            Blank => "",
        }
    }

    /// The first entry of `value` that would change the print, if any.
    fn first_on(self, value: &Value) -> Option<&str> {
        match value {
            Value::One(text) => (!self.holds(text)).then_some(text.as_str()),
            Value::Many(texts) => texts
                .iter()
                .map(String::as_str)
                .find(|text| !self.holds(text)),
        }
    }
}

/// A value as a note gives it: its first line, cut short when long.
fn quoted(value: &str) -> String {
    const LONG: usize = 40;
    let line = value.lines().next().unwrap_or("");
    let cut: String = line.chars().take(LONG).collect();
    if cut.len() < value.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

/// The note for `key` set to `value`, where the print is made as with
/// `off`: one sentence for every setting.
fn note(key: &str, value: &str, off: Off) -> String {
    format!(
        "{key} \"{}\": not followed; the print is made as if it were \"{}\"",
        quoted(value),
        off.shown()
    )
}

/// What `settings` ask for that nothing follows, for a print in
/// `printing` filaments.
pub(crate) fn notes(settings: &Settings, printing: usize) -> Vec<String> {
    let in_project = (settings.unnoted("filament_diameter")).map_or(1, |value| match value {
        Value::One(_) => 1,
        Value::Many(entries) => entries.len(),
    });
    let by_nozzle = (settings.unnoted("nozzle_outer_wall_line_width"))
        .is_some_and(|value| matches!(value, Value::Many(entries) if !entries.is_empty()));
    SILENT
        .iter()
        .filter(|silent| match silent.many {
            Many::One => true,
            Many::InProject => in_project > 1,
            Many::Printing => printing > 1,
        })
        .filter(|silent| {
            silent.with.is_none_or(|(other, off)| {
                (settings.unnoted(other)).is_some_and(|value| off.first_on(value).is_some())
            })
        })
        // Filled by `crate::nozzle_process` on nozzles of two sizes, and
        // followed there.
        .filter(|silent| {
            !(by_nozzle
                && matches!(
                    silent.key,
                    "process_extruder_values" | "nozzle_region_values" | "nozzle_process_presets"
                ))
        })
        .filter_map(|silent| {
            let value = settings.unnoted(silent.key)?;
            let on = silent.off.first_on(value)?;
            Some(note(silent.key, on, silent.off))
        })
        .chain(leveling_note(settings))
        .collect()
}

/// A bed leveling tool that cannot be had, which the reference warns of
/// (GCode.cpp `_do_export`, RequiredPlaceholders.cpp): one the printer does
/// not have, or start G-code that does not ask for it.
fn leveling_note(settings: &Settings) -> Option<String> {
    let text = |key: &str| match settings.unnoted(key)? {
        Value::One(text) => Some(text.as_str()),
        Value::Many(entries) => entries.first().map(String::as_str),
    };
    let tool: i64 = text("bed_leveling_tool")?.trim().parse().ok()?;
    if tool == 0 {
        return None;
    }
    let tools = (settings.unnoted("nozzle_diameter")).map_or(1, |value| match value {
        Value::One(_) => 1,
        Value::Many(entries) => entries.len(),
    });
    let why = if !(1..=tools as i64).contains(&tool) {
        format!("the printer has {tools} tools")
    } else if !text("machine_start_gcode")
        .is_some_and(|gcode| gcode.contains("bed_leveling_extruder"))
    {
        "the start G-code does not use bed_leveling_extruder".to_owned()
    } else {
        return None;
    };
    Some(format!(
        "bed_leveling_tool \"{tool}\": {why}; the bed is leveled with the first tool that prints"
    ))
}

/// Objects of different layers share their tool changes in the reference
/// (`mixed_layering_shared_pass`, on by default; ToolOrdering.cpp,
/// MixedLayeringTower.cpp `plan_shared_pass`): layers less than the finest
/// height apart are printed in one pass of each filament. Not done here.
pub(crate) fn shared_pass_note(settings: &Settings, printing: usize) -> Option<String> {
    let on = match settings.unnoted("mixed_layering_shared_pass") {
        None => true,
        Some(value) => Is("0").first_on(value).is_some(),
    };
    let by_object = matches!(
        settings.unnoted("print_sequence"), Some(Value::One(text)) if text == "by object"
    );
    (on && printing > 1 && !by_object).then(|| {
        "mixed_layering_shared_pass \"1\": not followed; objects of different layer heights \
         each make their own tool changes"
            .to_owned()
    })
}

/// The table's entry that heads `key`'s note, if it has one.
fn heading(key: &str) -> Option<&'static Silent> {
    SILENT.iter().find(|silent| silent.key == key)
}

/// Whether `value` set on an object, a part or a modifier for `key` is the
/// value at which the reference does nothing with it, where nothing reads
/// `key`: the print there is then what the reference makes, and nothing
/// is said.
pub(crate) fn off_where_set(key: &str, value: &str) -> bool {
    heading(key).is_some_and(|silent| silent.off.holds(value))
}

/// The note for `key` set on `on` (an object, a part, a modifier, a
/// range) where nothing reads it, in the same sentence as the plate's.
pub(crate) fn note_where_set(key: &str, on: &str) -> Option<String> {
    let silent = heading(key)?;
    Some(format!(
        "{key}: set on {on}, not followed; the print is made as if it were \"{}\"",
        silent.off.shown()
    ))
}

/// Every setting the table says something of: those that head a note and
/// those said with them. For the test that keeps every setting either
/// read, said or listed as changing nothing.
#[cfg(test)]
pub(crate) fn said() -> impl Iterator<Item = &'static str> {
    SILENT
        .iter()
        .flat_map(|silent| std::iter::once(silent.key).chain(silent.covers.iter().copied()))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
    };

    use super::*;

    #[test]
    fn nothing_is_said_of_settings_left_off() {
        assert!(notes(&Settings::default(), 1).is_empty());
        // The reference's own defaults are each at the value that does
        // nothing.
        let said = notes(edge_config::reference_defaults(), 1);
        assert!(said.is_empty(), "{said:?}");
        // Turned off in other words, nothing either.
        let off = Settings::from_json(
            r#"{"z_offset": "0.0", "filament_shrink": ["100", "100%"],
                "bottom_layer_direction": "-3", "use_relative_e_distances": "true",
                "file_start_gcode": "", "mixed_filament_definitions": "\"\"",
                "adaptive_pressure_advance": ["1"], "enable_pressure_advance": ["0"],
                "prime_volume_mode": "Saving"}"#,
        )
        .unwrap();
        let said = notes(&off, 1);
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn the_older_tree_styles_brim_is_not_said_for_organic_trees() {
        // The reference reads them only in the older styles' generator,
        // which support_style's own note covers (measured: the same
        // G-code for tree(auto) with either set otherwise).
        let set = Settings::from_json(
            r#"{"tree_support_auto_brim": "0", "tree_support_brim_width": "10"}"#,
        )
        .unwrap();
        assert!(notes(&set, 1).is_empty());
    }

    #[test]
    fn settings_nothing_reads_are_said_when_they_change_the_print() {
        let on = Settings::from_json(
            r#"{"filament_shrink": ["100%", "98%"],
                "adaptive_pressure_advance": ["1"], "enable_pressure_advance": ["1"],
                "prime_volume_mode": "Fast", "stabilizer_supports": "auto",
                "file_start_gcode": "M117 first line\nM117 second line"}"#,
        )
        .unwrap();
        let said = notes(&on, 2);
        assert_eq!(
            said,
            [
                "adaptive_pressure_advance \"1\": not followed; the print is made as if it were \"0\"",
                "filament_shrink \"98%\": not followed; the print is made as if it were \"100%\"",
                "prime_volume_mode \"Fast\": not followed; the print is made as if it were \"Default\"",
                "stabilizer_supports \"auto\": not followed; the print is made as if it were \"off\"",
                "file_start_gcode \"M117 first line…\": not followed; the print is made as if it were \"\"",
            ]
            .map(String::from),
        );
        // Each starts with its setting's name, as the desktop app finds
        // a setting's notes by.
        let followed = crate::Followed {
            notes: said,
            ..Default::default()
        };
        assert_eq!(followed.notes_on("slow_down").count(), 0);
        assert_eq!(followed.notes_on("filament_shrink").count(), 1);
        // Looking does not count as reading: what a slice reads is how the
        // desktop app tells a setting that changes nothing.
        let reads = edge_config::Reads::default();
        let mut noted = on.clone();
        noted.noted_by(&reads);
        let _ = notes(&noted, 1);
        assert!(reads.keys().is_empty());
    }

    #[test]
    fn what_is_about_more_filaments_than_one_waits_for_them() {
        let one = Settings::from_json(
            r#"{"prime_volume_mode": "Fast", "wall_filament": "2",
                "filament_diameter": ["1.75"]}"#,
        )
        .unwrap();
        assert!(notes(&one, 1).is_empty());
        // Two printing: tool changes are written.
        let said = notes(&one, 2);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("prime_volume_mode \"Fast\""));
        // Two in the project: walls may go to the second though only the
        // first is printing.
        let two =
            Settings::from_json(r#"{"wall_filament": "2", "filament_diameter": ["1.75", "1.75"]}"#)
                .unwrap();
        let said = notes(&two, 1);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("wall_filament \"2\""));
    }

    /// A tool to level the bed with that the printer has not, or that its
    /// start G-code never asks for; and tool changes shared by objects of
    /// different layers.
    #[test]
    fn what_a_plate_asks_that_no_single_value_tells_is_said() {
        let said = |json: &str| notes(&Settings::from_json(json).unwrap(), 2);
        let two = r#""nozzle_diameter": ["0.4", "0.4"]"#;
        let uses = r#""machine_start_gcode": "T{bed_leveling_extruder}""#;
        let level = |tool: u32, gcode: &str| {
            said(&format!(
                r#"{{"bed_leveling_tool": "{tool}", {two}, {gcode}}}"#
            ))
        };
        assert!(level(0, uses).is_empty());
        assert!(level(2, uses).is_empty());
        assert_eq!(
            level(3, uses),
            [
                "bed_leveling_tool \"3\": the printer has 2 tools; the bed is leveled with the first \
                 tool that prints"
            ]
        );
        assert_eq!(
            level(2, r#""machine_start_gcode": "T0""#),
            [
                "bed_leveling_tool \"2\": the start G-code does not use bed_leveling_extruder; the \
                 bed is leveled with the first tool that prints"
            ]
        );
        let shared = |json: &str, printing: usize| {
            shared_pass_note(&Settings::from_json(json).unwrap(), printing).is_some()
        };
        assert!(shared("{}", 2));
        assert!(!shared("{}", 1));
        assert!(!shared(r#"{"mixed_layering_shared_pass": "0"}"#, 2));
        assert!(!shared(r#"{"print_sequence": "by object"}"#, 2));
    }

    #[test]
    fn where_set_on_an_object_the_value_that_does_nothing_is_not_said() {
        assert!(off_where_set("over_support_surfaces", "0"));
        assert!(!off_where_set("over_support_surfaces", "1"));
        // What is said with another setting is not the table's to weigh.
        assert!(!off_where_set("over_support_speed", "0"));
        assert_eq!(
            note_where_set("over_support_surfaces", "an object").as_deref(),
            Some(
                "over_support_surfaces: set on an object, not followed; the print is made as if it were \"0\""
            )
        );
        assert_eq!(note_where_set("wall_loops", "an object"), None);
    }

    /// Settings no stage names that change nothing in the print, or are
    /// said by another setting's note, by the classes of the settings
    /// audit of 2026-11-16 (each judged from the reference's code).
    mod allowed {
        /// Said by another setting's note, or refused: lightning, lockedzag, brim ears,
        /// raft, older tree styles, support filaments, interlocking beams, two-nozzle
        /// Bambu printers, adaptive bed mesh.
        pub const NOTED: &[&str] = &[
            "adaptive_bed_mesh_margin",
            "adaptive_infill_gradient",
            "adaptive_infill_interior_density",
            "adaptive_infill_mode",
            "adaptive_layer_height",
            "bed_mesh_max",
            "bed_mesh_min",
            "bed_mesh_probe_distance",
            "brim_ears_detection_length",
            "brim_ears_max_angle",
            "brim_ears_outer_only",
            "dithering_local_z_direct_multicolor",
            "dithering_local_z_infill",
            "dithering_local_z_whole_objects",
            "dithering_step_painted_zones_only",
            "dithering_z_step_size",
            "extruder_max_nozzle_count",
            "extruder_printable_area",
            "extruder_printable_height",
            "filament_flush_temp",
            "filament_flush_temp_fast",
            "filament_flush_volumetric_speed",
            "filament_map_mode",
            "filament_nozzle_map",
            "filament_pre_cooling_temperature",
            "filament_pre_cooling_temperature_nc",
            // PreCoolingInjector.cpp l.126, l.205: with enable_pre_heating,
            // on Bambu printers of two extruders or rack hotends.
            "filament_pre_heating_enabled",
            "filament_preheat_temperature_delta",
            "filament_retract_length_nc",
            "filament_volume_map",
            "group_algo_with_time",
            "hotend_cooling_rate",
            "hotend_cooling_rate_on_rack",
            "hotend_heating_rate",
            "infill_instead_top_bottom_surfaces",
            "infill_lock_depth",
            "interlocking_beam_layer_count",
            "interlocking_beam_width",
            "interlocking_boundary_avoidance",
            "interlocking_depth",
            "interlocking_orientation",
            "lightning_overhang_angle",
            "lightning_prune_angle",
            "lightning_straightening_angle",
            "locked_skeleton_infill_pattern",
            "locked_skin_infill_pattern",
            "long_retractions_when_ec",
            "machine_switch_extruder_time",
            "master_extruder_id",
            // Where it acts, on objects of different layers
            // (`shared_pass_note`).
            "mixed_layering_shared_pass",
            "nozzle_temperature_range_high",
            "override_paint",
            "physical_extruder_map",
            "raft_contact_distance",
            "raft_expansion",
            "retraction_distances_when_ec",
            "skeleton_infill_density",
            "skeleton_infill_line_width",
            "skin_infill_density",
            "skin_infill_depth",
            "skin_infill_line_width",
            // Whether the printer has the "Fast" of prime_volume_mode.
            "support_fast_purge_mode",
            "support_filament_matching",
            "support_group",
            "support_interface_not_for_body",
            "support_ironing_direction",
            "support_ironing_flow",
            "support_ironing_inset",
            "support_ironing_pattern",
            "support_ironing_spacing",
            "support_ironing_speed",
            // WipeTower2.cpp: with enable_pre_heating and
            // filament_pre_cooling_temperature.
            "tower_precool_max_time",
            // Read only by the older tree styles' generator
            // (TreeSupport.cpp l.2500, `draw_circles`), which organic
            // trees never reach (`TreeSupport::generate` hands them to
            // TreeSupport3D first): said by support_style's note.
            "tree_support_auto_brim",
            "tree_support_branch_angle",
            "tree_support_branch_diameter",
            "tree_support_branch_distance",
            "tree_support_brim_width",
        ];
        /// Changing nothing in the G-code or the slice: the GUI, the network, preset
        /// choice, showcase rendering, file names, cost and time estimates, warnings.
        pub const GUI: &[&str] = &[
            "aux_fan_standard_side",
            "bbl_calib_mark_logo",
            "bbl_use_printhost",
            "bed_custom_model",
            "bed_custom_texture",
            "compatible_printers_condition",
            "compatible_prints",
            "compatible_prints_condition",
            "default_filament_colour",
            "delta_temperature",
            "enable_filament_dynamic_map",
            "extruder_ams_count",
            "extruder_colour",
            "extruder_nozzle_count",
            "extruder_nozzle_stats",
            "extruder_variant_list",
            "filament_colour_angle",
            "filament_colour_mode",
            "filament_colour_split",
            "filament_colour_twist",
            "filament_cost",
            "filament_extruder_variant",
            "filament_flow_step_size",
            "filament_flow_support",
            "filament_glow",
            "filament_glow_colour",
            "filament_glow_intensity",
            "filament_gradient_dwell",
            "filament_gradient_transition",
            "filament_map_2",
            "filament_notes",
            "filament_self_index",
            "filename_format",
            "fins_extrude_safe_temp",
            "first_layer_sequence_choice",
            "flashforge_serial_number",
            "gcode_add_line_number",
            "has_filament_switcher",
            "host_type",
            "image_fill_detail",
            "image_fill_params",
            "machine_prepare_time",
            "notes",
            "nozzle_flush_dataset",
            "nozzle_hrc",
            "nozzle_temperature_range_low",
            "nozzle_type",
            "other_layers_sequence_choice",
            "pellet_flow_coefficient",
            "pellet_modded_printer",
            "post_process",
            "preferred_orientation",
            "preheat_steps",
            "preset_name",
            "preset_names",
            "print_extruder_id",
            "print_extruder_variant",
            "printer_extruder_id",
            "printer_extruder_variant",
            "printer_flow_support",
            // The flush_multiplier a project starts with on the printer
            // (PresetBundle.cpp); the project carries the result.
            "printer_flush_multiplier",
            "printer_technology",
            "printhost_authorization_type",
            "printhost_ssl_ignore_revoke",
            "project_schema_version",
            "required_nozzle_HRC",
            "silent_mode",
            "spaghetti_detector",
            "support_air_filtration",
            "support_cooling_filter",
            "support_chamber_temp_control",
            "support_multi_bed_types",
            "thumb0",
            "thumb1",
            "thumbnails",
            "thumbnails_format",
            "time_cost",
            "unload_filaments_at_end",
            "upward_compatible_machine",
        ];
        /// The prime / wipe tower and SEMM ramming: on hold, listed only.
        pub const TOWER: &[&str] = &[
            "cooling_tube_length",
            "cooling_tube_retraction",
            "extra_loading_move",
            "filament_cooling_final_speed",
            "filament_cooling_initial_speed",
            "filament_cooling_moves",
            "filament_idle_travel_cooling_enabled",
            "filament_loading_speed",
            "filament_loading_speed_start",
            "filament_stamping_distance",
            "filament_stamping_loading_speed",
            "filament_toolchange_delay",
            "filament_unloading_speed",
            "filament_unloading_speed_start",
            "high_current_on_filament_swap",
            "local_z_wipe_tower_purge_lines",
            "parking_pos_retraction",
            "prime_tower_feedrate_factor",
            "prime_tower_side_scrape",
            "prime_tower_side_scrape_along_length",
            "prime_tower_side_scrape_face",
            "prime_tower_side_scrape_height",
            "prime_tower_side_scrape_length",
            "prime_tower_side_scrape_point_spacing",
            "prime_tower_side_scrape_speed",
            "prime_tower_side_scrape_wall_gap",
            "prime_tower_tail_slowdown_volume",
            "prime_tower_tail_speed_factor",
            "prime_tower_wipe_distance",
            "prime_tower_wipe_speed",
            "printer_notes",
            "single_extruder_multi_material_priming",
            "wait_for_temp_on_wipe_tower",
            "wipe_tower_cone_angle",
            "wipe_tower_interface_trigger",
            "z_hop_when_prime",
        ];
        /// Read by nothing in the reference either.
        pub const DEAD: &[&str] = &[
            "brim_ears",
            "filament_grouping_mode",
            "has_scarf_joint_seam",
            "mixed_filament_auto_gradient_choice",
            "mixed_filament_auto_gradient_physical_count",
            "tree_support_with_infill",
            "wiping_volumes_extruders",
        ];
        /// Set only as a placeholder by the reference, which this engine gives under
        /// every setting's name.
        pub const PLACEHOLDER: &[&str] = &["chamber_minimal_temperature", "cooling_filter_enabled"];
        /// Being made to be followed on branches of their own; each comes
        /// off here when it lands.
        pub const IN_HAND: &[&str] = &[];
    }

    /// Read by a stage and said where only partly followed: kept in the
    /// table though a stage names them. `handle_hotend_as_extruder` is read
    /// only to say Bambu's tower interface switch where the reference acts
    /// on it (edge-tower `type1::interface_features_supported`); the rack
    /// itself is not followed. The rack's nozzles and the filaments' rack
    /// pins are followed where filaments are grouped onto nozzles
    /// (`crate::rack`), and `flush_multiplier_fast` is read for the
    /// grouping's flush matrices alone.
    const PARTLY: [&str; 34] = [
        // Bambu's templates read them; the fan commands written here do not.
        "additional_fan_full_speed_layer",
        "close_additional_fan_first_x_layers",
        "first_x_layer_fan_speed",
        // Carried nozzle by nozzle, with the process.
        "enable_height_slowdown",
        "slowdown_end_acc",
        "slowdown_end_height",
        "slowdown_end_speed",
        "slowdown_start_acc",
        "slowdown_start_height",
        "slowdown_start_speed",
        // The writer reads the process's settings of these names, without
        // "filament_"; not these.
        "filament_bridge_speed",
        "filament_enable_overhang_speed",
        "filament_overhang_1_4_speed",
        "filament_overhang_2_4_speed",
        "filament_overhang_3_4_speed",
        "filament_overhang_4_4_speed",
        // Read for Bambu printers of two nozzles alone.
        "enable_pre_heating",
        "stabilizer_supports",
        "prime_volume_mode",
        "handle_hotend_as_extruder",
        // Followed where filaments are grouped onto nozzles (`crate::rack`),
        // said on a printer they are not.
        "extruder_rack_nozzle_diameter",
        "extruder_rack_nozzle_override",
        "filament_rack_nozzle_diameter",
        "filament_rack_nozzle_slot",
        "flush_multiplier_fast",
        // Followed or refused on nozzles of two sizes (`crate::nozzle_process`),
        // said on nozzles of one.
        "line_width_nozzle_diameter",
        "nozzle_diameter_override",
        "nozzle_process_edits",
        "nozzle_process_presets",
        "nozzle_region_values",
        "nozzle_slot_process_presets",
        "print_extruder_nozzle_diameter",
        "process_extruder_values",
        "process_nozzle_line_widths",
    ];

    /// The workspace's crates.
    fn crates() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/")
            .to_path_buf()
    }

    /// Every `"name"` in `text`, as a setting's name would be written.
    fn literals(text: &str, into: &mut BTreeSet<String>) {
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'"' {
                let start = at + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                if end > start
                    && bytes[start].is_ascii_alphabetic()
                    && bytes.get(end) == Some(&b'"')
                {
                    into.insert(text[start..end].to_owned());
                    at = end + 1;
                    continue;
                }
            }
            at += 1;
        }
    }

    /// A file's text without its tests: from a `#[cfg(test)]` over a
    /// `mod` to the end.
    fn without_tests(text: &str) -> &str {
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            if let Some(rest) = line.strip_prefix("#[cfg(test)]") {
                let after = &text[offset + line.len() - rest.len()..];
                let trimmed = after.trim_start();
                let gap = &after[..after.len() - trimmed.len()];
                if gap.contains('\n') && trimmed.starts_with("mod ") {
                    return &text[..offset];
                }
            }
            offset += line.len();
        }
        text
    }

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if !matches!(name.to_str(), Some("tests" | "benches" | "target")) {
                    sources(&path, out);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                out.push(path);
            }
        }
    }

    /// The settings named by a stage: as a literal in a crate's own code
    /// (not its tests), outside the crates and files that only write,
    /// list or carry settings, or built from one at run time.
    fn named_by_a_stage() -> BTreeSet<String> {
        const CARRIERS: [&str; 4] = ["edge-config", "edge-parity", "edge-3mf", "edge-cli"];
        const LISTS: [&str; 6] = [
            "calib",
            "regions",
            "followed",
            "unfollowed",
            "sliced_file",
            "model",
        ];
        let mut named = BTreeSet::new();
        let (mut gcode, mut time) = (BTreeSet::new(), BTreeSet::new());
        let mut entries: Vec<_> = std::fs::read_dir(crates()).unwrap().flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if CARRIERS.contains(&name.as_str()) {
                continue;
            }
            let mut files = Vec::new();
            sources(&entry.path(), &mut files);
            for file in files {
                let text = std::fs::read_to_string(&file).unwrap();
                let mut found = BTreeSet::new();
                literals(without_tests(&text), &mut found);
                let listing = name == "edge-engine"
                    && file
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|dir| dir == "src")
                    && file
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|stem| LISTS.contains(&stem));
                match name.as_str() {
                    "edge-gcode" => gcode.extend(found.iter().cloned()),
                    "edge-time" => time.extend(found.iter().cloned()),
                    _ => {}
                }
                if !listing {
                    named.extend(found);
                }
            }
        }
        // Names built at run time: `filament_{retraction}` and
        // `{bed}_initial_layer` in the writer, the machine limits by axis.
        for stem in &gcode {
            named.insert(format!("filament_{stem}"));
            named.insert(format!("{stem}_initial_layer"));
        }
        for axis in ["x", "y", "z", "e"] {
            named.insert(format!("machine_max_jerk_{axis}"));
            for stem in &time {
                named.insert(format!("{stem}_{axis}"));
            }
        }
        named
    }

    /// Every setting the reference has, as edge-config lists them: its
    /// defaults, with those it lists without one. (The Bambu Studio keys
    /// edge-config also knows, for "Export Bambu 3MF", are not the
    /// reference's settings: it acts on none of them.)
    fn listed() -> BTreeSet<String> {
        let defaults = crates()
            .join("edge-config")
            .join("src")
            .join("reference_defaults.txt");
        std::fs::read_to_string(defaults)
            .unwrap()
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let line = line.strip_prefix('?').unwrap_or(line);
                line.split_once(" =")
                    .map_or(line, |(key, _)| key)
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn no_setting_is_left_out_in_silence() {
        let named = named_by_a_stage();
        let said: BTreeSet<&str> = said().collect();
        let allowed: BTreeSet<&str> = [
            allowed::NOTED,
            allowed::GUI,
            allowed::TOWER,
            allowed::DEAD,
            allowed::PLACEHOLDER,
            allowed::IN_HAND,
        ]
        .concat()
        .into_iter()
        .collect();
        // A setting is read by a stage, said when set, or listed as one
        // that changes nothing (or is said otherwise).
        let silent: Vec<String> = listed()
            .into_iter()
            .filter(|key| {
                !named.contains(key)
                    && !said.contains(key.as_str())
                    && !allowed.contains(key.as_str())
            })
            .collect();
        assert!(
            silent.is_empty(),
            "settings no stage reads, with no note and not listed as changing nothing \
             (add each to unfollowed.rs `SILENT` with the value that does nothing, or to \
             `allowed` with why): {silent:?}"
        );
        // Said and listed both: one or the other.
        let both: Vec<&&str> = said.intersection(&allowed).collect();
        assert!(both.is_empty(), "{both:?}");
        // Said, though a stage reads it now: its entry goes.
        let stale: Vec<&&str> = said
            .iter()
            .filter(|key| named.contains(**key) && !PARTLY.contains(*key))
            .collect();
        assert!(
            stale.is_empty(),
            "read by a stage now; take them out of unfollowed.rs `SILENT`: {stale:?}"
        );
    }
}
