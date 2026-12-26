//! What is said of a plate that slices all the same, by its settings alone.

use std::path::{Path, PathBuf};

use edge_3mf::PartKind;
use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    BadReset, Bed, Chosen, Failure, Grip, Model, Motion, NewPart, Overrides, Refusal, Sliced,
    Unwatched, Warning,
};
use edge_mesh::{Mesh, Transform, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks 2 mm high, the second in filament 2 where `two`.
fn blocks(two: bool) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([130.0, 130.0, 0.0], [142.0, 142.0, 2.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let more = Model::open(&path).unwrap();
    model.import(Some(&U1), &more, None).unwrap();
    if two {
        let second = model.objects()[1].id();
        model.set_filament(Some(&U1), second, 2).unwrap();
    }
    model
}

fn sliced(model: &Model, set: &str) -> Result<Sliced, Failure> {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)?;
    edge_engine::slice(job, &Unwatched)
}

#[test]
fn a_bed_as_warm_as_a_filament_softens_is_told_of() {
    let softened = |set: &str, two| {
        let sliced = sliced(&blocks(two), set).unwrap();
        sliced.gcode("then").unwrap().warnings
    };
    let warm = |at: u32, softens: &str| {
        format!(
            r#"{{"curr_bed_type": "Textured PEI Plate", "textured_plate_temp": ["{at}", "{at}"],
                "textured_plate_temp_initial_layer": ["{at}", "{at}"],
                "temperature_vitrification": {softens}}}"#
        )
    };
    let softens = r#"["60", "45"]"#;
    assert_eq!(softened(&warm(44, softens), true), []);
    // From the very degree on, and only what is printed.
    assert_eq!(
        softened(&warm(45, softens), true),
        [Warning::Softens(vec![2])]
    );
    assert_eq!(softened(&warm(45, softens), false), []);
    assert_eq!(
        softened(&warm(60, softens), true),
        [Warning::Softens(vec![1, 2])]
    );
    // Nothing known of the filament, nothing said.
    assert_eq!(softened(&warm(60, r#"["0"]"#), true), []);
    // By what the file says, whoever wrote it.
    let own = r#"{"curr_bed_type": "Textured PEI Plate", "textured_plate_temp": ["40"],
                  "textured_plate_temp_initial_layer": ["40"], "temperature_vitrification": ["60"],
                  "machine_end_gcode": "M140 S70 ; dry the next\nM140 S0"}"#;
    assert_eq!(softened(own, false), [Warning::Softens(vec![1])]);
}

#[test]
fn the_slicers_own_words_in_custom_g_code_are_told_of() {
    let one = blocks(false);
    let reserved = |set| -> Vec<Warning> {
        let all = warned(&one, set).into_iter();
        all.filter(|warning| matches!(warning, Warning::Reserved { .. }))
            .collect()
    };
    assert_eq!(reserved("{}"), []);
    let said = reserved(r#"{"machine_end_gcode": "G28\n;TYPE:Custom\nM84"}"#);
    assert_eq!(
        said,
        [Warning::Reserved {
            key: "machine_end_gcode",
            line: ";TYPE:Custom".to_owned()
        }]
    );
    let words = said[0].to_string();
    assert!(
        words.starts_with("machine_end_gcode: Following line \";TYPE:Custom\" contains"),
        "{words}"
    );
}

fn warned(model: &Model, set: &str) -> Vec<Warning> {
    sliced(model, set).unwrap().warnings
}

#[test]
fn motion_past_the_printers_limits_is_said_with_its_setting() {
    let model = blocks(false);
    assert_eq!(warned(&model, "{}"), []);
    let motion = |of, key| vec![Warning::Motion { of, key }];
    for (set, of, key) in [
        (
            r#""outer_wall_acceleration": "90000""#,
            Motion::Acceleration,
            "outer_wall_acceleration",
        ),
        // Over the outer wall's, 20000 by now.
        (
            r#""outer_wall_acceleration": "19000", "bridge_acceleration": "300%""#,
            Motion::Acceleration,
            "bridge_acceleration",
        ),
        (
            r#""travel_acceleration": "90000""#,
            Motion::Acceleration,
            "travel_acceleration",
        ),
        (
            r#""gcode_flavor": "marlin2", "before_layer_change_gcode": "G92 E0", "machine_max_acceleration_travel": ["5000"], "travel_acceleration": "9000""#,
            Motion::Travel,
            "travel_acceleration",
        ),
        (
            r#""default_jerk": "9", "infill_jerk": "900""#,
            Motion::Jerk,
            "infill_jerk",
        ),
        (
            r#""default_jerk": "9", "inner_wall_jerk": "1""#,
            Motion::LowJerk,
            "inner_wall_jerk",
        ),
    ] {
        assert_eq!(
            warned(&model, &format!("{{{set}}}")),
            motion(of, key),
            "{set}"
        );
    }
    // Jerk that is not set is not looked at.
    assert_eq!(
        warned(&model, r#"{"default_jerk": "0", "infill_jerk": "900"}"#),
        []
    );
}

#[test]
fn enforcers_without_supports_are_said() {
    let mut model = blocks(false);
    let object = model.objects()[0].id();
    let enforcer = NewPart {
        name: "Enforcer".into(),
        kind: PartKind::SupportEnforcer,
        mesh: Mesh::from_triangle_soup(cuboid([0.0; 3], [2.0; 3])),
        transform: Transform::IDENTITY,
    };
    model.add_part(Some(&U1), object, enforcer).unwrap();
    assert_eq!(warned(&model, "{}"), [Warning::PaintWithoutSupports]);
    assert_eq!(warned(&model, r#"{"enforce_support_layers": "2"}"#), []);
    assert_eq!(warned(&model, r#"{"enable_support": "1"}"#), []);
}

#[test]
fn filaments_and_patterns_that_do_not_go_together_are_said() {
    let two = blocks(true);
    let tower = r#""enable_prime_tower": "1", "filament_diameter": ["1.75", "2.85"]"#;
    assert_eq!(warned(&two, &format!("{{{tower}}}")), [Warning::Diameters]);
    assert_eq!(warned(&blocks(false), &format!("{{{tower}}}")), []);
    let hard = r#"{"required_nozzle_HRC": ["3", "60"], "nozzle_type": ["hardened_steel"]}"#;
    assert_eq!(warned(&two, hard), [Warning::SoftNozzle(vec![2])]);
    assert_eq!(warned(&blocks(false), hard), []);
    let trees = |walls: &str, pattern: &str| {
        warned(
            &blocks(false),
            &format!(
                r#"{{"enable_support": "1", "support_type": "tree(auto)", "support_style": "default", "tree_support_wall_count": "{walls}", "support_base_pattern": "{pattern}"}}"#
            ),
        )
    };
    assert_eq!(trees("2", "rectilinear")[0], Warning::TreeWalls);
    assert_eq!(trees("2", "default"), []);
    assert_eq!(trees("1", "rectilinear"), []);
    let strips = |hole: &str, bridge: &str| {
        let set =
            format!(r#"{{"counterbore_hole_bridging": "{hole}", "bridge_pattern": "{bridge}"}}"#);
        warned(&blocks(false), &set)
    };
    let said = strips("partiallybridge", "spiralinset");
    assert_eq!(said, [Warning::BridgedInLoops, Warning::BridgedInLoops]);
    assert_eq!(strips("partiallybridge", "auto"), []);
    assert_eq!(strips("none", "spiralinset"), []);
    let infill = |lines: &str| {
        let set = format!(
            r#"{{"sparse_infill_strategy": "crossing", "sparse_infill_pattern": "grid", "sparse_infill_density": "30%", "fill_multiline": "{lines}"}}"#
        );
        warned(&blocks(false), &set).len()
    };
    assert_eq!((infill("4"), infill("3")), (2, 0));
    let walls = r#"{"precise_outer_wall": "1", "wall_sequence": "outer wall/inner wall"}"#;
    assert_eq!(warned(&two, walls), [Warning::PreciseWall]);
}

#[test]
fn a_tower_and_layers_need_the_filaments_count_right() {
    let refused = |two: bool, set: &str| -> Option<Refusal> {
        let error = sliced(&blocks(two), &format!("{{{set}}}")).err()?;
        Some(error.downcast_ref::<Refusal>().expect("a refusal").clone())
    };
    let reset = |key, why| Some(Refusal::Reset { key, why });
    let counted = r#""use_relative_e_distances": "0", "before_layer_change_gcode": """#;
    let tower = format!(r#"{counted}, "enable_prime_tower": "1""#);
    assert_eq!(refused(true, &tower), Some(Refusal::AbsoluteTower));
    // No tower for one filament, nor where it is off.
    assert_eq!(refused(false, &tower), None);
    let off = format!(r#"{counted}, "enable_prime_tower": "0""#);
    assert_eq!(refused(true, &off), None);
    let before = "before_layer_change_gcode";
    let both = r#""use_relative_e_distances": "0", "before_layer_change_gcode": "G92 E0""#;
    assert_eq!(refused(false, both), reset(before, BadReset::Counted));
    let small = r#""before_layer_change_gcode": " g92 e0.0 ; start again""#;
    assert_eq!(refused(false, small), reset(before, BadReset::Case));
    let none = r#""before_layer_change_gcode": "G92 E05\nG92 X0""#;
    assert_eq!(refused(false, none), None);
    let marlin = format!(r#"{none}, "gcode_flavor": "marlin""#);
    assert_eq!(refused(false, &marlin), reset(before, BadReset::Missing));
    // As Prusa's printers are shipped.
    let listed =
        r#""gcode_flavor": ["marlin2"], "before_layer_change_gcode": [";\nG92 E0.0\n;[layer_z]"]"#;
    assert_eq!(refused(false, listed), None);
    let after = format!(r#"{marlin}, "layer_change_gcode": ";\nG92 E0""#);
    assert_eq!(refused(false, &after), None);
}

#[test]
fn infill_of_short_turns_laid_fast_is_said() {
    let said = |set: &str| -> Vec<String> {
        let made = (sliced(&blocks(false), set).unwrap())
            .gcode("1970-01-01 at 00:00:01 UTC")
            .unwrap();
        (made.warnings.iter())
            .filter(|warning| matches!(warning, Warning::Vibrates(_)))
            .map(ToString::to_string)
            .collect()
    };
    let with = |pattern: &str, more: &str| {
        said(&format!(
            r#"{{"sparse_infill_pattern": "{pattern}", "default_acceleration": "12000"{more}}}"#
        ))
    };
    let at = |acceleration: &str| format!(r#", "sparse_infill_acceleration": "{acceleration}""#);
    // A share is of the usual one.
    assert_eq!(
        with("gyroid", &at("100%")),
        [
            "Gyroid infill at 12000 mm/s² can make the printer vibrate and get noisy. Set the \
             sparse infill acceleration below 10000 mm/s², or use the Cross Hatch pattern."
        ]
    );
    let first = |pattern| with(pattern, &at("10000")).join("");
    assert!(first("honeycomb").starts_with("Honeycomb infill at 10000 mm/s"));
    assert!(first("3dhoneycomb").starts_with("3D Honeycomb infill at 10000 mm/s"));
    // Slower, another pattern, or none laid.
    assert!(with("gyroid", &at("9999")).is_empty());
    assert!(with("crosshatch", &at("12000")).is_empty());
    let none = format!(r#"{}, "sparse_infill_density": "0%""#, at("12000"));
    assert!(with("gyroid", &none).is_empty());
    // The machine's limit is what is in force.
    let held = format!(
        r#"{}, "machine_max_acceleration_extruding": ["8000", "8000"]"#,
        at("12000")
    );
    assert!(with("gyroid", &held).is_empty());
}

#[test]
fn getting_ready_counts_in_the_time_said_not_in_the_file() {
    let timed = |set: &str| {
        let made = (sliced(&blocks(false), set).unwrap())
            .gcode("1970-01-01 at 00:00:01 UTC")
            .unwrap();
        let text = String::from_utf8(made.text).unwrap();
        let line = (text.lines())
            .find(|line| line.starts_with("; estimated printing time (normal mode)"))
            .unwrap()
            .to_owned();
        (made.summary.seconds, line)
    };
    let (plain, said) = timed("{}");
    let (longer, still) = timed(r#"{"machine_prepare_time": "600"}"#);
    assert!((longer - plain - 600.0).abs() < 1e-6, "{plain} {longer}");
    assert_eq!(still, said);
}

#[test]
fn an_object_that_needs_supports_and_has_none_is_said() {
    let model = |boxes: &[[[f32; 3]; 2]]| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.stl");
        let soup = boxes.iter().flat_map(|[low, high]| cuboid(*low, *high));
        let mesh = Mesh::from_triangle_soup(soup.collect::<Vec<_>>());
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        Model::open(&path).unwrap()
    };
    let needs = |why| {
        vec![Warning::NeedsSupport {
            name: "part.stl".into(),
            why,
        }]
    };
    let post = [[130.0, 130.0, 0.0], [140.0, 140.0, 4.0]];
    // A slab over the post, 4 mm out, then 9 mm.
    let out = |by: f32| [[130.0, 130.0, 3.0], [140.0 + by, 140.0, 4.0]];
    assert_eq!(warned(&model(&[post, out(4.0)]), "{}"), []);
    let far = model(&[post, out(9.0)]);
    assert_eq!(warned(&far, "{}"), needs(edge_support::Need::Cantilever));
    assert_eq!(warned(&far, r#"{"enable_support": "1"}"#), []);
    let floating = model(&[post, [[150.0, 130.0, 2.0], [155.0, 135.0, 4.0]]]);
    assert_eq!(warned(&floating, "{}"), needs(edge_support::Need::Floating));
}

/// The words of a warning, not translated.
fn words(warning: &Warning) -> String {
    warning.said_in(&str::to_owned)
}

#[test]
fn a_plate_a_filament_does_not_hold_on_to_is_told_of() {
    let said = |plate: &str, kinds: [&str; 2]| {
        let [one, two] = kinds;
        let set = format!(r#"{{"curr_bed_type": "{plate}", "filament_type": ["{one}", "{two}"]}}"#);
        let mut said = warned(&blocks(true), &set);
        said.retain(|warning| matches!(warning, Warning::Plate(_)));
        said
    };
    let smooth = "High Temp Plate";
    assert_eq!(said(smooth, ["PLA", "PLA-CF"]), []);
    assert_eq!(said(smooth, ["PLA", "PETG"]), [Warning::Plate(Grip::Weak)]);
    assert_eq!(
        said(smooth, ["PETG", "TPU"]),
        [Warning::Plate(Grip::Strong)]
    );
    assert!(words(&said(smooth, ["PETG", "PLA"])[0]).ends_with("Apply glue before printing."));
    let graphic = "Graphic Effect Plate";
    assert_eq!(said(graphic, ["PLA", "TPU"]), []);
    assert_eq!(
        said(graphic, ["PLA", "PETG"]),
        [Warning::Plate(Grip::Slips)]
    );
    assert_eq!(said("Textured PEI Plate", ["PETG", "TPU"]), []);
}

#[test]
fn a_type_1_tower_without_a_flush_says_what_to_do() {
    let words = words(&Warning::FlushNotAskedFor);
    assert!(words.starts_with("Wipe tower type: this printer's Change filament G-code does not use the flush_length placeholder, so Type 1 purges only the prime volume"), "{words}");
    assert!(!words.contains('%'), "{words}");
}
