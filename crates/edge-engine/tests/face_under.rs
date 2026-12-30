//! "Face under cursor" of "Lay on face", on a block with a pocket in it.

use edge_engine::{Bed, Model, Neighbours, Transform};
use edge_mesh::{Mesh, primitives::cuboid};

/// A U of three blocks, 30 x 10 x 20 mm: a floor 5 mm high between two
/// walls 10 mm wide, on a bed of 200 x 200 mm.
fn channel() -> (Model, Bed, u64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("channel.stl");
    let soup: Vec<_> = [
        ([0.0, 0.0, 0.0], [10.0, 10.0, 20.0]),
        ([10.0, 0.0, 0.0], [20.0, 10.0, 5.0]),
        ([20.0, 0.0, 0.0], [30.0, 10.0, 20.0]),
    ]
    .into_iter()
    .flat_map(|(low, high)| cuboid(low, high))
    .collect();
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_engine::export::stl_binary(&mesh)).unwrap();
    let bed = Bed::of([0.0, 0.0, 200.0, 200.0]);
    let mut model = Model::open(&path).unwrap();
    let copy = model.objects()[0].copies()[0].id();
    let scene = model.in_scene(Some(&bed), copy).unwrap().0;
    model.set_transforms(Some(&bed), &[(copy, scene)]).unwrap();
    (model, bed, copy)
}

fn low(model: &Model, bed: &Bed, copy: u64) -> [[f64; 3]; 2] {
    model.in_scene(Some(bed), copy).unwrap().1.unwrap()
}

#[test]
fn a_face_on_the_outside_and_one_in_a_pocket_are_found() {
    let (model, bed, copy) = channel();
    let known = Neighbours::default();
    let [from, to] = low(&model, &bed, copy);
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let down = |x: f64| {
        let at = [x + 1.0, middle[1] + 1.0, 100.0];
        model.face_under(Some(&bed), &known, copy, at, [0.0, 0.0, -1.0])
    };
    let wall = down(from[0] + 3.0).unwrap().unwrap();
    assert_eq!(wall.normal, [0.0, 0.0, 1.0]);
    assert!(!wall.recessed);
    // Two triangles, whichever of them is pointed at.
    assert_eq!(wall.corners.len(), 6);
    let floor = down(middle[0]).unwrap().unwrap();
    assert_eq!((floor.normal, floor.recessed), ([0.0, 0.0, 1.0], true));
    assert_ne!(floor.first, wall.first);
    assert_eq!(down(from[0] - 50.0).unwrap(), None);
}

#[test]
fn the_object_is_laid_on_the_face_found_as_it_is_turned_and_sized() {
    let (mut model, bed, copy) = channel();
    let known = Neighbours::default();
    // Twice as wide, and turned by a quarter about X: the pocket opens to
    // the front.
    let scene = model.in_scene(Some(&bed), copy).unwrap().0;
    let turned = Transform {
        rows: [
            [2.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 0.0],
        ],
    };
    model
        .set_transforms(Some(&bed), &[(copy, scene.then(&turned))])
        .unwrap();
    let [from, to] = low(&model, &bed, copy);
    let at = [
        (from[0] + to[0]) / 2.0 + 1.0,
        from[1] - 50.0,
        (from[2] + to[2]) / 2.0 + 1.0,
    ];
    let found = model
        .face_under(Some(&bed), &known, copy, at, [0.0, 1.0, 0.0])
        .unwrap()
        .unwrap();
    assert!(found.recessed);
    model.lay_on_face(Some(&bed), copy, found.normal).unwrap();
    // It stands on its walls now, the pocket down.
    let [from, to] = low(&model, &bed, copy);
    assert!(from[2].abs() < 1e-6, "{from:?}");
    assert!((to[2] - 20.0).abs() < 1e-6, "{to:?}");
    let up = [
        (from[0] + to[0]) / 2.0 + 1.0,
        (from[1] + to[1]) / 2.0 + 1.0,
        -50.0,
    ];
    let under = model
        .face_under(Some(&bed), &known, copy, up, [0.0, 0.0, 1.0])
        .unwrap()
        .unwrap();
    assert_eq!((under.part, under.first), (found.part, found.first));
}
