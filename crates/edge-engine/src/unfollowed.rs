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
    // The prime tower: the flush laid in the tower and not dropped at the
    // chute, a tower for each object printed by object, and the nozzle's
    // run-in.
    silent("flush_into_prime_tower", Is("0")).many(Many::Printing),
    // ToolOrdering.cpp `mark_wiping_extrusions`: walls and fill of an object
    // laid in the filament just changed to, with a prime tower or without.
    silent("flush_into_objects", Is("0")).many(Many::Printing),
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
    silent("process_nozzle_line_widths", Blank),
    silent("line_width_nozzle_diameter", Blank),
    silent("print_extruder_nozzle_diameter", Blank),
    silent("nozzle_layer_height", Blank),
    silent("nozzle_filament_tool", Blank),
    silent("filament_nozzle_variants", Blank),
    silent("tool_slot_model", Blank),
    silent("support_filament_nozzle_mapping", Blank),
    silent("extruder_rack_nozzle_diameter", Blank),
    silent("extruder_rack_nozzle_override", Blank),
    silent("filament_rack_nozzle_diameter", Blank),
    silent("filament_rack_nozzle_slot", Blank),
    // Rack hotends taken one by one as extruders (Bambu Lab H3C): the
    // pre-cooling, tool change and time estimate of GCode.cpp,
    // PreCoolingInjector.cpp and GCodeProcessor.cpp. The reference also
    // takes a printer of one extruder and more than one rack nozzle so
    // (PrintConfig.cpp `hotend_as_extruder`); that is said by its rack
    // settings. How far an idle hotend may cool there is
    // `min_temperature_when_ec` (PreCoolingInjector.cpp l.948; 80 on the
    // P3C's filaments); on an H2D the reference does not read it.
    gate(
        "handle_hotend_as_extruder",
        Is("0"),
        &["min_temperature_when_ec"],
    ),
    // Support.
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
    // Fill.
    // Fill.cpp l.1526: one pattern over a layer's whole surface. For loops
    // it is their order alone, and followed.
    with(
        "top_surface_global_fill",
        Is("0"),
        "top_surface_pattern",
        Is("concentric"),
    ),
    with(
        "bottom_surface_global_fill",
        Is("0"),
        "bottom_surface_pattern",
        Is("concentric"),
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
    // PrintObject.cpp: walls alone on the layers above a real top surface.
    gate("resin_rim_layers", Is("0"), &["resin_rim_wall_loops"]),
    // PerimeterGenerator.cpp l.346.
    silent("offset_layers", Is("0")),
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
    let by_nozzle = (settings.unnoted("nozzle_outer_wall_line_width"))
        .is_some_and(|value| matches!(value, Value::Many(entries) if !entries.is_empty()));
    SILENT
        .iter()
        .filter(|silent| match silent.many {
            Many::One => true,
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
                    "nozzle_region_values" | "nozzle_process_presets"
                ))
        })
        .filter_map(|silent| {
            let value = settings.unnoted(silent.key)?;
            let on = silent.off.first_on(value)?;
            Some(note(silent.key, on, silent.off))
        })
        .chain(leveling_note(settings))
        .chain(even_notes(settings, printing))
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

/// What `consistent_layer_time` does not do on this print (Print.cpp
/// `validate`).
fn even_notes(settings: &Settings, printing: usize) -> Vec<String> {
    let text = |key: &str| match settings.unnoted(key) {
        Some(Value::One(text)) => text.trim(),
        Some(Value::Many(entries)) => entries.first().map_or("", |text| text.trim()),
        None => "",
    };
    let on = |key: &str| matches!(text(key), "1" | "true");
    if !on("consistent_layer_time") {
        return Vec::new();
    }
    let off = if on("spiral_mode") {
        Some("in spiral vase mode")
    } else if text("print_sequence") == "by object" {
        Some("printing by object")
    } else if printing > 1 {
        Some("with more filaments than one in the print")
    } else {
        None
    };
    if let Some(off) = off {
        return vec![format!("consistent_layer_time: does nothing {off}")];
    }
    let mut notes = Vec::new();
    let number = |key: &str| text(key).parse::<f64>().unwrap_or(0.0);
    let target = number("consistent_layer_time_target");
    if printing == 1 && target > 0.0 {
        let floors = match settings.unnoted("slow_down_layer_time") {
            Some(Value::Many(entries)) => entries.iter().collect::<Vec<_>>(),
            Some(Value::One(text)) => vec![text],
            None => Vec::new(),
        };
        // Which filament prints is not known here: said where all agree.
        let mut floors = floors.iter().filter_map(|floor| floor.parse::<f64>().ok());
        if let Some(first) = floors.next()
            && floors.all(|floor| floor == first)
            && on("slow_down_for_layer_cooling")
            && first > target + 1e-3
        {
            notes.push(format!(
                "consistent_layer_time_target \"{}\": the filament's minimum layer time is \
                 longer; layers are brought to {first} s",
                text("consistent_layer_time_target")
            ));
        }
    }
    // For the photos of a smooth timelapse there is one in one filament too,
    // and for the time its loops take.
    let own = edge_tower::TowerSettings::from_settings(settings, 0).ok();
    let stands = own.as_ref().is_some_and(|own| own.idle);
    let timed = own.is_some_and(|own| own.time_loops.is_some());
    if !matches!(text("consistent_layer_time_tower"), "0" | "false") && !timed {
        let why = if !on("enable_prime_tower") {
            "enable_prime_tower is off"
        } else if on("wipe_tower_no_sparse_layers") {
            "wipe_tower_no_sparse_layers leaves its layers out"
        } else {
            "wipe_tower_sparse_layers_combination lays its layers together"
        };
        notes.push(format!(
            "consistent_layer_time_tower \"1\": no tower is printed for the time a layer lacks, as \
             {why}"
        ));
    }
    if !matches!(text("consistent_layer_time_wait"), "off" | "away") && !stands {
        notes.push(
            "consistent_layer_time_wait \"prime_tower\": there is no prime tower to wait over; \
             the head waits away from the print"
                .to_owned(),
        );
    }
    notes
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
                "bottom_layer_direction": "-3", "curved_tops_enabled": "false",
                "mixed_filament_definitions": "\"\"",
                "prime_volume_mode": "Saving"}"#,
        )
        .unwrap();
        let said = notes(&off, 1);
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn flushing_into_objects_is_said_where_filaments_change() {
        let set = |on: &str| {
            Settings::from_json(&format!(r#"{{"flush_into_objects": "{on}"}}"#)).unwrap()
        };
        // With no prime tower asked for: the reference does it without one.
        assert_eq!(
            notes(&set("1"), 2),
            [
                "flush_into_objects \"1\": not followed; the print is made as if it were \"0\""
                    .to_owned()
            ]
        );
        assert!(notes(&set("1"), 1).is_empty());
        assert!(notes(&set("0"), 2).is_empty());
        assert_eq!(
            note_where_set("flush_into_objects", "object \"a\"").as_deref(),
            Some(
                "flush_into_objects: set on object \"a\", not followed; the print is made as if it were \"0\""
            )
        );
    }

    #[test]
    fn one_pattern_over_a_whole_surface_is_said_for_all_but_loops() {
        let said = |pattern: &str| {
            let set = format!(
                r#"{{"top_surface_global_fill": "1", "top_surface_pattern": "{pattern}"}}"#
            );
            notes(&Settings::from_json(&set).unwrap(), 1).len()
        };
        assert_eq!((said("monotonicline"), said("concentric")), (1, 0));
    }

    #[test]
    fn the_older_tree_styles_brim_is_not_said_for_organic_trees() {
        // The reference reads them only in the older styles' generator,
        // as this engine does (measured: the same G-code for tree(auto)
        // with either set otherwise).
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
                "prime_volume_mode": "Fast", "stabilizer_supports": "auto",
                "mixed_filament_definitions": "1,2 first\nline and second"}"#,
        )
        .unwrap();
        let said = notes(&on, 2);
        assert_eq!(
            said,
            [
                "filament_shrink \"98%\": not followed; the print is made as if it were \"100%\"",
                "prime_volume_mode \"Fast\": not followed; the print is made as if it were \"Default\"",
                "mixed_filament_definitions \"1,2 first…\": not followed; the print is made as if it were \"\"",
                "stabilizer_supports \"auto\": not followed; the print is made as if it were \"off\"",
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
        let one = Settings::from_json(r#"{"prime_volume_mode": "Fast"}"#).unwrap();
        assert!(notes(&one, 1).is_empty());
        // Two printing: tool changes are written.
        let said = notes(&one, 2);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("prime_volume_mode \"Fast\""));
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
    }

    #[test]
    fn what_keeps_the_layers_from_one_time_is_said() {
        let said = |more: &str, printing: usize| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_tower": "1",
                    "consistent_layer_time_wait": "away", "enable_prime_tower": "0"{more}}}"#
            );
            notes(&Settings::from_json(&json).unwrap(), printing)
        };
        // The time tower: why there is none.
        let without = |why: &str| {
            format!(
                "consistent_layer_time_tower \"1\": no tower is printed for the time a layer \
                 lacks, as {why}"
            )
        };
        assert_eq!(said("", 1), [without("enable_prime_tower is off")]);
        assert_eq!(
            said("", 2),
            ["consistent_layer_time: does nothing with more filaments than one in the print"]
        );
        assert_eq!(
            said(r#", "print_sequence": "by object""#, 1),
            ["consistent_layer_time: does nothing printing by object"]
        );
        let floor = r#", "consistent_layer_time_target": "6", "slow_down_layer_time": ["8"],
            "slow_down_for_layer_cooling": ["1"]"#;
        let floor = said(floor, 1);
        assert_eq!(floor.len(), 2, "{floor:?}");
        assert!(floor[0].ends_with("layers are brought to 8 s"), "{floor:?}");
        // A wait over a tower that is not there, and over the one that a
        // smooth timelapse has in one filament.
        let over = |more: &str| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_tower": "0",
                    "consistent_layer_time_wait": "prime_tower",
                    "enable_prime_tower": "1", "wipe_tower_type": "type1"{more}}}"#
            );
            notes(&Settings::from_json(&json).unwrap(), 1)
        };
        assert_eq!(over("").len(), 1);
        assert_eq!(over(r#", "timelapse_type": "1""#), [""; 0]);
        // With its tower there is nothing to say, on either kind, and it is
        // one to wait over.
        let tower = |more: &str| {
            let json =
                format!(r#"{{"consistent_layer_time": "1", "enable_prime_tower": "1"{more}}}"#);
            notes(&Settings::from_json(&json).unwrap(), 1)
        };
        for kind in ["type1", "type2"] {
            let kind = format!(r#", "wipe_tower_type": "{kind}""#);
            assert_eq!(tower(&kind), [""; 0]);
        }
        let skipped = tower(r#", "wipe_tower_no_sparse_layers": "1""#);
        assert!(
            skipped.contains(&without(
                "wipe_tower_no_sparse_layers leaves its layers out"
            )),
            "{skipped:?}"
        );
    }

    #[test]
    fn where_set_on_an_object_the_value_that_does_nothing_is_not_said() {
        assert!(off_where_set("hollow_interior", "0"));
        assert!(!off_where_set("hollow_interior", "1"));
        // What is said with another setting is not the table's to weigh.
        assert!(!off_where_set("hollow_shell_thickness", "0"));
        assert_eq!(
            note_where_set("hollow_interior", "an object").as_deref(),
            Some(
                "hollow_interior: set on an object, not followed; the print is made as if it were \"0\""
            )
        );
        assert_eq!(note_where_set("wall_loops", "an object"), None);
    }

    /// Settings no stage names that change nothing in the print, or are
    /// said by another setting's note, by the classes of the settings
    /// audit of 2026-11-16 (each judged from the reference's code).
    mod allowed {
        /// Said by another setting's note, or refused: lockedzag, brim ears, older
        /// tree styles, support filaments, interlocking beams, two-nozzle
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
            "locked_skeleton_infill_pattern",
            "locked_skin_infill_pattern",
            "long_retractions_when_ec",
            "machine_switch_extruder_time",
            "master_extruder_id",
            "nozzle_temperature_range_high",
            "override_paint",
            "physical_extruder_map",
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
            "support_ironing_direction",
            "support_ironing_flow",
            "support_ironing_inset",
            "support_ironing_pattern",
            "support_ironing_spacing",
            "support_ironing_speed",
            // WipeTower2.cpp: with enable_pre_heating and
            // filament_pre_cooling_temperature.
            "tower_precool_max_time",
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
            "preset_name",
            "preset_names",
            "print_extruder_id",
            "print_extruder_variant",
            "printer_extruder_id",
            "printer_extruder_variant",
            "printer_flow_support",
            // Read by `prepare` alone, which settles `flush_multiplier`
            // by it (`flush::printer_multiplier`).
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
        /// The prime / wipe tower: on hold, listed only.
        pub const TOWER: &[&str] = &[
            "filament_idle_travel_cooling_enabled",
            "local_z_wipe_tower_purge_lines",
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
    const PARTLY: [&str; 19] = [
        // Followed for loops, said for any other pattern.
        "top_surface_global_fill",
        "bottom_surface_global_fill",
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
