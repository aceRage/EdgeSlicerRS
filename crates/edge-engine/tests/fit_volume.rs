//! "Scale to build volume", with sizes worked out by hand from
//! ScaleToVolume.hpp.

use edge_engine::{Bed, BedEdge, BuildVolume, FitVolume, Model};
use edge_mesh::Mesh;

/// A model of one block, 20 x 10 x 5 mm, and a bed of 200 x 100 mm.
fn block() -> (tempfile::TempDir, Model, Bed) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [20.0, 10.0, 5.0]));
    std::fs::write(&path, edge_engine::export::stl_binary(&mesh)).unwrap();
    let bed = Bed::of([0.0, 0.0, 200.0, 100.0]);
    (dir, Model::open(&path).unwrap(), bed)
}

fn copy(model: &Model) -> u64 {
    model.objects()[0].copies()[0].id()
}

fn reach(model: &Model, bed: &Bed, copy: u64) -> [[f64; 3]; 2] {
    model.in_scene(Some(bed), copy).unwrap().1.unwrap()
}

fn near(got: [[f64; 3]; 2], wanted: [[f64; 3]; 2], within: f64) {
    for (got, wanted) in got.iter().flatten().zip(wanted.iter().flatten()) {
        assert!((got - wanted).abs() < within, "{got} for {wanted}");
    }
}

#[test]
fn a_box_grows_by_one_factor_until_an_axis_is_full() {
    let (_dir, mut model, bed) = block();
    let one = copy(&model);
    let volume = BuildVolume::of(bed, None, 100.0).unwrap();
    assert!(
        model
            .scale_to_volume(&[one], &volume, None, &FitVolume::default())
            .unwrap()
    );
    // 200 / 20.02 and 100 / 10.02 (9.98): Y is full first.
    let by = 100.0 / 10.02;
    near(
        reach(&model, &bed, one),
        [
            [100.0 - 10.0 * by, 50.0 - 5.0 * by, 0.0],
            [100.0 + 10.0 * by, 50.0 + 5.0 * by, 5.0 * by],
        ],
        1e-3,
    );
    // The gaps: 10 mm at every edge leave 180 x 80, and 90 below 100 leave
    // 10 mm of height, which is what holds it: 10 / 5.02.
    let fit = FitVolume {
        edge: 10.0,
        top: 90.0,
        ..FitVolume::default()
    };
    model.scale_to_volume(&[one], &volume, None, &fit).unwrap();
    let [low, high] = reach(&model, &bed, one);
    assert!((high[2] - low[2] - 10.0).abs() < 0.03, "{high:?}");
    assert!(((high[0] - low[0]) / (high[2] - low[2]) - 4.0).abs() < 1e-3);
}

#[test]
fn each_axis_by_itself_fills_the_volume() {
    let (_dir, mut model, bed) = block();
    let one = copy(&model);
    let volume = BuildVolume::of(bed, None, 100.0).unwrap();
    let fit = FitVolume {
        uniform: false,
        edge: 5.0,
        top: 20.0,
        ..FitVolume::default()
    };
    model.scale_to_volume(&[one], &volume, None, &fit).unwrap();
    // Each axis fills its room but for the 0.02 mm of slack.
    let [x, y, z] = [190.0 * 20.0 / 20.02, 90.0 * 10.0 / 10.02, 80.0 * 5.0 / 5.02];
    near(
        reach(&model, &bed, one),
        [
            [100.0 - x / 2.0, 50.0 - y / 2.0, 0.0],
            [100.0 + x / 2.0, 50.0 + y / 2.0, z],
        ],
        1e-3,
    );
}

#[test]
fn uncentred_it_is_only_brought_back_within_the_edges() {
    let (_dir, mut model, bed) = block();
    let one = copy(&model);
    let (at, _) = model.in_scene(Some(&bed), one).unwrap();
    let [low, high] = reach(&model, &bed, one);
    let to = [
        40.0 - (low[0] + high[0]) / 2.0,
        50.0 - (low[1] + high[1]) / 2.0,
        0.0,
    ];
    let moved = at.then(&edge_mesh::Transform::translation(to));
    model.set_transforms(Some(&bed), &[(one, moved)]).unwrap();
    let volume = BuildVolume::of(bed, None, 25.0).unwrap();
    let fit = FitVolume {
        centre: false,
        ..FitVolume::default()
    };
    // Five times as large by the height: 100 x 50 about x = 40 reaches to
    // -10, so it goes 10 to the right and no further.
    model.scale_to_volume(&[one], &volume, None, &fit).unwrap();
    let by = 25.0 / 5.02;
    near(
        reach(&model, &bed, one),
        [
            [0.0, 50.0 - 5.0 * by, 0.0],
            [20.0 * by, 50.0 + 5.0 * by, 5.0 * by],
        ],
        1e-3,
    );
}

#[test]
fn it_stays_on_the_plate_it_stands_on() {
    let (_dir, mut model, bed) = block();
    let one = copy(&model);
    model.add_plate(Some(&bed)).unwrap();
    let plates: Vec<u32> = model.plates().iter().map(|plate| plate.id()).collect();
    let (x, y) = bed.origin(1, plates.len());
    let (at, _) = model.in_scene(Some(&bed), one).unwrap();
    let there = at.then(&edge_mesh::Transform::translation([x, y, 0.0]));
    model.set_transforms(Some(&bed), &[(one, there)]).unwrap();
    let volume = BuildVolume::of(bed, None, 100.0).unwrap();
    model
        .scale_to_volume(&[one], &volume, Some(plates[0]), &FitVolume::default())
        .unwrap();
    let [low, high] = reach(&model, &bed, one);
    assert!(((low[0] + high[0]) / 2.0 - x - 100.0).abs() < 1e-3);
    assert!(((low[1] + high[1]) / 2.0 - y - 50.0).abs() < 1e-3);
}

#[test]
fn on_a_round_bed_the_circle_round_it_counts() {
    let (_dir, mut model, _) = block();
    let bed = Bed::of([-100.0, -100.0, 100.0, 100.0]);
    let one = copy(&model);
    let edge = BedEdge::Round {
        middle: [0.0, 0.0],
        radius: 100.0,
    };
    let volume = BuildVolume::of(bed, Some(&edge), 1000.0).unwrap();
    assert!(volume.is_round());
    model
        .scale_to_volume(&[one], &volume, None, &FitVolume::default())
        .unwrap();
    // Half the diagonal of 20 x 10 is 11.180 mm.
    let by = 100.0 / (125.0_f64.sqrt() + 0.01);
    near(
        reach(&model, &bed, one),
        [
            [-10.0 * by, -5.0 * by, 0.0],
            [10.0 * by, 5.0 * by, 5.0 * by],
        ],
        1e-2,
    );
    // Each axis by itself: the square within the circle.
    let fit = FitVolume {
        uniform: false,
        top: 990.0,
        ..FitVolume::default()
    };
    model.scale_to_volume(&[one], &volume, None, &fit).unwrap();
    let side = 50.0 * std::f64::consts::SQRT_2;
    near(
        reach(&model, &bed, one),
        [[-side, -side, 0.0], [side, side, 10.0]],
        0.05,
    );
}

#[test]
fn what_leaves_no_room_or_has_no_volume_is_refused() {
    let (_dir, mut model, bed) = block();
    let one = copy(&model);
    let volume = BuildVolume::of(bed, None, 100.0).unwrap();
    let fit = FitVolume {
        edge: 50.0,
        ..FitVolume::default()
    };
    assert!(volume.is_eaten_by(&fit));
    let before = reach(&model, &bed, one);
    let error = model
        .scale_to_volume(&[one], &volume, None, &fit)
        .unwrap_err();
    assert!(error.to_string().contains("The gaps leave no room"));
    assert_eq!(reach(&model, &bed, one), before);
    let cut = BedEdge::Cornered(vec![[0.0, 0.0], [200.0, 0.0], [0.0, 100.0]]);
    assert!(BuildVolume::of(bed, Some(&cut), 100.0).is_none());
    assert!(BuildVolume::of(bed, None, 0.0).is_none());
}
