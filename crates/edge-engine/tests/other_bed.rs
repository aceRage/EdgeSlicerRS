//! Another printer's bed under a project: every copy keeps its place about
//! the middle of its plate.

use edge_engine::{Bed, Model, Transform};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Where the middle of a copy is in the scene.
fn middle(model: &Model, bed: &Bed, copy: u64) -> [f64; 2] {
    let [low, high] = model.in_scene(Some(bed), copy).unwrap().1.unwrap();
    [0, 1].map(|k| (low[k] + high[k]) / 2.0)
}

/// A cube of 20 mm with its middle there in the scene.
fn cube(model: &mut Model, at: [f64; 2]) -> u64 {
    let size = [20.0; 3];
    let copy = model
        .add_primitive(Some(&U1), None, "Cube", Some(&size))
        .unwrap()[0];
    let (stands, _) = model.in_scene(Some(&U1), copy).unwrap();
    let [x, y] = middle(model, &U1, copy);
    let to = stands.then(&Transform::translation([at[0] - x, at[1] - y, 0.0]));
    model.set_transforms(Some(&U1), &[(copy, to)]).unwrap();
    copy
}

fn near(got: [f64; 2], wanted: [f64; 2]) {
    let far = (got[0] - wanted[0]).abs() + (got[1] - wanted[1]).abs();
    assert!(far < 1e-3, "{got:?} is not {wanted:?}");
}

#[test]
fn copies_keep_their_place_about_the_middle_of_their_plates() {
    let mut model = Model::new();
    // One 30 mm right of the first plate's middle, one on the second plate
    // 120 mm before its middle, and one beside the plates.
    let first = cube(&mut model, [165.5, 136.0]);
    model.add_plate(Some(&U1)).unwrap();
    let (x, y) = U1.origin(1, 2);
    let second = cube(&mut model, [135.5 + x, 16.0 + y]);
    let beside = cube(&mut model, [135.5, 400.0]);
    assert_eq!(
        [first, second, beside].map(|copy| model.plate_of(copy)),
        [Some(0), Some(1), None]
    );
    let start = model.clone();

    // A round bed of a delta printer, with its middle at 0, 0.
    let delta = Bed {
        min: [-90.0, -90.0],
        max: [90.0, 90.0],
    };
    assert!(model.move_to_bed(&U1, &delta));
    near(middle(&model, &delta, first), [30.0, 0.0]);
    let (x, y) = delta.origin(1, 2);
    near(middle(&model, &delta, second), [x, y - 120.0]);
    // The second is off its plate now, and is still that plate's.
    assert_eq!(model.plate_of(second), Some(1));
    assert_eq!(model.strays(Some(&delta), 2), ["Cube"]);
    assert!(model.strays(Some(&delta), 1).is_empty());

    assert!(!model.move_to_bed(&delta, &delta));
    assert!(model.move_to_bed(&delta, &U1));
    for copy in [first, second, beside] {
        near(middle(&model, &U1, copy), middle(&start, &U1, copy));
    }
}
