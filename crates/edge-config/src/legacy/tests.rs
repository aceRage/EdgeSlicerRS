//! Against the reference's own cases
//! (tests/libslic3r/test_bambu_import_renames.cpp).

use super::*;
use crate::{Settings, bambu};

fn read(json: &str) -> Settings {
    Settings::from_json(json).unwrap()
}

/// The one value `key` is read as from `json`, "" for none.
fn one(json: &str, key: &str) -> String {
    read(json).text(key).unwrap_or_default().to_owned()
}

fn many(json: &str, key: &str) -> Vec<String> {
    match read(json).get(key) {
        Some(Value::Many(items)) => items.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

/// How what `json` has no counterpart for is told.
fn told(json: &str) -> Vec<String> {
    bambu::without_counterpart(&read(json), 1)
}

#[test]
fn bambu_studios_names_are_read_as_ours() {
    for (theirs, ours, value) in [
        ("sparse_infill_anchor", "infill_anchor", "400%"),
        ("sparse_infill_anchor_max", "infill_anchor_max", "20"),
        (
            "no_slow_down_for_cooling_on_outwalls",
            "dont_slow_down_outer_wall",
            "1",
        ),
        ("role_base_wipe_speed", "role_based_wipe_speed", "0"),
        ("enable_support_ironing", "support_ironing", "1"),
        ("prime_tower_rib_width", "wipe_tower_rib_width", "8"),
        (
            "prime_tower_extra_rib_length",
            "wipe_tower_extra_rib_length",
            "4",
        ),
        ("prime_tower_fillet_wall", "wipe_tower_fillet_wall", "1"),
        ("ironing_direction", "ironing_angle", "45"),
        ("process_notes", "notes", "a note"),
    ] {
        let json = format!(r#"{{"{theirs}": "{value}"}}"#);
        assert_eq!(one(&json, ours), value, "{theirs}");
        assert_eq!(read(&json).get(theirs), None, "{theirs}");
        assert!(told(&json).is_empty(), "{theirs}");
    }
    // A list is a list still, and in the scalar's form when it is one.
    let slow = r#"{"no_slow_down_for_cooling_on_outwalls": ["1", "0"]}"#;
    assert_eq!(many(slow, "dont_slow_down_outer_wall"), ["1", "0"]);
    assert_eq!(
        many(
            r#"{"chamber_temperatures": ["60", "45"]}"#,
            "chamber_temperature"
        ),
        ["60", "45"]
    );
}

#[test]
fn values_with_another_meaning_are_turned() {
    for (theirs, value, ours, is) in [
        ("top_one_wall_type", "not apply", "only_one_wall_top", "0"),
        ("top_one_wall_type", "all top", "only_one_wall_top", "1"),
        ("top_one_wall_type", "topmost", "only_one_wall_top", "1"),
        ("prime_tower_rib_wall", "1", "wipe_tower_wall_type", "rib"),
        (
            "prime_tower_rib_wall",
            "0",
            "wipe_tower_wall_type",
            "rectangle",
        ),
        ("prime_tower_skip_points", "0", "wipe_tower_wall_gap", "0"),
    ] {
        let json = format!(r#"{{"{theirs}": "{value}"}}"#);
        assert_eq!(one(&json, ours), is, "{theirs} {value}");
    }
    assert_eq!(
        many(
            r#"{"filament_colour_type": ["0", "1"]}"#,
            "filament_colour_mode"
        ),
        ["1", "0"]
    );
    assert_eq!(
        many(
            r##"{"filament_multi_colour": ["#FF0000 #00FF00", "#0000FF"]}"##,
            "filament_multi_colors"
        ),
        ["#FF0000|#00FF00", "#0000FF"]
    );
}

#[test]
fn choices_spelt_otherwise_are_read() {
    for (key, theirs, ours) in [
        ("sparse_infill_pattern", "2dlattice", "lateral-lattice"),
        ("sparse_infill_pattern", "zig-zag", "rectilinear"),
        ("top_surface_pattern", "zig-zag", "rectilinear"),
        ("ironing_pattern", "zig-zag", "rectilinear"),
        ("support_style", "tree_organic", "organic"),
        ("ensure_vertical_shell_thickness", "enabled", "ensure_all"),
        (
            "ensure_vertical_shell_thickness",
            "partial",
            "ensure_moderate",
        ),
        ("ensure_vertical_shell_thickness", "disabled", "none"),
        // Ours already.
        (
            "ensure_vertical_shell_thickness",
            "ensure_moderate",
            "ensure_moderate",
        ),
        ("sparse_infill_pattern", "gyroid", "gyroid"),
        // Neither's: as it stands, for whoever reads it to say.
        (
            "sparse_infill_pattern",
            "no such pattern",
            "no such pattern",
        ),
    ] {
        let json = format!(r#"{{"{key}": "{theirs}"}}"#);
        assert_eq!(one(&json, key), ours, "{key} {theirs}");
        // As a list of one, as a filament's file may have it.
        let json = format!(r#"{{"{key}": ["{theirs}"]}}"#);
        assert_eq!(read(&json).texts(key).unwrap(), [ours], "{key} {theirs}");
    }
}

/// What has no counterpart is not read, is said, and goes out again.
#[test]
fn a_value_without_a_counterpart_is_kept_apart_and_said() {
    let json = r#"{"prime_tower_rib_wall": "2", "wall_loops": "3"}"#;
    let settings = read(json);
    assert_eq!(settings.get("wipe_tower_wall_type"), None);
    assert_eq!(settings.get("prime_tower_rib_wall"), None);
    let notes = told(json);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("prime_tower_rib_wall (wipe_tower_wall_type here) \"2\": "));

    let json = r#"{"draft_shield": "enabled", "ironing_pattern": "ironingarchimedeanspiral"}"#;
    assert_eq!(one(json, "ironing_pattern"), "");
    let notes = told(json);
    assert!(
        notes[0].starts_with("ironing_pattern \"ironingarchimedeanspiral\": "),
        "{notes:?}"
    );
    assert!(notes[0].contains("rectilinear"), "{notes:?}");

    // Set here since: nothing is left to say, whichever way it is set.
    let mut settings = read(json);
    settings.insert("ironing_pattern", Value::One("concentric".into()));
    assert!(bambu::without_counterpart(&settings, 1).is_empty());
    let mut settings = read(json);
    settings.overlay(&read(r#"{"ironing_pattern": "concentric"}"#));
    assert!(bambu::without_counterpart(&settings, 1).is_empty());
    let mut child = read(r#"{"ironing_pattern": "concentric"}"#);
    child.inherit(&read(json), |_| false);
    assert!(bambu::without_counterpart(&child, 1).is_empty());
    // Inherited where nothing is set over it.
    let mut child = read("{}");
    child.inherit(&read(json), |_| false);
    assert_eq!(bambu::without_counterpart(&child, 1).len(), 1);

    // Read as nearly the same, and said too.
    let notes = told(r#"{"top_one_wall_type": "topmost"}"#);
    assert!(notes[0].contains("only_one_wall_top on"), "{notes:?}");
}

#[test]
fn ours_wins_whichever_comes_first() {
    for json in [
        r#"{"infill_anchor": "1", "sparse_infill_anchor": "2"}"#,
        r#"{"sparse_infill_anchor": "2", "infill_anchor": "1"}"#,
    ] {
        assert_eq!(one(json, "infill_anchor"), "1");
        assert!(told(json).is_empty());
    }
    let pair = |key: &str, value: &str| (key.to_owned(), value.to_owned());
    let ours = pair("infill_anchor", "1");
    let theirs = pair("sparse_infill_anchor", "2");
    for pairs in [
        vec![ours.clone(), theirs.clone()],
        vec![theirs, ours.clone()],
    ] {
        assert_eq!(renamed(pairs), (vec![ours.clone()], Vec::new()));
    }
}

#[test]
fn lists_of_another_length_are_read() {
    // One value here, a list there: the same throughout is that one, of
    // numbers that differ the first counts, a choice is refused.
    assert_eq!(
        one(r#"{"sparse_infill_anchor": ["3", "3"]}"#, "infill_anchor"),
        "3"
    );
    assert_eq!(
        one(r#"{"ironing_direction": ["45", "90"]}"#, "ironing_angle"),
        "45"
    );
    // As shipped Prusa profiles have it.
    assert_eq!(
        one(r#"{"sparse_infill_anchor": "2,5"}"#, "infill_anchor"),
        "2"
    );
    let json = r#"{"prime_tower_rib_wall": ["1", "0"]}"#;
    assert_eq!(one(json, "wipe_tower_wall_type"), "");
    assert_eq!(told(json).len(), 1);
    assert_eq!(
        one(
            r#"{"support_style": ["tree_organic", "tree_organic"]}"#,
            "support_style"
        ),
        "organic"
    );
    // An empty list is no value.
    assert_eq!(
        one(r#"{"prime_tower_rib_wall": []}"#, "wipe_tower_wall_type"),
        ""
    );
    // A list here, one value there; "nil" is an entry that says nothing;
    // one entry refused refuses all.
    assert_eq!(
        many(
            r#"{"filament_colour_type": ["nil", "0"]}"#,
            "filament_colour_mode"
        ),
        ["nil", "1"]
    );
    let json = r#"{"filament_colour_type": ["0", "7"]}"#;
    assert_eq!(read(json).get("filament_colour_mode"), None);
    assert_eq!(told(json).len(), 1);
}

#[test]
fn an_object_sets_them_as_text() {
    let read = |pairs: &[(&str, &str)]| {
        renamed(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        )
    };
    let (ours, unread) = read(&[
        ("wall_loops", "3"),
        ("sparse_infill_pattern", "2dlattice"),
        ("no_slow_down_for_cooling_on_outwalls", "1,0"),
        ("top_one_wall_type", "not apply"),
        ("support_type", "hybrid(auto)"),
        ("support_style", "default"),
        ("ironing_pattern", "ironingarchimedeanspiral"),
    ]);
    let ours: Vec<(&str, &str)> = ours.iter().map(|(k, v)| (&**k, &**v)).collect();
    assert_eq!(
        ours,
        [
            ("wall_loops", "3"),
            ("sparse_infill_pattern", "lateral-lattice"),
            ("dont_slow_down_outer_wall", "1,0"),
            ("only_one_wall_top", "0"),
            ("support_type", "tree(auto)"),
            ("support_style", "tree_hybrid"),
        ]
    );
    assert_eq!(unread.len(), 1);
    assert_eq!(super::unread(&unread[0].0), Some("ironing_pattern"));
    assert_eq!(stands_for(&unread[0].0), "ironing_pattern");
    // Texts with their quotes.
    let (ours, _) = read(&[("filament_multi_colour", r##""#FF0000 #00FF00";#0000FF"##)]);
    assert_eq!(ours[0].1, "#FF0000|#00FF00;#0000FF");
}

#[test]
fn older_names_and_values_are_todays() {
    for (old, value, today, is) in [
        ("enable_wipe_tower", "1", "enable_prime_tower", "1"),
        ("wipe_tower_width", "35", "prime_tower_width", "35"),
        ("infill_extruder", "2", "sparse_infill_filament", "2"),
        ("support_material_angle", "30", "support_angle", "30"),
        ("cooling", "1", "slow_down_for_layer_cooling", "1"),
        ("timelapse_type", "2", "timelapse_type", "0"),
        ("support_type", "normal", "support_type", "normal(manual)"),
        ("support_type", "tree", "support_type", "tree(manual)"),
        (
            "support_base_pattern",
            "none",
            "support_base_pattern",
            "hollow",
        ),
        ("ironing_angle", "-1", "ironing_angle", "0"),
        (
            "overhang_fan_threshold",
            "5%",
            "overhang_fan_threshold",
            "10%",
        ),
        (
            "bottom_surface_pattern",
            "globalmonotonicline",
            "bottom_surface_pattern",
            "monotonicline",
        ),
        (
            "ensure_vertical_shell_thickness",
            "1",
            "ensure_vertical_shell_thickness",
            "ensure_all",
        ),
        ("stabilizer_supports", "true", "stabilizer_supports", "auto"),
        (
            "enable_power_loss_recovery",
            "0",
            "enable_power_loss_recovery",
            "disable",
        ),
        ("draft_shield", "limited", "draft_shield", "disabled"),
        (
            "reduce_infill_retraction",
            "1",
            "reduce_infill_retraction_mode",
            "Enabled",
        ),
        (
            "support_interface_filament_source",
            "nearest_wall",
            "support_filament_matching",
            "1",
        ),
        (
            "wall_infill_order",
            "outer wall/inner wall/infill",
            "wall_sequence",
            "outer wall/inner wall",
        ),
    ] {
        assert_eq!(
            one(&format!(r#"{{"{old}": "{value}"}}"#), today),
            is,
            "{old} {value}"
        );
    }
    assert_eq!(
        many(
            r#"{"extruder_type": ["DirectDrive", "Bowden"]}"#,
            "extruder_type"
        ),
        ["Direct Drive", "Bowden"]
    );
    let first = read(r#"{"wall_infill_order": "infill/inner wall/outer wall"}"#);
    assert_eq!(first.text("wall_sequence"), Some("inner wall/outer wall"));
    assert_eq!(first.text("is_infill_first"), Some("1"));
    // The names of what was changed, each whole.
    assert_eq!(
        many(
            r#"{"different_settings_to_system": ["sparse_infill_anchor;sparse_infill_anchor_max;wall_loops", "", "chamber_temperatures"]}"#,
            "different_settings_to_system"
        ),
        [
            "infill_anchor;infill_anchor_max;wall_loops",
            "",
            "chamber_temperature"
        ]
    );
}

/// `load_fallbacks`: Bambu's radius also stands for ours, which it calls so
/// where the file has none.
#[test]
fn bambus_radius_stands_in_for_ours() {
    let alone = read(r#"{"extruder_clearance_max_radius": "73"}"#);
    assert_eq!(alone.text("extruder_clearance_radius"), Some("73"));
    let both =
        read(r#"{"extruder_clearance_max_radius": "96", "extruder_clearance_radius": "49"}"#);
    assert_eq!(both.text("extruder_clearance_radius"), Some("49"));
    assert_eq!(both.text("extruder_clearance_max_radius"), Some("96"));
}

#[test]
fn a_shipped_preset_keeps_its_towers_gaps() {
    let json = r#"{"prime_tower_skip_points": "0", "prime_tower_rib_wall": "1"}"#;
    let shipped = Settings::from_shipped_json(json).unwrap();
    assert_eq!(shipped.get("wipe_tower_wall_gap"), None);
    assert_eq!(shipped.text("wipe_tower_wall_type"), Some("rib"));
    assert_eq!(one(json, "wipe_tower_wall_gap"), "0");
}

/// Our own and Orca's names are read as they were.
#[test]
fn our_own_settings_stay_as_they_are() {
    let mut own = Settings::default();
    for (key, value) in crate::reference_defaults().iter() {
        own.insert(key, value.clone());
    }
    let found: BTreeMap<String, Value> = (own.iter())
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect();
    let again = read_all(found.clone(), Source::File);
    let changed: Vec<_> = (found.iter())
        .filter(|(key, value)| again.get(*key) != Some(*value))
        .collect();
    assert!(changed.is_empty(), "{changed:?}");
    assert_eq!(found.len(), again.len());
}

/// Bambu's project out again: every value as it came.
#[test]
fn a_bambu_project_goes_out_as_it_came() {
    let json = r##"{"nozzle_diameter": ["0.4"], "filament_colour": ["#FF0000", "#00FF00"],
        "sparse_infill_anchor": "300%", "sparse_infill_anchor_max": "12",
        "no_slow_down_for_cooling_on_outwalls": ["1", "0"], "role_base_wipe_speed": "0",
        "enable_support_ironing": "1", "sparse_infill_pattern": "2dlattice",
        "support_style": "tree_organic", "ensure_vertical_shell_thickness": "partial",
        "top_one_wall_type": "topmost", "prime_tower_rib_wall": "1",
        "prime_tower_skip_points": "0", "ironing_direction": "45",
        "ironing_pattern": "ironingarchimedeanspiral", "filament_colour_type": ["0", "1"],
        "filament_multi_colour": ["#FF0000 #00FF00", "#00FF00"],
        "infill_rotate_step": "30", "conformal_infill": "1"}"##;
    let raw: serde_json::Value = serde_json::from_str(json).unwrap();
    let settings = read(json);
    let mut ctx = bambu::Context::of(&settings);
    let out = bambu::convert_project(&settings, &mut ctx, &mut bambu::Report::default());
    for (key, value) in raw.as_object().unwrap() {
        let is: Vec<&str> = match value {
            serde_json::Value::Array(items) => items.iter().filter_map(|v| v.as_str()).collect(),
            one => vec![one.as_str().unwrap()],
        };
        let went = out.get(key).unwrap_or_else(|| panic!("{key} is lost"));
        assert_eq!(went.values, is, "{key}");
    }
}

/// BambuConfigCompat.cpp `translate_nil_array`.
#[test]
fn a_nozzle_a_setting_does_not_apply_to_takes_a_value_of_the_list() {
    let speeds = |list: &str| {
        many(
            &format!(r#"{{"outer_wall_speed": {list}}}"#),
            "outer_wall_speed",
        )
    };
    assert_eq!(
        speeds(r#"["120", "nil", "200", "nil"]"#),
        ["120", "120", "200", "200"]
    );
    assert_eq!(
        speeds(r#"["nil", "nil", "200", "nil"]"#),
        ["200", "200", "200", "200"]
    );
    // One value here: what most have, the first of as many.
    let one = |list: &str| {
        one(
            &format!(r#"{{"top_solid_infill_flow_ratio": {list}}}"#),
            "top_solid_infill_flow_ratio",
        )
    };
    assert_eq!(one(r#"["nil", "1", "0.9", "0.9"]"#), "0.9");
    assert_eq!(one(r#"["nil", "1", "0.9"]"#), "1");
    // Nothing is made up: what is inherited, or the default, stands.
    let none = read(r#"{"outer_wall_speed": ["nil", "nil"]}"#);
    assert_eq!(none.get("outer_wall_speed"), None);
    // A filament's own over its printer's keeps its "nil", which says so;
    // a text is a text.
    for key in [
        "filament_retraction_length",
        "filament_notes",
        "filament_z_hop",
    ] {
        assert_eq!(
            many(&format!(r#"{{"{key}": ["0.4", "nil"]}}"#), key),
            ["0.4", "nil"]
        );
    }
}

/// `translate_nil_override` (tests/libslic3r/test_bambu_nil_override.cpp).
#[test]
fn an_objects_nozzle_a_setting_does_not_apply_to_takes_what_it_is_on() {
    let project = read(r#"{"outer_wall_speed": ["1", "2", "3", "4"], "inner_wall_speed": ["9"]}"#);
    // As the entry of an object is held: with its "nil"s still.
    let mut held = Settings::default();
    held.insert(
        "outer_wall_speed",
        Value::Many(["nil", "20", "nil", "nil"].map(str::to_owned).to_vec()),
    );
    let set = |key: &str, value: &str| vec![(key.to_owned(), value.to_owned())];
    let mut part = set("outer_wall_speed", "nil,nil,30,nil");
    assert!(settle_nil(&mut part, &[&held, &project]));
    assert_eq!(part, set("outer_wall_speed", "1,20,30,4"));
    // Nothing of that length to take one from: its own.
    let mut lone = set("inner_wall_speed", "nil,50");
    assert!(settle_nil(&mut lone, &[&project]));
    assert_eq!(lone, set("inner_wall_speed", "50,50"));
    // Set for no nozzle at all.
    let mut none = set("outer_wall_speed", "nil,nil");
    assert!(settle_nil(&mut none, &[&project]));
    assert!(none.is_empty());
    let mut plain = set("outer_wall_speed", "5");
    assert!(!settle_nil(&mut plain, &[&project]));
    assert_eq!(plain, set("outer_wall_speed", "5"));
}

/// A project saved from its settled settings, which hold only what ours
/// knows, goes to Bambu Studio with what only it has.
#[test]
fn what_only_bambu_studio_has_goes_back_with_the_project() {
    let opened = read(
        r#"{"infill_rotate_step": "30", "top_one_wall_type": "topmost", "fan_direction": "left",
            "ironing_pattern": "ironingarchimedeanspiral", "wall_loops": "3"}"#,
    );
    let settled = r#"{"only_one_wall_top": "1", "ironing_pattern": "concentric"}"#;
    let mut saved = read(settled);
    bambu::carry(&opened, &mut saved);
    assert_eq!(saved.text("infill_rotate_step"), Some("30"));
    // The printer's own, a value set here since, and what the person took
    // out are not brought back.
    for key in ["fan_direction", "wall_loops"] {
        assert_eq!(saved.get(key), None, "{key}");
    }
    assert_eq!(saved.text("ironing_pattern"), Some("concentric"));
    let out = |saved: &Settings, key: &str| {
        let mut ctx = bambu::Context::of(saved);
        bambu::convert_project(saved, &mut ctx, &mut bambu::Report::default())
            .get(key)
            .map(|value| value.values.concat())
    };
    assert_eq!(out(&saved, "top_one_wall_type").as_deref(), Some("topmost"));
    assert_eq!(
        out(&saved, "ironing_pattern").as_deref(),
        Some("concentric")
    );
    // Turned off here since.
    let mut saved = read(r#"{"only_one_wall_top": "0"}"#);
    bambu::carry(&opened, &mut saved);
    assert_eq!(
        out(&saved, "top_one_wall_type").as_deref(),
        Some("not apply")
    );
}

/// What only Bambu Studio has is said where it asks for something this
/// engine does not do, and not where it asks for what is done here anyway
/// or by a setting of ours.
#[test]
fn what_only_bambu_studio_has_is_said_where_it_is_not_done() {
    for quiet in [
        r#"{"seam_placement_away_from_overhangs": "1"}"#,
        r#"{"monotonic_travel_into_wall": "0%", "top_surface_pattern": "monotonicline"}"#,
        r#"{"monotonic_travel_into_wall": "100%", "top_surface_pattern": "monotonic",
            "bottom_surface_pattern": "monotonic"}"#,
        r#"{"bed_temperature_formula": "by_highest_temp"}"#,
        r#"{"overhang_threshold_participating_cooling": ["95%", "100%"]}"#,
        r#"{"filament_scarf_seam_type": ["all"], "filament_scarf_height": ["10%"],
            "filament_scarf_gap": ["0%"], "override_filament_scarf_seam_setting": "0"}"#,
        r#"{"filament_scarf_seam_type": ["none"], "filament_scarf_gap": ["5%"]}"#,
        r#"{"filament_scarf_seam_type": ["all"], "filament_scarf_gap": ["5%"],
            "override_filament_scarf_seam_setting": "1"}"#,
        r#"{"skirt_per_object": "0", "print_sequence": "by object"}"#,
        r#"{"detect_floating_vertical_shell": "0", "smooth_speed_discontinuity_area": "0"}"#,
    ] {
        let said = bambu::without_counterpart(&read(quiet), 2);
        assert!(said.is_empty(), "{quiet}: {said:?}");
    }
    for (json, named) in [
        (
            r#"{"monotonic_travel_into_wall": "100%", "bottom_surface_pattern": "monotonicline"}"#,
            "monotonic_travel_into_wall \"100%\"",
        ),
        (
            r#"{"overhang_threshold_participating_cooling": ["100%", "50%"]}"#,
            "overhang_threshold_participating_cooling \"50%\"",
        ),
        (
            r#"{"filament_scarf_seam_type": ["none", "all"], "filament_scarf_gap": ["0", "5%"]}"#,
            "filament_scarf_gap \"5%\"",
        ),
        (r#"{"print_in_clockwise": "1"}"#, "print_in_clockwise \"1\""),
    ] {
        let said = bambu::without_counterpart(&read(json), 2);
        assert_eq!(said.len(), 1, "{json}: {said:?}");
        assert!(said[0].ends_with(named), "{said:?}");
    }
}
