//! Measuring on the model and putting parts together (GLGizmoMeasure.cpp,
//! GLGizmoAssembly.cpp): what is picked stays on its part through moves,
//! turns, scaling and mirroring, and the second part comes to the first.

use std::path::Path;

use edge_engine::{
    Bed, Model, Transform,
    measure::{Anchor, Feature, Join, Pick, Surfaces, Take, measure},
};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};
const DOWN: [f64; 3] = [0.0, 0.0, -1.0];

/// Boxes of these sizes, each an object of its own stood where asked.
fn model(dir: &Path, boxes: &[([f64; 3], Transform)]) -> (Model, Vec<u64>) {
    let mut model = Model::new();
    model.add_plate(Some(&BED)).unwrap();
    for (at, (size, _)) in boxes.iter().enumerate() {
        let path = dir.join(format!("box{at}.stl"));
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], size.map(|c| c as f32)));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        let read = Model::open(&path).unwrap();
        model.import(Some(&BED), &read, None).unwrap();
    }
    let copies: Vec<u64> = (model.objects().iter())
        .map(|object| object.copies()[0].id())
        .collect();
    let to: Vec<(u64, Transform)> = (copies.iter().zip(boxes))
        .map(|(copy, (_, to))| (*copy, *to))
        .collect();
    model.set_transforms(Some(&BED), &to).unwrap();
    (model, copies)
}

fn pick(model: &Model, known: &Surfaces, from: [f64; 3], way: [f64; 3]) -> (Anchor, Feature) {
    model
        .measure_hit(
            Some(&BED),
            known,
            from,
            way,
            &|_| 0.5,
            Pick::Any,
            Take::Feature,
        )
        .unwrap()
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3),
        "{a:?} for {b:?}"
    );
}

/// The lowest and highest corner of a copy in the scene.
fn reach(model: &Model, copy: u64) -> [[f64; 3]; 2] {
    model.in_scene(Some(&BED), copy).unwrap().1.unwrap()
}

#[test]
fn a_pick_goes_with_its_part() {
    let dir = tempfile::tempdir().unwrap();
    let at = Transform::translation([50.0, 60.0, 0.0]);
    let (mut model, copies) = model(dir.path(), &[([20.0, 10.0, 5.0], at)]);
    let known = Surfaces::default();
    // Down on the top, and on its edge at the front.
    let (top, feature) = pick(&model, &known, [60.0, 65.0, 90.0], DOWN);
    near(feature.facing().unwrap().1, [60.0, 65.0, 5.0]);
    let (edge, feature) = pick(&model, &known, [60.0, 60.2, 90.0], DOWN);
    let Feature::Edge([from, to], _) = feature else {
        panic!("{feature:?}");
    };
    assert!((edge_measure::distance(from, to) - 20.0).abs() < 1e-4);
    // Beside it nothing is met.
    let missed = model.measure_hit(
        Some(&BED),
        &known,
        [10.0, 10.0, 90.0],
        DOWN,
        &|_| 0.5,
        Pick::Any,
        Take::Feature,
    );
    assert!(missed.is_none());

    // Scaled unevenly, mirrored, turned and moved: the same face and edge.
    let to = Transform {
        rows: [
            [-2.0, 0.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 0.0, 1.5],
            [0.0, 0.0, 0.0],
        ],
    }
    .then(&edge_measure::mate::turn([0.0; 3], [0.6, 0.0, 0.8], 0.7))
    .then(&Transform::translation([100.0, 90.0, 40.0]));
    model
        .set_transforms(Some(&BED), &[(copies[0], to)])
        .unwrap();
    // It is stood on the bed.
    let to = model.in_scene(Some(&BED), copies[0]).unwrap().0;
    let feature = model.measure_feature(Some(&BED), &known, &top).unwrap();
    // Out of the part, for all that it is mirrored.
    let (normal, middle) = feature.facing().unwrap();
    near(middle, to.apply([10.0, 5.0, 5.0]));
    let [head, foot] = [5.0, 0.0].map(|z| to.apply([10.0, 5.0, z]));
    let tall = edge_measure::distance(head, foot);
    let out = std::array::from_fn(|k| (head[k] - foot[k]) / tall);
    near(normal, out);
    let Feature::Edge([from, to_end], _) =
        model.measure_feature(Some(&BED), &known, &edge).unwrap()
    else {
        panic!("an edge")
    };
    assert!((edge_measure::distance(from, to_end) - 40.0).abs() < 1e-3);

    // Gone with its object.
    model.remove(Some(&BED), &copies).unwrap();
    assert!(model.measure_feature(Some(&BED), &known, &top).is_err());
}

#[test]
fn another_object_comes_to_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let turned = edge_measure::mate::turn([0.0; 3], [0.0, 0.0, 1.0], 0.5)
        .then(&Transform::translation([120.0, 100.0, 0.0]));
    let (model, copies) = model(
        dir.path(),
        &[
            (
                [40.0, 20.0, 10.0],
                Transform::translation([30.0, 30.0, 0.0]),
            ),
            ([30.0, 12.0, 6.0], turned),
        ],
    );
    let known = Surfaces::default();
    let middle = turned.apply([15.0, 6.0, 0.0]);
    let (first, _) = pick(&model, &known, [50.0, 40.0, 90.0], DOWN);
    // The lower face of the second, from below.
    let (second, _) = pick(
        &model,
        &known,
        [middle[0], middle[1], -50.0],
        [0.0, 0.0, 1.0],
    );
    let joined = |how: Join| {
        let mut model = model.clone();
        model
            .measure_join(Some(&BED), &known, &first, &second, how)
            .unwrap();
        near(reach(&model, copies[0])[1], [70.0, 50.0, 10.0]);
        model
    };
    // Middle on middle, standing on the first.
    let met = joined(Join::Centres);
    let [low, high] = reach(&met, copies[1]);
    near(
        std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
        [50.0, 40.0, 13.0],
    );
    assert!(high[1] - low[1] > 13.0, "still turned");
    // "Auto-fit" turns its sides along the other's.
    let fitted = joined(Join::Fit);
    let [low, high] = reach(&fitted, copies[1]);
    near(low, [35.0, 34.0, 10.0]);
    near(high, [65.0, 46.0, 16.0]);
    // A gap of 2.5 mm; on its head; round the first's middle.
    let apart = |model: &Model| {
        let is = |anchor| model.measure_feature(Some(&BED), &known, anchor).unwrap();
        let (fixed, moving) = (is(&first), is(&second));
        edge_measure::in_front(fixed.facing().unwrap(), moving.facing().unwrap().1)
    };
    assert!((apart(&joined(Join::Apart(2.5))) - 2.5).abs() < 1e-6);
    // On its head it is under the bed, and stands on it again.
    let flipped = joined(Join::Flip);
    let [low, high] = reach(&flipped, copies[1]);
    assert!(low[2].abs() < 1e-4 && (high[2] - 6.0).abs() < 1e-4);
    let looks = flipped
        .measure_feature(Some(&BED), &known, &second)
        .unwrap();
    near(looks.facing().unwrap().0, [0.0, 0.0, 1.0]);
    let mut round = met.clone();
    round
        .measure_join(Some(&BED), &known, &first, &second, Join::Spin(0.5))
        .unwrap();
    // About its own normal, which looks down: 0.5 the other way is 0.
    let [low, high] = reach(&round, copies[1]);
    near(low, [35.0, 34.0, 10.0]);
    near(high, [65.0, 46.0, 16.0]);
    // Into the bed as well, just as it was asked for.
    let sunk = joined(Join::Apart(-12.0));
    assert!((reach(&sunk, copies[1])[0][2] + 2.0).abs() < 1e-3);
    // One part with itself is nothing to put together.
    let mut same = model.clone();
    assert!(
        same.measure_join(Some(&BED), &known, &first, &first, Join::Centres)
            .is_err()
    );
}

#[test]
fn points_are_put_a_distance_apart_and_a_length_is_scaled() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = model(
        dir.path(),
        &[
            ([10.0; 3], Transform::translation([30.0, 30.0, 0.0])),
            ([10.0; 3], Transform::translation([80.0, 90.0, 0.0])),
        ],
    );
    let known = Surfaces::default();
    let (first, a) = pick(&model, &known, [39.9, 39.9, 90.0], DOWN);
    let (second, b) = pick(&model, &known, [80.1, 90.1, 90.0], DOWN);
    assert!(matches!((&a, &b), (Feature::Point(_), Feature::Point(_))));
    let span = measure(&a, &b).direct.unwrap();
    assert!((span.length - 40.0_f64.hypot(50.0)).abs() < 1e-4);
    model
        .measure_join(
            Some(&BED),
            &known,
            &first,
            &second,
            Join::Axes([5.0, 0.0, 0.0]),
        )
        .unwrap();
    near(reach(&model, copies[1])[0], [45.0, 40.0, 0.0]);
    model
        .measure_join(Some(&BED), &known, &first, &second, Join::Points)
        .unwrap();
    near(reach(&model, copies[1])[0], [40.0, 40.0, 0.0]);
    // 10 mm made 15, on the bed still.
    model.measure_scale(Some(&BED), copies[0], 1.5).unwrap();
    let [low, high] = reach(&model, copies[0]);
    near(low, [27.5, 27.5, 0.0]);
    near(high, [42.5, 42.5, 15.0]);
    assert!(model.measure_scale(Some(&BED), copies[0], 0.0).is_err());
}

#[test]
fn a_part_put_on_another_stays_up_and_the_two_become_one_object() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = model(
        dir.path(),
        &[
            (
                [40.0, 20.0, 10.0],
                Transform::translation([30.0, 30.0, 0.0]),
            ),
            (
                [30.0, 12.0, 6.0],
                Transform::translation([120.0, 100.0, 0.0]),
            ),
        ],
    );
    let known = Surfaces::default();
    let (first, _) = pick(&model, &known, [50.0, 40.0, 90.0], DOWN);
    let (second, _) = pick(&model, &known, [135.0, 106.0, -50.0], [0.0, 0.0, 1.0]);
    let join = |model: &mut Model, how| {
        model
            .measure_join(Some(&BED), &known, &first, &second, how)
            .unwrap()
    };
    assert!(join(&mut model, Join::Centres), "lifted off the bed");
    assert!(!join(&mut model, Join::Spin(0.1)), "said once");
    let lid = model.objects()[1].id();
    assert!(!model.objects()[1].auto_drop());
    // Moved across the bed it keeps its height; with "Auto-Drop" on again
    // it comes down.
    let scene = model.in_scene(Some(&BED), copies[1]).unwrap().0;
    let aside = scene.then(&Transform::translation([5.0, 0.0, 0.0]));
    model
        .set_transforms(Some(&BED), &[(copies[1], aside)])
        .unwrap();
    assert!((reach(&model, copies[1])[0][2] - 10.0).abs() < 1e-3);
    let mut down = model.clone();
    down.set_auto_drop(Some(&BED), &[lid], true).unwrap();
    assert!(reach(&down, copies[1])[0][2].abs() < 1e-6);

    // One object of both, where they stood.
    model.set_filament(Some(&BED), lid, 2).unwrap();
    let was: Vec<String> = (model.objects().iter())
        .map(|object| object.name().to_owned())
        .collect();
    let was: Vec<_> = was.iter().map(|name| Some(name.as_str())).collect();
    let made = model.assemble(Some(&BED), &copies).unwrap();
    assert_eq!(model.objects().len(), 1);
    let object = &model.objects()[0];
    assert_eq!((object.name(), object.parts()), ("Assembly", 2));
    assert!(object.auto_drop());
    let filaments: Vec<_> = (object.shape().parts().iter())
        .map(|part| part.own_filament)
        .collect();
    assert_eq!(filaments, [None, Some(2)]);
    // Each is called what its object was.
    let names: Vec<_> = (object.shape().parts().iter())
        .map(|part| part.name.as_deref())
        .collect();
    assert_eq!(names, was);
    let [low, high] = reach(&model, made);
    near(low, [30.0, 30.0, 0.0]);
    near([high[2], 0.0, 0.0], [16.0, 0.0, 0.0]);
    assert!(model.assemble(Some(&BED), &[made]).is_err());
}
