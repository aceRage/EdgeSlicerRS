use edge_mesh::{Mesh, primitives::cuboid};

use super::*;

fn body(low: [f32; 3], high: [f32; 3]) -> Body {
    let mesh = Mesh::from_triangle_soup(cuboid(low, high));
    crate::load::lone(std::path::Path::new("part.stl"), mesh)
        .unwrap()
        .bodies
        .remove(0)
}

fn label(name: &str) -> crate::InstanceLabel {
    crate::InstanceLabel {
        object: 0,
        copy: 0,
        name: name.to_owned(),
        identify: 1,
    }
}

fn planes(count: usize) -> Vec<f64> {
    (0..count).map(|at| 0.1 + 0.2 * at as f64).collect()
}

fn made(body: Body, json: &str, count: usize) -> Option<(Vec<Body>, Vec<String>)> {
    let settings = Settings::from_json(json).unwrap();
    hollow(
        &[body],
        |_| &settings,
        &[],
        &[label("part.stl")],
        &planes(count),
        0.into(),
        &|| false,
    )
    .unwrap()
}

fn area(body: &Body, plane: f64) -> f64 {
    let own = edge_slice::Body {
        solid: &body.solid,
        negative: None,
        filament: 1,
        cut: body.cuts(),
    };
    edge_slice::slice_regions(&[own], &[plane], 0).unwrap()[0]
        .regions
        .iter()
        .map(ExPolygon::area_mm2)
        .sum()
}

#[test]
fn a_hollow_part_is_cut_as_a_shell_and_a_solid_one_as_it_was() {
    let part = || body([0.0; 3], [20.0, 20.0, 20.0]);
    assert!(made(part(), r#"{"hollow_interior": "0"}"#, 100).is_none());
    let on = r#"{"hollow_interior": "1", "hollow_shell_thickness": "3"}"#;
    let (bodies, notes) = made(part(), on, 100).unwrap();
    assert_eq!(notes, Vec::<String>::new());
    // Solid up to the thickness, then a ring round a square of 14 mm with
    // corners of 2 mm.
    assert!((area(&bodies[0], 2.9) - 400.0).abs() < 1e-3);
    let hole = 14.0 * 14.0 - (4.0 - std::f64::consts::PI) * 4.0;
    let ring = area(&bodies[0], 10.0);
    assert!((ring - (400.0 - hole)).abs() < 0.5, "{ring}");
}

/// The words and the figure are the reference's, for a block 30 x 8 x 16 mm
/// (its log: "A shell of up to about 1.6 mm would.").
#[test]
fn a_part_too_thin_is_said_with_a_shell_that_would_do() {
    let on = r#"{"hollow_interior": "1", "hollow_shell_thickness": "3"}"#;
    let (bodies, notes) = made(body([0.0; 3], [30.0, 8.0, 16.0]), on, 80).unwrap();
    assert!((bodies[0].cut.as_ref()).is_none_or(|cut| cut.cavity.is_none()));
    assert_eq!(
        notes,
        [
            "\"part.stl\" was not hollowed: a 3 mm shell leaves no room for a cavity inside it. \
          A shell of up to about 1.6 mm would."
        ]
    );
    let (_, notes) = made(body([0.0; 3], [30.0, 4.0, 16.0]), on, 80).unwrap();
    assert_eq!(
        notes,
        [
            "\"part.stl\" was not hollowed: it is too thin to leave a cavity inside any shell \
          (about 4 mm at its thickest, and hollowing needs more than 5 mm)."
        ]
    );
}

#[test]
fn the_lowest_height_range_says_whether_a_part_is_hollow() {
    let region = Settings::from_json(r#"{"hollow_interior": "0"}"#).unwrap();
    let ranged = |low: f64, high: f64| {
        let part = body([0.0; 3], [20.0, 20.0, 20.0]);
        let object = crate::OwnObject {
            object: 0,
            name: String::new(),
            filament: None,
            settings: Vec::new(),
            volumes: Vec::new(),
            ranges: vec![edge_3mf::LayerRange {
                min_z: low,
                max_z: high,
                settings: vec![("hollow_interior".to_owned(), "1".to_owned())],
            }],
            layer_height_profile: None,
            solid: part.solid,
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
        };
        shell(&region, Some(&object), (0.0, 20.0)).unwrap()
    };
    assert_eq!(ranged(0.0, 5.0), Some(3.0));
    assert_eq!(ranged(5.0, 10.0), None);
}
