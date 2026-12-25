//! The values of the reference's own tests (tests/libslic3r/test_print_settings_carry.cpp).

use super::*;

const STANDARD: &str = "Direct Drive Standard";
const HIGH: &str = "Direct Drive High Flow";
const E3D: &str = "Direct Drive E3D High Flow";
const TPU: &str = "Direct Drive TPU High Flow";

/// Settings of `key=value`; a value with a `;` is a list.
fn of(pairs: &[(&str, &str)]) -> Settings {
    let mut out = Settings::default();
    for (key, value) in pairs {
        let value = match value.contains(';') {
            true => Value::Many(
                value
                    .split(';')
                    .filter(|own| !own.is_empty())
                    .map(str::to_owned)
                    .collect(),
            ),
            false => Value::One((*value).to_owned()),
        };
        out.insert(*key, value);
    }
    out
}

fn on_top(under: &Settings, carried: &Carried) -> Settings {
    let mut out = under.clone();
    for (key, value) in &carried.set {
        out.insert(key.clone(), value.clone());
    }
    out
}

fn text(settings: &Settings, key: &str) -> String {
    items(held(settings, key).expect("a setting")).join(";")
}

fn onto(to: &Settings, from: &Settings) -> Settings {
    on_top(to, &carry(from, to, &Settings::default(), true, true))
}

fn x1c() -> Settings {
    of(&[
        ("wall_loops", "4"),
        ("sparse_infill_density", "25%"),
        ("line_width", "0.42"),
        ("outer_wall_line_width", "0.42"),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("support_top_z_distance", "0.2"),
        ("outer_wall_speed", "200;"),
        ("standby_temperature_delta", "-5"),
        ("ooze_prevention", "0"),
        ("enable_prime_tower", "1"),
        ("prime_tower_width", "35"),
        ("wipe_tower_rotation_angle", "0"),
        ("filename_format", "x1c"),
        ("enable_arc_fitting", "1"),
        ("print_extruder_variant", "x1c;"),
    ])
}

fn u1() -> Settings {
    of(&[
        ("wall_loops", "2"),
        ("sparse_infill_density", "15%"),
        ("line_width", "0.22"),
        ("outer_wall_line_width", "0.22"),
        ("layer_height", "0.1"),
        ("initial_layer_print_height", "0.1"),
        ("support_top_z_distance", "0.1"),
        ("outer_wall_speed", "150;"),
        ("standby_temperature_delta", "-150"),
        ("ooze_prevention", "1"),
        ("enable_prime_tower", "0"),
        ("prime_tower_width", "60"),
        ("wipe_tower_rotation_angle", "90"),
        ("filename_format", "u1"),
        ("enable_arc_fitting", "0"),
        ("print_extruder_variant", "u1;"),
    ])
}

fn speeds(ids: &str, variants: &[&str], speeds: &str) -> Settings {
    let variants = format!("{};", variants.join(";"));
    of(&[
        ("print_extruder_id", ids),
        ("print_extruder_variant", &variants),
        ("initial_layer_speed", speeds),
        ("overhang_2_4_speed", speeds),
    ])
}

#[test]
fn whose_a_setting_is() {
    for key in [
        "inherits",
        "compatible_printers",
        "print_extruder_id",
        "process_flow_support",
        "ooze_prevention",
        "prime_tower_brim_width",
        "wipe_tower_x",
        "timelapse_type",
        "exclude_object",
        "default_jerk",
        "xy_hole_compensation",
        "elefant_foot_layers_density",
    ] {
        assert!(is_printers_own(key), "{key}");
    }
    for key in [
        "wall_loops",
        "outer_wall_speed",
        "layer_height",
        "line_width",
        "default_acceleration",
        "brim_width",
    ] {
        assert!(!is_printers_own(key), "{key}");
    }
    for key in [
        "line_width",
        "support_line_width",
        "layer_height",
        "support_bottom_z_distance",
    ] {
        assert!(is_nozzles_own(key), "{key}");
    }
    for key in ["wall_loops", "outer_wall_speed", "top_shell_thickness"] {
        assert!(!is_nozzles_own(key), "{key}");
    }
    for key in [
        "default_acceleration",
        "initial_layer_travel_acceleration",
        "travel_speed",
        "travel_speed_z",
    ] {
        assert!(is_motion(key), "{key}");
    }
    for key in ["overhang_ramp_acceleration", "outer_wall_speed"] {
        assert!(!is_motion(key), "{key}");
    }
    // Names of settings there are, but for what only the reference's presets carry.
    let known: Vec<&str> = preset_options(Kind::Process).collect();
    for key in NOZZLES_OWN.iter().chain([&CHOSEN_ON]) {
        assert!(known.contains(key), "{key}");
    }
}

#[test]
fn nozzles_of_one_size() {
    assert!(same_nozzle_size(&[0.4], &[0.4, 0.4, 0.4, 0.4]));
    assert!(same_nozzle_size(&[0.4], &[0.4000000001]));
    for (old, new) in [
        (&[0.4][..], &[0.2][..]),
        (&[0.4], &[0.4, 0.6]),
        (&[0.4, 0.6], &[0.4]),
        (&[], &[0.4]),
        (&[0.4], &[]),
    ] {
        assert!(!same_nozzle_size(old, new), "{old:?} {new:?}");
    }
}

#[test]
fn all_but_the_printers_own_goes_along() {
    let carried = carry(&x1c(), &u1(), &Settings::default(), true, true);
    let now = on_top(&u1(), &carried);
    for (key, value) in [
        ("wall_loops", "4"),
        ("sparse_infill_density", "25%"),
        ("line_width", "0.42"),
        ("layer_height", "0.2"),
        ("support_top_z_distance", "0.2"),
        ("outer_wall_speed", "200"),
        ("standby_temperature_delta", "-150"),
        ("enable_prime_tower", "0"),
        ("prime_tower_width", "60"),
        ("filename_format", "u1"),
        ("enable_arc_fitting", "0"),
    ] {
        assert_eq!(text(&now, key), value, "{key}");
    }
    assert_eq!(carried.set.len(), 8, "{:?}", carried.set);
    // A nozzle of another size keeps its widths and heights.
    let carried = carry(&x1c(), &u1(), &Settings::default(), false, true);
    let set: Vec<&str> = carried.set.keys().map(String::as_str).collect();
    assert_eq!(
        set,
        ["outer_wall_speed", "sparse_infill_density", "wall_loops"]
    );
    assert_eq!(
        carry(&x1c(), &x1c(), &Settings::default(), true, true),
        Carried::default()
    );
}

#[test]
fn accelerations_stay_with_the_model() {
    let from = of(&[
        ("default_acceleration", "9000;"),
        ("travel_speed", "400;"),
        ("outer_wall_speed", "90;"),
    ]);
    let to = of(&[
        ("default_acceleration", "5000;"),
        ("travel_speed", "500;"),
        ("outer_wall_speed", "150;"),
    ]);
    let set = |same_model| {
        let carried = carry(&from, &to, &Settings::default(), true, same_model);
        carried.set.into_keys().collect::<Vec<_>>()
    };
    assert_eq!(set(false), ["outer_wall_speed"]);
    assert_eq!(
        set(true),
        ["default_acceleration", "outer_wall_speed", "travel_speed"]
    );
    // On, the one near overhangs goes along to every printer; off, never.
    let with = |own: &str| of(&[("overhang_ramp_acceleration", own)]);
    let near = |from: &str, to: &str| {
        let carried = carry(&with(from), &with(to), &Settings::default(), true, false);
        carried
            .set
            .get("overhang_ramp_acceleration")
            .map(|own| items(own).join(";"))
    };
    assert_eq!(near("800;", "0;").as_deref(), Some("800"));
    assert_eq!(near("0;", "500;"), None);
}

#[test]
fn a_flows_value_goes_to_that_flow() {
    let one = speeds("1;", &[STANDARD], "30;");
    let h2s = speeds("1;1;1", &[STANDARD, HIGH, E3D], "50;51;52");
    let h2d = speeds(
        "1;1;1;2;2;2;2",
        &[STANDARD, HIGH, E3D, STANDARD, HIGH, TPU, E3D],
        "50;51;52;53;54;55;56",
    );
    for (to, from, expected) in [
        (&h2s, &one, "30;51;52"),
        (&h2d, &one, "30;51;52;30;54;55;56"),
        (&h2d, &h2s, "50;51;52;50;51;55;52"),
        (&h2s, &h2d, "50;51;52"),
        (
            &one,
            &speeds("1;1;1", &[STANDARD, HIGH, E3D], "41;42;43"),
            "41",
        ),
    ] {
        assert_eq!(text(&onto(to, from), "initial_layer_speed"), expected);
    }
    // A Bambu printer's variants and the U1's flows.
    let flows = of(&[
        ("process_flow_support", "standard;high_flow"),
        ("initial_layer_speed", "20;21"),
    ]);
    let there = onto(&flows, &h2s);
    assert_eq!(text(&there, "initial_layer_speed"), "50;51");
    assert_eq!(text(&onto(&h2s, &there), "initial_layer_speed"), "50;51;52");
    // A list of a length no layout has: its first is the standard flow's.
    let odd = of(&[("outer_wall_speed", "10;20")]);
    assert_eq!(text(&onto(&odd, &x1c()), "outer_wall_speed"), "200;20");
}

#[test]
fn never_a_combination_the_page_rewrites() {
    let support = |kind: &str, style: &str| {
        of(&[
            ("enable_support", "1"),
            ("support_type", kind),
            ("support_style", style),
        ])
    };
    let to = support("normal(auto)", "grid");
    let carried = carry(
        &support("normal(auto)", "tree_hybrid"),
        &to,
        &Settings::default(),
        true,
        true,
    );
    assert!(carried.set.is_empty());
    assert_eq!(
        carried.put_off,
        BTreeMap::from([("support_style".to_owned(), Value::One("tree_hybrid".into()))])
    );
    let now = onto(&to, &support("tree(auto)", "tree_hybrid"));
    assert_eq!(
        (text(&now, "support_type"), text(&now, "support_style")),
        ("tree(auto)".into(), "tree_hybrid".into())
    );
    // One that breaks the rule itself is left at that.
    let now = onto(
        &support("normal(auto)", "tree_hybrid"),
        &support("normal(auto)", "tree_slim"),
    );
    assert_eq!(text(&now, "support_style"), "tree_slim");

    let vase = |spiral: &str, timelapse: &str, stabilizers: &str| {
        of(&[
            ("spiral_mode", spiral),
            ("wall_loops", "1"),
            ("top_shell_layers", "0"),
            ("sparse_infill_density", "0%"),
            ("timelapse_type", timelapse),
            ("stabilizer_supports", stabilizers),
        ])
    };
    assert_eq!(
        text(
            &onto(&vase("0", "1", "off"), &vase("1", "0", "off")),
            "spiral_mode"
        ),
        "0"
    );
    assert_eq!(
        text(
            &onto(&vase("0", "0", "off"), &vase("1", "0", "auto")),
            "spiral_mode"
        ),
        "0"
    );
    assert_eq!(
        text(
            &onto(&vase("0", "0", "off"), &vase("1", "0", "off")),
            "spiral_mode"
        ),
        "1"
    );

    let slope = |slope: &str, arcs: &str| {
        of(&[
            ("max_volumetric_extrusion_rate_slope", slope),
            ("enable_arc_fitting", arcs),
        ])
    };
    assert_eq!(
        text(
            &onto(&slope("0;", "1"), &slope("300;", "0")),
            "max_volumetric_extrusion_rate_slope"
        ),
        "0"
    );

    // Layers higher than the new printer lays.
    let printer = of(&[("max_layer_height", "0.28;")]);
    let carried = carry(
        &of(&[("layer_height", "0.32")]),
        &of(&[("layer_height", "0.2")]),
        &printer,
        true,
        true,
    );
    assert!(carried.set.is_empty() && carried.put_off.contains_key("layer_height"));
}
