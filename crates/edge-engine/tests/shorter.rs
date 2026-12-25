//! An object has the layers it has alone, whatever stands higher beside it.
//! Everything on a plate is cut at the same heights here, and the reference
//! makes no layer whose middle is an object's top, or as good as its top
//! (Slicing.cpp `generate_object_layers`).

use std::path::Path;

use edge_config::{Kind, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};

fn chosen() -> Chosen {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab X1 Carbon 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL X1C")),
        filaments: vec![preset(Kind::Filament, "Bambu PLA Basic @BBL X1C")],
    }
}

/// How many layers are laid of each of some blocks that stand in a row, 10 mm
/// across and as high as `heights`.
fn layers(heights: &[f32]) -> Vec<usize> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    // A model is put in the middle of the bed.
    let left = |index: usize| 133.0 - 10.0 * heights.len() as f32 + 20.0 * index as f32;
    let mesh = Mesh::from_triangle_soup(heights.iter().enumerate().flat_map(|(index, height)| {
        let x = left(index);
        cuboid([x, 123.0, 0.0], [x + 10.0, 133.0, *height])
    }));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if heights.len() > 1 {
        let all = model.objects()[0].id();
        model.split_to_objects(Some(&BED), all).unwrap();
        assert_eq!(model.objects().len(), heights.len());
    }
    let place = model.place(None).unwrap();
    let job = edge_engine::prepare(place, &chosen(), &Overrides::default()).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    // The last layer an outer wall of each is laid on.
    let (mut layer, mut wall, mut last) = (0, false, vec![0; heights.len()]);
    for line in std::str::from_utf8(&gcode.text).unwrap().lines() {
        if line.starts_with("; CHANGE_LAYER") {
            layer += 1;
        } else if let Some(kind) = line.strip_prefix("; FEATURE: ") {
            wall = kind == "Outer wall";
        } else if let Some(words) = line.strip_prefix("G1 X").filter(|_| wall) {
            let x: f32 = words.split_whitespace().next().unwrap().parse().unwrap();
            for (index, last) in last.iter_mut().enumerate() {
                if (left(index)..left(index) + 10.0).contains(&x) && words.contains(" E") {
                    *last = layer;
                }
            }
        }
    }
    last
}

#[test]
fn a_shorter_object_has_no_layer_more_beside_a_taller_one() {
    // The middle of a layer is the top of the first three.
    let heights = [2.5, 4.5, 5.1, 3.0, 3.05];
    let alone: Vec<usize> = (heights.iter())
        .map(|height| layers(&[*height])[0])
        .collect();
    assert_eq!(alone, [12, 22, 25, 15, 15]);
    let mut beside = heights.to_vec();
    beside.push(12.0);
    let beside = layers(&beside);
    assert_eq!(beside[..5], alone);
    assert_eq!(beside[5], 60);
}
