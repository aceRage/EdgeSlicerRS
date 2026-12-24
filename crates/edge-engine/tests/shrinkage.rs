//! Parts made larger by what their plastic shrinks, through the whole
//! pipeline.

use edge_config::Value;
use edge_engine::{Chosen, Overrides, Sliced, Unwatched};
use edge_mesh::primitives::cuboid;

/// A block 20 x 10 mm and 5 mm tall with a step of 10 x 10 mm to 8 mm.
fn slice(changes: &[(&str, &str)]) -> Sliced {
    let soup = (cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 5.0]).into_iter())
        .chain(cuboid([0.0, 0.0, 5.0], [10.0, 10.0, 8.0]));
    let mesh = edge_mesh::Mesh::from_triangle_soup(soup);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("step.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let loaded = edge_engine::open(&path, None).unwrap().place().unwrap();
    let mut job = edge_engine::prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
    for (key, value) in changes {
        job.settings.insert(*key, Value::One((*value).to_owned()));
    }
    edge_engine::slice(job, &Unwatched).unwrap()
}

/// The least and greatest x and y of a layer, in mm.
fn reach(sliced: &Sliced, layer: usize) -> [f64; 4] {
    let points = (sliced.layers[layer].regions.iter()).flat_map(|region| &region.contour.points);
    points.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, p| {
        let (x, y) = (p.x as f64 / 1e6, p.y as f64 / 1e6);
        [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]
    })
}

#[test]
fn a_part_is_made_larger_by_what_its_plastic_shrinks() {
    let heights = [
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
    ];
    let plain = slice(&heights);
    let mut asked = heights.to_vec();
    asked.push(("filament_shrink", "80%"));
    asked.push(("filament_shrinkage_compensation_z", "50%"));
    let large = slice(&asked);
    // 8 mm at 0.2 mm a layer, then twice that.
    assert_eq!((plain.layers.len(), large.layers.len()), (40, 80));
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002);
    // A quarter more about the block's middle, which stays where it is.
    let [x0, y0, x1, y1] = reach(&plain, 10);
    let wanted = [x0 - 2.5, y0 - 1.25, x1 + 2.5, y1 + 1.25];
    assert!(near(reach(&large, 20), wanted), "{:?}", reach(&large, 20));
    // The step at 5 mm is one at 10.
    assert!(near(reach(&large, 49), wanted));
    let step = [x0 - 2.5, y0 - 1.25, x0 + 10.0, y1 + 1.25];
    assert!(near(reach(&large, 50), step), "{:?}", reach(&large, 50));
}
