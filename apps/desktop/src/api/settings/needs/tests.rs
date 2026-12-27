use super::*;

/// The settings of `json` over the reference's defaults, `key` the one
/// just set, in a project of two filaments.
fn edit<'a>(json: &str, key: &'a str, declined: &'a BTreeSet<Pair>) -> Edit<'a> {
    let mut settled = edge_config::reference_defaults().clone();
    settled.overlay(&Settings::from_json(json).unwrap());
    Edit {
        key,
        settled,
        scope: Scope::Global,
        filaments: 2,
        preset_style: None,
        declined,
        adaptive: false,
        prints: Vec::new(),
    }
}

fn settled(json: &str, key: &str, answers: &[bool]) -> Result<Outcome, Question> {
    settle(edit(json, key, &BTreeSet::new()), answers)
}

/// What is changed, as `key=value`, once `answers` are given.
fn changes(json: &str, key: &str, answers: &[bool]) -> Vec<String> {
    (settled(json, key, answers).unwrap().changes.iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect()
}

/// The next question's words.
fn asked(json: &str, key: &str, answers: &[bool]) -> String {
    settled(json, key, answers).unwrap_err().text
}

#[test]
fn the_defaults_need_nothing() {
    for key in [
        "wall_loops",
        "layer_height",
        "enable_prime_tower",
        "fine_detail",
    ] {
        assert_eq!(settled("{}", key, &[]), Ok(Outcome::default()), "{key}");
    }
}

#[test]
fn vase_mode_asks_and_yes_turns_off_what_a_vase_cannot_have() {
    // Everything else as a vase has it: only the fin walls stand in the
    // way, which the reference's own check does not look at.
    let vase = r#"{"spiral_mode": "1", "wall_loops": "1", "top_shell_layers": "0",
        "sparse_infill_density": "0%", "detect_thin_wall": "0""#;
    assert!(changes(&format!("{vase}}}"), "spiral_mode", &[]).is_empty());
    let walls = format!("{vase}, \"support_fin_walls\": \"auto\"}}");
    assert!(asked(&walls, "spiral_mode", &[]).starts_with("Spiral mode only works when"));
    assert_eq!(
        changes(&walls, "spiral_mode", &[true]),
        ["support_fin_walls=off"]
    );
    assert_eq!(changes(&walls, "spiral_mode", &[false]), ["spiral_mode=0"]);
    // Any edit that breaks the vase asks, not the tick alone.
    let loops = r#"{"spiral_mode": "1", "wall_loops": "3", "top_shell_layers": "0",
        "sparse_infill_density": "0%"}"#;
    assert_eq!(changes(loops, "wall_loops", &[true]), ["wall_loops=1"]);
    // On an object it is a notice, and the change is made.
    let none = BTreeSet::new();
    let on_object = || Edit {
        scope: Scope::Item,
        ..edit(loops, "wall_loops", &none)
    };
    let notice = settle(on_object(), &[]).unwrap_err();
    assert_eq!(notice.no, None);
    assert!(!notice.text.contains("Change these settings"));
    assert_eq!(
        settle(on_object(), &[true]).unwrap().changes,
        BTreeMap::from([("wall_loops".to_owned(), "1".to_owned())])
    );
}

#[test]
fn one_question_after_another_until_all_are_answered() {
    // Smooth timelapse with "No sparse layers" and no tower: a notice,
    // then a question.
    let json = r#"{"timelapse_type": "1", "wipe_tower_no_sparse_layers": "1",
        "enable_prime_tower": "0"}"#;
    let first = settled(json, "timelapse_type", &[]).unwrap_err();
    assert_eq!(first.no, None);
    assert!(asked(json, "timelapse_type", &[true]).contains("prime tower is required"));
    assert_eq!(
        changes(json, "timelapse_type", &[true, true]),
        ["enable_prime_tower=1", "wipe_tower_no_sparse_layers=0"]
    );
    assert_eq!(
        changes(json, "timelapse_type", &[true, false]),
        ["wipe_tower_no_sparse_layers=0"]
    );
    // The tower turned off under a smooth timelapse asks once.
    let off = r#"{"timelapse_type": "1", "enable_prime_tower": "0"}"#;
    assert!(changes(off, "enable_prime_tower", &[true]).is_empty());
    assert_eq!(
        changes(off, "enable_prime_tower", &[false]),
        ["enable_prime_tower=1"]
    );
}

#[test]
fn settings_that_exclude_each_other() {
    let wall = r#"{"alternate_extra_wall": "1", "ensure_vertical_shell_thickness": "ensure_all"}"#;
    assert_eq!(
        changes(wall, "alternate_extra_wall", &[true]),
        ["ensure_vertical_shell_thickness=ensure_moderate"]
    );
    assert_eq!(
        changes(wall, "alternate_extra_wall", &[false]),
        ["alternate_extra_wall=0"]
    );
    let fuzzy = r#"{"fuzzy_skin_mode": "extrusion", "wall_generator": "classic"}"#;
    assert_eq!(
        changes(fuzzy, "fuzzy_skin_mode", &[true]),
        ["wall_generator=arachne"]
    );
    assert_eq!(
        changes(fuzzy, "wall_generator", &[false]),
        ["fuzzy_skin_mode=displacement"]
    );
    let offset = r#"{"offset_layers": "1", "layer_height": "0.2", "initial_layer_print_height": "0.3",
        "outer_wall_line_width": "0.42", "top_surface_line_width": "0.42"}"#;
    assert_eq!(
        changes(offset, "offset_layers", &[true]),
        ["initial_layer_print_height=0.2"]
    );
    assert_eq!(
        changes(offset, "offset_layers", &[false]),
        ["offset_layers=0"]
    );
    let cone = r#"{"wipe_tower_wall_type": "cone", "printer_model": "Bambu Lab X1 Carbon"}"#;
    assert!(asked(cone, "wipe_tower_wall_type", &[]).starts_with("Bambu Lab printers"));
    assert_eq!(
        changes(cone, "wipe_tower_wall_type", &[true]),
        ["wipe_tower_wall_type=rectangle"]
    );
}

#[test]
fn what_is_changed_without_a_word() {
    assert_eq!(
        changes(
            r#"{"enable_support": "1", "detect_overhang_wall": "0"}"#,
            "enable_support",
            &[]
        ),
        ["detect_overhang_wall=1"]
    );
    let style = r#"{"enable_support": "1", "support_type": "tree(auto)", "support_style": "snug"}"#;
    assert_eq!(
        changes(style, "support_type", &[]),
        ["support_style=default"]
    );
    // A style the preset itself stores is left alone.
    let none = BTreeSet::new();
    let stored = Edit {
        preset_style: Some("snug".to_owned()),
        ..edit(style, "support_type", &none)
    };
    assert_eq!(settle(stored, &[]), Ok(Outcome::default()));
    assert_eq!(
        changes(r#"{"brim_filament_id": "3"}"#, "brim_filament_id", &[]),
        ["brim_filament_id=0"]
    );
    assert_eq!(
        changes(
            r#"{"enable_circle_compensation": "1", "xy_hole_compensation": "0.1"}"#,
            "enable_circle_compensation",
            &[]
        ),
        ["xy_hole_compensation=0"]
    );
    assert_eq!(
        changes(
            r#"{"max_volumetric_extrusion_rate_slope": "100", "enable_arc_fitting": "1"}"#,
            "max_volumetric_extrusion_rate_slope",
            &[]
        ),
        ["enable_arc_fitting=0"]
    );
    assert_eq!(
        changes(
            r#"{"sparse_infill_pattern": "triangles", "fill_multiline": "2"}"#,
            "sparse_infill_pattern",
            &[]
        ),
        ["fill_multiline=1"]
    );
    // Resin wells chosen where the depth is still the 0 that was off.
    for (json, set) in [
        (
            r#"{"resin_well_mode": "lower_all", "resin_rim_layers": "0"}"#,
            &["resin_rim_layers=3"][..],
        ),
        (
            r#"{"resin_well_mode": "lower_all", "resin_rim_layers": "5"}"#,
            &[],
        ),
        (
            r#"{"resin_well_mode": "off", "resin_rim_layers": "0"}"#,
            &[],
        ),
    ] {
        assert_eq!(changes(json, "resin_well_mode", &[]), set, "{json}");
    }
    // A named level of fine detail and its two values.
    assert_eq!(
        changes(r#"{"fine_detail": "fine_text"}"#, "fine_detail", &[]),
        ["thin_feature_line_width=45%", "thin_feature_min_size=15%"]
    );
    assert_eq!(
        changes(
            r#"{"fine_detail": "balanced", "thin_feature_line_width": "50%"}"#,
            "thin_feature_line_width",
            &[]
        ),
        ["fine_detail=custom"]
    );
}

/// The finest nozzle the plate prints with holds the layer height, not the
/// widest limits of the printer; a rack nozzle is named.
#[test]
fn a_layer_height_is_held_to_the_nozzles_that_print() {
    let ask = |json: &str, prints: &[usize]| {
        let declined = BTreeSet::new();
        let mut edit = edit(json, "layer_height", &declined);
        edit.prints = prints.to_vec();
        settle(edit, &[]).map_err(|question| question.text)
    };
    let sizes = r#"{"layer_height": "0.2", "nozzle_diameter": ["0.4", "0.2"],
        "filament_diameter": ["1.75", "1.75"],
        "min_layer_height": ["0.08", "0.04"], "max_layer_height": ["0.28", "0.14"]}"#;
    assert!(ask(sizes, &[1]).is_ok());
    let said = ask(sizes, &[1, 2]).unwrap_err();
    assert!(said.contains("(0.14 mm) automatically"), "{said}");
    let rack = r#"{"layer_height": "0.3", "nozzle_diameter": ["0.4", "0.4"],
        "filament_diameter": ["1.75", "1.75"], "filament_map": ["2", "2"],
        "extruder_max_nozzle_count": ["1", "6"],
        "extruder_rack_nozzle_override": ["", "0.2,0.4"],
        "filament_rack_nozzle_diameter": ["0", "0.2"],
        "min_layer_height": ["0.08", "0.08"], "max_layer_height": ["0.32", "0.32"]}"#;
    assert!(ask(rack, &[1]).is_ok());
    let said = ask(rack, &[1, 2]).unwrap_err();
    assert!(
        said.starts_with(
            "Layer height is outside what the 0.2 mm rack nozzle of filament 2 can print"
        ),
        "{said}"
    );
}

#[test]
fn a_layer_height_is_held_to_the_printers_limits_when_asked() {
    let json = |height: &str| {
        format!(
            r#"{{"layer_height": "{height}", "min_layer_height": ["0.08", "0.08"],
                "max_layer_height": ["0.28", "0.32"]}}"#
        )
    };
    assert!(changes(&json("0.3"), "layer_height", &[]).is_empty());
    let high = settled(&json("0.4"), "layer_height", &[]).unwrap_err();
    assert!(
        high.text
            .ends_with("Adjust it to the limit (0.32 mm) automatically?")
    );
    assert_eq!(
        changes(&json("0.4"), "layer_height", &[true]),
        ["layer_height=0.32"]
    );
    // "Ignore" keeps what was typed.
    assert!(changes(&json("0.4"), "layer_height", &[false]).is_empty());
    assert_eq!(
        changes(&json("0.05"), "layer_height", &[true]),
        ["layer_height=0.08"]
    );
}

#[test]
fn no_gap_is_offered_for_an_interface_of_its_own_filament() {
    let json = |material: &str| {
        format!(
            r#"{{"enable_support": "1", "support_interface_filament": "2", "support_top_z_distance": "0.2",
                "detect_overhang_wall": "1", "filament_is_support": ["0", "{material}"]}}"#
        )
    };
    let key = "support_interface_filament";
    assert_eq!(
        changes(&json("0"), key, &[true]),
        ["support_top_z_distance=0"]
    );
    let soluble = changes(&json("1"), key, &[true]);
    assert!(soluble.contains(&"support_interface_pattern=rectilinear_interlaced".to_owned()));
    // No is remembered for that pair of filaments.
    let no = settled(&json("0"), key, &[false]).unwrap();
    assert_eq!((no.declined, no.changes.len()), (Some((2, 1)), 0));
    let kept = BTreeSet::from([(2, 1)]);
    assert_eq!(
        settle(edit(&json("0"), key, &kept), &[]),
        Ok(Outcome::default())
    );
    // The distance itself is never argued with.
    assert!(changes(&json("0"), "support_top_z_distance", &[]).is_empty());
}

#[test]
fn an_interlock_has_the_layers_it_weaves_or_is_off() {
    let json = r#"{"support_interface_interlock": "1", "support_interface_interlock_layers": "3",
        "support_interface_top_layers": "2", "support_interface_bottom_layers": "1"}"#;
    let key = "support_interface_interlock";
    let text = asked(json, key, &[]);
    assert!(
        text.starts_with("Interlock needs 4 interface layers"),
        "{text}"
    );
    assert!(text.contains("Raise Top interface layers from 2 to 4?"));
    assert_eq!(
        changes(json, key, &[true]),
        [
            "support_interface_bottom_layers=4",
            "support_interface_top_layers=4"
        ]
    );
    assert_eq!(
        changes(json, key, &[false]),
        ["support_interface_interlock=0"]
    );
    // Turned off for the matching, it needs no layers either.
    let both = r#"{"support_interface_interlock": "1", "support_filament_matching": "1",
        "support_interface_top_layers": "2"}"#;
    assert_eq!(
        changes(both, key, &[false]),
        ["support_interface_interlock=0"]
    );
}

/// Tab.cpp, `dithering_local_z_mode`: its two settings go on and off with
/// it, thin layers and layers of varying heights are spoken of.
#[test]
fn subdividing_mixed_layers_brings_its_settings_and_its_notices() {
    let key = "dithering_local_z_mode";
    assert_eq!(
        changes(
            r#"{"dithering_local_z_mode":"1","dithering_local_z_infill":"0","layer_height":"0.2"}"#,
            key,
            &[]
        ),
        ["dithering_local_z_infill=1"]
    );
    assert_eq!(
        changes(
            r#"{"dithering_local_z_mode":"0","dithering_local_z_infill":"1","dithering_local_z_whole_objects":"1"}"#,
            key,
            &[]
        ),
        [
            "dithering_local_z_infill=0",
            "dithering_local_z_whole_objects=0"
        ]
    );
    let thin = r#"{"dithering_local_z_mode":"1","layer_height":"0.1"}"#;
    assert!(asked(thin, key, &[]).starts_with("The current layer height is 0.1 mm or below."));
    assert_eq!(changes(thin, key, &[true]).len(), 1);
    let none = BTreeSet::new();
    let both = Edit {
        adaptive: true,
        prints: Vec::new(),
        ..edit(thin, key, &none)
    };
    assert_eq!(
        settle(both, &[true]).unwrap_err().text,
        subdivided_and_variable()
    );
    // The height set later, with it on: said too, but not twice for one
    // that is outside the printer's limits.
    let on = r#"{"dithering_local_z_mode":"1","layer_height":"0.1","min_layer_height":["0.08"],"max_layer_height":["0.3"]}"#;
    assert!(asked(on, "layer_height", &[]).starts_with("Subdivide Mixing Layers is enabled."));
    let outside = r#"{"dithering_local_z_mode":"1","layer_height":"0.05","min_layer_height":["0.08"],"max_layer_height":["0.3"]}"#;
    assert!(settled(outside, "layer_height", &[false]).is_ok());
}
