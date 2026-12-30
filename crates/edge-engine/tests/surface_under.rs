//! "Snap face to surface": which face is met, and where a copy put against
//! one stays.

use edge_engine::{Bed, Model, Neighbours, SnapHeld, Transform};
use edge_mesh::{Mesh, primitives::cuboid};

/// Two blocks of 20 x 20 x 10 mm, 40 mm apart, on a bed of 200 x 200 mm.
fn two() -> (Model, Bed, [u64; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
    std::fs::write(&path, edge_engine::export::stl_binary(&mesh)).unwrap();
    let bed = Bed::of([0.0, 0.0, 200.0, 200.0]);
    let mut model = Model::open(&path).unwrap();
    let first = model.objects()[0].copies()[0].id();
    let scene = model.in_scene(Some(&bed), first).unwrap().0;
    model.set_transforms(Some(&bed), &[(first, scene)]).unwrap();
    let second = model.clone_copies(Some(&bed), &[first], None).unwrap()[0];
    let beside = scene.then(&Transform::translation([40.0, 0.0, 0.0]));
    model
        .set_transforms(Some(&bed), &[(second, beside)])
        .unwrap();
    (model, bed, [first, second])
}

fn middle(model: &Model, bed: &Bed, copy: u64) -> [f64; 3] {
    let [low, high] = model.in_scene(Some(bed), copy).unwrap().1.unwrap();
    std::array::from_fn(|k| (low[k] + high[k]) / 2.0)
}

#[test]
fn a_face_of_what_is_held_and_one_of_the_rest_are_told_apart() {
    let (model, bed, [first, second]) = two();
    let known = Neighbours::default();
    let held = SnapHeld {
        copy: first,
        part: None,
    };
    let down = |copy: u64, own: bool, unseen: &[u64]| {
        let [x, y, _] = middle(&model, &bed, copy);
        let from = [x + 1.0, y + 2.0, 100.0];
        (model.surface_under(
            Some(&bed),
            &known,
            held,
            own,
            unseen,
            from,
            [0.0, 0.0, -1.0],
        ))
        .unwrap()
    };
    let own = down(first, true, &[]).unwrap();
    assert_eq!((own.copy, own.face.normal), (first, [0.0, 0.0, 1.0]));
    assert!((own.point[2] - 10.0).abs() < 1e-6);
    assert_eq!(own.face.corners.len(), 6);
    assert!(own.face.corners.iter().all(|c| (c[2] - 10.0).abs() < 1e-6));
    assert_eq!(down(second, true, &[]), None);
    assert_eq!(down(first, false, &[]), None);
    assert_eq!(down(second, false, &[]).unwrap().copy, second);
    assert_eq!(down(second, false, &[second]), None);
}

#[test]
fn a_copy_put_on_another_stays_there_and_one_on_the_bed_keeps_auto_drop() {
    let (mut model, bed, [first, second]) = two();
    let bed = Some(&bed);
    let scene = model.in_scene(bed, first).unwrap().0;
    let beside = scene.then(&Transform::translation([10.0, 0.0, 0.0]));
    assert!(!model.stand_snapped(bed, first, beside).unwrap());
    let object = |model: &Model| {
        (model.objects().iter())
            .find(|object| object.copies().iter().any(|copy| copy.id() == first))
            .map(|object| object.auto_drop())
    };
    assert_eq!(object(&model), Some(true));
    let above =
        (model.in_scene(bed, second).unwrap().0).then(&Transform::translation([0.0, 0.0, 10.0]));
    assert!(model.stand_snapped(bed, first, above).unwrap());
    assert_eq!(object(&model), Some(false));
    let low = model.in_scene(bed, first).unwrap().1.unwrap()[0];
    assert!((low[2] - 10.0).abs() < 1e-6, "{low:?}");

    // One turned and left in the bed stays as it was put.
    let (mut model, bed, [first, _]) = two();
    let bed = Some(&bed);
    let scene = model.in_scene(bed, first).unwrap().0;
    let turned = Transform {
        rows: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]],
    }
    .then(&scene)
    .then(&Transform::translation([0.0, 0.0, -7.0]));
    assert!(!model.stand_snapped(bed, first, turned).unwrap());
    let now = model.in_scene(bed, first).unwrap().0;
    assert!((now.rows[3][2] - turned.rows[3][2]).abs() < 1e-9);
}
