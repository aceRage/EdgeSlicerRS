//! What a plate is refused for by its numbers alone: a value past its
//! setting's limits, wherever it is set, a filament of no flow, a part the
//! printer is not high enough for, and a line too thin or too wide; and a
//! kind of G-code neither program writes.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{BadLine, Bed, Chosen, Model, Overrides, Refusal, TooHigh, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A block 12 mm wide and `tall`.
fn block(tall: f32) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let soup = cuboid([130.0, 130.0, 0.0], [142.0, 142.0, tall]);
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    Model::open(&path).unwrap()
}

/// Whether the U1 slices `model` with two PLAs and `set`, or why not.
fn tried(model: &Model, set: &str) -> Result<(), edge_engine::Failure> {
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
    edge_engine::slice(job, &Unwatched).map(|_| ())
}

fn refused(model: &Model, set: &str) -> Refusal {
    let error = tried(model, set).expect_err("the plate should be refused");
    match error.downcast_ref::<Refusal>() {
        Some(refusal) => refusal.clone(),
        None => panic!("{error}"),
    }
}

#[test]
fn a_value_past_its_limits_is_refused() {
    let said = refused(&block(2.0), r#"{"outer_wall_speed": ["-5"]}"#).to_string();
    assert_eq!(said, "outer_wall_speed: -5 not in range [1, ∞)");
    // A width of 0 is worked out, and supports may start at once.
    let set = r#"{"line_width": "0", "outer_wall_line_width": "0", "support_top_z_distance": "0"}"#;
    tried(&block(2.0), set).unwrap();
}

/// In the words of the reference's command line, "gcode_flavor: invalid
/// value smoothie". It was written as plain Marlin before.
#[test]
fn a_kind_of_gcode_neither_program_writes_is_refused() {
    for flavor in ["smoothie", "teacup", "no-extrusion", "marlin3"] {
        let set = format!(r#"{{"gcode_flavor": "{flavor}"}}"#);
        let said = refused(&block(2.0), &set).to_string();
        let names = "(marlin, klipper, reprapfirmware, repetier, marlin2)";
        assert_eq!(
            said,
            format!("gcode_flavor: invalid value {flavor} {names}")
        );
    }
    for flavor in ["marlin", "klipper", "reprapfirmware", "repetier", "marlin2"] {
        let set = format!(r#"{{"gcode_flavor": "{flavor}"}}"#);
        tried(&block(2.0), &set).unwrap_or_else(|error| panic!("{flavor}: {error}"));
    }
}

#[test]
fn an_objects_own_value_past_its_limits_is_refused_with_its_name() {
    let mut model = block(2.0);
    let object = model.objects()[0].id();
    let own = [("outer_wall_speed".to_owned(), Some("-5".to_owned()))];
    model.set_object_settings(Some(&U1), object, &own).unwrap();
    let said = refused(&model, "{}").to_string();
    assert!(said.starts_with("object \""), "{said}");
    assert!(
        said.ends_with("outer_wall_speed: -5 not in range [1, ∞)"),
        "{said}"
    );
}

#[test]
fn a_filament_of_no_flow_is_refused_where_it_prints() {
    let first = r#"{"filament_flow_ratio": ["0", "1"]}"#;
    assert_eq!(refused(&block(2.0), first), Refusal::FlowRatio(1));
    // The second prints nothing.
    tried(&block(2.0), r#"{"filament_flow_ratio": ["1", "0"]}"#).unwrap();
}

#[test]
fn a_part_higher_than_the_printer_prints_is_refused() {
    let why = |tall: f32, set: &str| match refused(&block(tall), set) {
        Refusal::TooHigh { why, .. } => why,
        other => panic!("{other}"),
    };
    let ten = r#"{"printable_height": "10"}"#;
    tried(&block(9.8), ten).unwrap();
    assert_eq!(why(10.0, ten), TooHigh::LastLayer);
    assert_eq!(why(10.2, ten), TooHigh::Object);
    // A raft lifts it.
    let raft = r#"{"printable_height": "10", "raft_layers": "2"}"#;
    assert_eq!(why(9.8, raft), TooHigh::Object);
    // Made larger by what it shrinks, it no longer fits.
    let shrinks =
        r#"{"printable_height": "10", "filament_shrinkage_compensation_z": ["95%", "95%"]}"#;
    assert_eq!(why(9.8, shrinks), TooHigh::Stretched);
    tried(&block(9.0), shrinks).unwrap();
}

#[test]
fn a_line_no_wider_than_its_layer_or_far_wider_than_its_nozzle_is_refused() {
    let line = |set: &str| match refused(&block(2.0), set) {
        Refusal::Line { key, why, .. } => (key, why),
        other => panic!("{other}"),
    };
    assert_eq!(
        line(r#"{"outer_wall_line_width": "0.15"}"#),
        ("outer_wall_line_width", BadLine::Thin)
    );
    assert_eq!(
        line(r#"{"inner_wall_line_width": "1.4"}"#),
        ("inner_wall_line_width", BadLine::WideForNozzle)
    );
    let general = r#"{"line_width": "2.5"}"#;
    assert_eq!(line(general), ("line_width", BadLine::Wide));
    // The supports' lines, with supports alone.
    let supports = r#"{"support_line_width": "0.1", "enable_support": "1"}"#;
    assert_eq!(line(supports), ("support_line_width", BadLine::Thin));
    let none = r#"{"support_line_width": "0.1", "enable_support": "0"}"#;
    tried(&block(2.0), none).unwrap();
    // A layer too high for the nozzle is said before its lines are.
    let error = tried(&block(2.0), r#"{"layer_height": "0.5"}"#).unwrap_err();
    assert!(error.to_string().contains("is too high"), "{error}");
}
