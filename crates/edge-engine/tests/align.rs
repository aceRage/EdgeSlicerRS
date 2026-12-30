//! "Align" and "Distribute" of the Move tool, on blocks whose places are
//! worked out by hand from AlignMath.hpp.

use edge_engine::{AlignTo, Bed, Model, Side, Transform};
use edge_mesh::Mesh;

/// Blocks of 20 x 10 x 5 mm, their low corners at `at`, on a bed of 200 x
/// 100 mm; the copies in that order.
fn blocks(at: &[[f64; 3]]) -> (Model, Bed, Vec<u64>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [20.0, 10.0, 5.0]));
    std::fs::write(&path, edge_engine::export::stl_binary(&mesh)).unwrap();
    let bed = Bed::of([0.0, 0.0, 200.0, 100.0]);
    let mut model = Model::open(&path).unwrap();
    for _ in 1..at.len() {
        let more = Model::open(&path).unwrap();
        model.import(Some(&bed), &more, None).unwrap();
    }
    let copies: Vec<u64> = (model.objects().iter())
        .map(|object| object.copies()[0].id())
        .collect();
    let to: Vec<(u64, Transform)> = (copies.iter().zip(at))
        .map(|(copy, at)| {
            let (scene, reach) = model.in_scene(Some(&bed), *copy).unwrap();
            let low = reach.unwrap()[0];
            let by = std::array::from_fn(|axis| at[axis] - low[axis]);
            (*copy, scene.then(&Transform::translation(by)))
        })
        .collect();
    model.set_transforms(Some(&bed), &to).unwrap();
    (model, bed, copies)
}

fn lows(model: &Model, bed: &Bed, copies: &[u64], axis: usize) -> Vec<f64> {
    (copies.iter())
        .map(|copy| model.in_scene(Some(bed), *copy).unwrap().1.unwrap()[0][axis])
        .map(|low| (low * 1000.0).round() / 1000.0)
        .collect()
}

const PLATE: AlignTo = AlignTo::Plate {
    plate: 1,
    height: 100.0,
};

#[test]
fn copies_go_to_the_plate_together_and_to_one_another_alone() {
    let at = [[10.0, 10.0, 0.0], [50.0, 30.0, 0.0], [120.0, 60.0, 0.0]];
    let (mut model, bed, copies) = blocks(&at);
    let bed = &bed;
    let done = model
        .align(Some(bed), &copies, &[], 0, Side::High, None, PLATE)
        .unwrap();
    assert!(done.moved && done.lifted.is_empty());
    assert_eq!(lows(&model, bed, &copies, 0), [69.9, 109.9, 179.9]);
    // Again there is nothing to do.
    let again = model
        .align(Some(bed), &copies, &[], 0, Side::High, None, PLATE)
        .unwrap();
    assert!(!again.moved);

    model
        .align(
            Some(bed),
            &copies,
            &[],
            1,
            Side::Middle,
            None,
            AlignTo::Selection,
        )
        .unwrap();
    assert_eq!(lows(&model, bed, &copies, 1), [35.0; 3]);

    // The left side of each to the right side of the second, which stays.
    let stays = AlignTo::Item(copies[1]);
    model
        .align(
            Some(bed),
            &copies,
            &[],
            0,
            Side::High,
            Some(Side::Low),
            stays,
        )
        .unwrap();
    assert_eq!(lows(&model, bed, &copies, 0), [129.9, 109.9, 129.9]);
    assert!(
        model
            .align(
                Some(bed),
                &copies[..2],
                &[],
                0,
                Side::Low,
                None,
                AlignTo::Item(copies[2])
            )
            .is_err()
    );
}

#[test]
fn what_is_left_in_the_air_has_its_auto_drop_off() {
    let (mut model, bed, copies) = blocks(&[[10.0, 10.0, 0.0], [50.0, 30.0, 0.0]]);
    let done = model
        .align(Some(&bed), &copies[..1], &[], 2, Side::High, None, PLATE)
        .unwrap();
    assert_eq!(done.lifted, [model.objects()[0].id()]);
    assert_eq!(lows(&model, &bed, &copies, 2), [95.0, 0.0]);
    assert!(!model.objects()[0].auto_drop() && model.objects()[1].auto_drop());
    // Down again it stands on the bed; there is nothing to say.
    let down = model
        .align(Some(&bed), &copies[..1], &[], 2, Side::Low, None, PLATE)
        .unwrap();
    assert!(down.moved && down.lifted.is_empty());
    assert_eq!(lows(&model, &bed, &copies, 2), [0.0, 0.0]);
}

#[test]
fn three_are_spread_between_the_outer_two() {
    let at = [[120.0, 60.0, 0.0], [10.0, 10.0, 0.0], [20.0, 30.0, 0.0]];
    let (mut model, bed, copies) = blocks(&at);
    model.distribute(Some(&bed), &copies, &[], 0).unwrap();
    assert_eq!(lows(&model, &bed, &copies, 0), [120.0, 10.0, 65.0]);
    assert!(model.distribute(Some(&bed), &copies[..2], &[], 0).is_err());
}

#[test]
fn the_parts_of_one_object_go_by_one_another_and_by_it() {
    let at = [[10.0, 10.0, 0.0], [50.0, 30.0, 0.0], [120.0, 60.0, 0.0]];
    let (mut model, bed, copies) = blocks(&at);
    model.assemble(Some(&bed), &copies).unwrap();
    let copy = model.objects()[0].copies()[0].id();
    let ids = model.objects()[0].shape().part_ids().to_vec();
    let places = |model: &Model, axis: usize| -> Vec<f64> {
        let (scene, _) = model.in_scene(Some(&bed), copy).unwrap();
        (model.objects()[0].shape().parts().iter())
            .map(|part| {
                let to = part.transform.then(&scene);
                (part.mesh.vertices.iter())
                    .map(|vertex| to.apply(vertex.map(f64::from))[axis])
                    .fold(f64::INFINITY, f64::min)
            })
            .map(|low| (low * 1000.0).round() / 1000.0)
            .collect()
    };
    // One object selected whole: its parts by one another.
    model
        .align(
            Some(&bed),
            &[copy],
            &[],
            0,
            Side::Low,
            None,
            AlignTo::Selection,
        )
        .unwrap();
    let across = places(&model, 0);
    assert_eq!(across, [across[0]; 3]);
    // One part to the back of the object, whose reach is 10 to 70 there.
    model
        .align(
            Some(&bed),
            &[copy],
            &ids[..1],
            1,
            Side::High,
            None,
            AlignTo::Object,
        )
        .unwrap();
    assert_eq!(places(&model, 1), [60.0, 30.0, 60.0]);
}
