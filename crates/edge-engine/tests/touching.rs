//! Objects that touch or overlap have walls of their own between them, as
//! in the reference, which slices every object by itself: what is laid of
//! two is what is laid of them set apart.

use std::collections::BTreeMap;
use std::path::Path;

use edge_config::{Kind, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.0, 270.0],
};

fn chosen() -> Chosen {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let process = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle")],
    }
}

/// The filament that goes into each kind of line, in mm, of a block 20 mm
/// across and 2 mm high and another `gap` mm to its right; as two objects
/// or as one.
fn laid(gap: f32, objects: bool) -> BTreeMap<String, f64> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let right = 120.0 + gap;
    let mesh = Mesh::from_triangle_soup(
        cuboid([100.0, 100.0, 0.0], [120.0, 120.0, 2.0])
            .into_iter()
            .chain(cuboid([right, 103.0, 0.0], [right + 20.0, 123.0, 2.0])),
    );
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if objects {
        let both = model.objects()[0].id();
        model.split_to_objects(Some(&BED), both).unwrap();
        assert_eq!(model.objects().len(), 2);
    }
    let place = model.place(None).unwrap();
    let job = edge_engine::prepare(place, &chosen(), &Overrides::default()).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    assert_eq!(sliced.conflict, None);
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let (mut kind, mut laid) = (String::new(), BTreeMap::new());
    for line in std::str::from_utf8(&gcode.text).unwrap().lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name.to_owned();
        } else if ["G1 X", "G2 ", "G3 "].iter().any(|of| line.starts_with(of)) {
            let amount = (line.split_whitespace()).find_map(|word| word.strip_prefix('E'));
            let amount = amount.map_or(0.0, |amount| amount.parse::<f64>().unwrap());
            *laid.entry(kind.clone()).or_default() += amount.max(0.0);
        }
    }
    laid
}

#[test]
fn objects_that_touch_or_overlap_a_little_keep_their_walls() {
    let apart = laid(5.0, true);
    let walls = |laid: &BTreeMap<String, f64>| (laid["Outer wall"], laid["Inner wall"]);
    let near = |(outer, inner): (f64, f64), (own_outer, own_inner): (f64, f64)| {
        (outer / own_outer - 1.0).abs() < 0.02 && (inner / own_inner - 1.0).abs() < 0.02
    };
    for gap in [0.0, -0.1, -0.3, 0.05] {
        let close = laid(gap, true);
        assert!(
            near(walls(&close), walls(&apart)),
            "{gap}: {close:?} {apart:?}"
        );
        // Nor is a wall along the other object taken for one in the air.
        assert!(!close.contains_key("Overhang wall"), "{gap}: {close:?}");
    }
    // The shells of one object are one outline.
    let one = laid(0.0, false);
    assert!(one["Outer wall"] < apart["Outer wall"] * 0.85, "{one:?}");
}
