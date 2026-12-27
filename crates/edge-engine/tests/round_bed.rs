//! Nothing is printed off a round bed, though it is inside the box round it
//! (BuildVolume.cpp `object_state`, `BuildVolume_Type::Circle`).

use edge_config::{Kind, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, Transform, primitives::cuboid};
use std::path::Path;

fn preset(kind: Kind, name: &str) -> (String, edge_config::Settings) {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "FLSun").unwrap();
    (name.to_owned(), vendor.resolve(kind, name).unwrap())
}

/// A block 20 mm across about `x` and `y` on a delta printer whose bed is
/// round, 150 mm from its middle to its edge: what the print is refused
/// for.
fn printed_at(x: f64, y: f64) -> Result<(), String> {
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "FLSun V400 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @FLSun V400")),
        filaments: vec![preset(Kind::Filament, "FLSun Generic PLA")],
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let block = cuboid([-10.0, -10.0, 0.0], [10.0, 10.0, 2.0]);
    let mesh = Mesh::from_triangle_soup(block);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let bed = Bed {
        min: [-150.0; 2],
        max: [150.0; 2],
    };
    let copy = model.objects()[0].copies()[0].id();
    let to = Transform::translation([x, y, 0.0]);
    model.set_transforms(Some(&bed), &[(copy, to)]).unwrap();
    let place = model.place(None).unwrap();
    let job = edge_engine::prepare(place, &chosen, &Overrides::default()).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    (sliced.gcode("2001-01-01 at 00:00:00").map(|_| ())).map_err(|e| e.to_string())
}

#[test]
fn a_part_over_the_edge_of_a_round_bed_is_not_printed() {
    assert_eq!(printed_at(0.0, 0.0), Ok(()));
    // Its far corner is 141 mm from the middle, and with it at 100 mm
    // each way 155.6.
    assert_eq!(printed_at(80.0, 80.0), Ok(()));
    let said = printed_at(100.0, 100.0).unwrap_err();
    assert!(
        said.contains("mm off the bed, which is round, 150 mm from its middle"),
        "{said}"
    );
}
