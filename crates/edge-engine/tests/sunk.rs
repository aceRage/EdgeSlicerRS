//! Objects sunk into the bed by hand (Selection.cpp `ensure_not_below_bed`,
//! `drop`; GLCanvas3D.cpp `do_move`, `do_rotate`; AutoDrop.cpp): what a
//! move, a turn, "Lay on face", "Drop" and arranging do with them.

use std::path::Path;

use edge_config::{Settings, Value};
use edge_engine::{Bed, BedEdge, Model, OrientScope, Saving, Transform};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

/// Boxes, each an object of its own from its corner of least X, Y and Z,
/// moved by `at`.
fn boxes(dir: &Path, boxes: &[([f32; 3], [f64; 3])]) -> (Model, Vec<u64>) {
    let mut model = Model::new();
    model.add_plate(Some(&BED)).unwrap();
    for (nr, (size, _)) in boxes.iter().enumerate() {
        let path = dir.join(format!("box{nr}.stl"));
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], *size));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        let read = Model::open(&path).unwrap();
        model.import(Some(&BED), &read, None).unwrap();
    }
    let copies: Vec<u64> = (model.objects().iter())
        .map(|object| object.copies()[0].id())
        .collect();
    for (copy, (_, at)) in copies.iter().zip(boxes) {
        put(&mut model, *copy, Transform::translation(*at));
    }
    (model, copies)
}

fn put(model: &mut Model, copy: u64, to: Transform) {
    model.set_transforms(Some(&BED), &[(copy, to)]).unwrap();
}

fn moved(model: &mut Model, copy: u64, z: f64) {
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    put(
        model,
        copy,
        scene.then(&Transform::translation([0.0, 0.0, z])),
    );
}

/// A copy's lowest and highest point.
fn heights(model: &Model, copy: u64) -> [f64; 2] {
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    [low[2], high[2]]
}

#[track_caller]
fn near(found: [f64; 2], wanted: [f64; 2]) {
    assert!(
        (0..2).all(|k| (found[k] - wanted[k]).abs() < 1e-6),
        "{found:?} for {wanted:?}"
    );
}

#[test]
fn a_move_down_sinks_and_a_move_up_comes_back_to_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(dir.path(), &[([20.0, 20.0, 10.0], [50.0, 50.0, 0.0])]);
    let copy = copies[0];
    assert_eq!(model.sunk(copy), 0.0);
    moved(&mut model, copy, -4.0);
    near(heights(&model, copy), [-4.0, 6.0]);
    assert!((model.sunk(copy) - 4.0).abs() < 1e-6);
    // Sideways, and up but not out, it stays as deep as it is put.
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    put(
        &mut model,
        copy,
        scene.then(&Transform::translation([5.0, 0.0, 1.0])),
    );
    near(heights(&model, copy), [-3.0, 7.0]);
    // Over the bed it is brought down: "Auto-Drop".
    moved(&mut model, copy, 8.0);
    near(heights(&model, copy), [0.0, 10.0]);
    // Never wholly under it: 0.05 mm shows (`SINKING_MIN_Z_THRESHOLD`).
    moved(&mut model, copy, -30.0);
    near(heights(&model, copy), [-9.95, 0.05]);
    // With "Auto-Drop" off likewise, and there a height is kept.
    let object = model.objects()[0].id();
    model.set_auto_drop(Some(&BED), &[object], false).unwrap();
    moved(&mut model, copy, -30.0);
    near(heights(&model, copy), [-9.95, 0.05]);
    moved(&mut model, copy, 12.95);
    near(heights(&model, copy), [3.0, 13.0]);
    assert_eq!(model.sunk(copy), 0.0);
}

#[test]
fn a_turn_leaves_sunk_what_was_and_stands_what_stood() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(dir.path(), &[([20.0, 20.0, 10.0], [50.0, 50.0, 0.0])]);
    let copy = copies[0];
    // Tipped by a right angle about X at its corner: from y 50 to z.
    let tip = |model: &Model, about: [f64; 3]| {
        let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
        let turn = Transform {
            rows: [
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
        };
        scene
            .then(&Transform::translation(about.map(|c| -c)))
            .then(&turn)
            .then(&Transform::translation(about))
    };
    // About its middle it would reach 5 mm under the bed; it stood, so it
    // stands (`min_z_before`).
    let to = tip(&model, [60.0, 60.0, 5.0]);
    put(&mut model, copy, to);
    near(heights(&model, copy), [0.0, 20.0]);
    // Sunk, a turn about its middle leaves it as deep as it comes to be.
    moved(&mut model, copy, -10.0);
    let to = tip(&model, [60.0, 60.0, 0.0]);
    put(&mut model, copy, to);
    near(heights(&model, copy), [-5.0, 5.0]);
}

#[test]
fn lay_on_face_and_drop_put_it_on_the_bed_whatever_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(
        dir.path(),
        &[
            ([20.0, 20.0, 10.0], [50.0, 50.0, 0.0]),
            ([20.0, 20.0, 10.0], [90.0, 50.0, 0.0]),
        ],
    );
    let copy = copies[0];
    let object = model.objects()[0].id();
    // Sunk, then laid on its side: 20 mm high from the bed.
    moved(&mut model, copy, -4.0);
    model
        .lay_on_face(Some(&BED), copy, [1.0, 0.0, 0.0])
        .unwrap();
    near(heights(&model, copy), [0.0, 20.0]);
    // With "Auto-Drop" off and in the air as well (`rule.force`), and it
    // stays off.
    model.set_auto_drop(Some(&BED), &[object], false).unwrap();
    moved(&mut model, copy, 7.0);
    model
        .lay_on_face(Some(&BED), copy, [0.0, 0.0, -1.0])
        .unwrap();
    near(heights(&model, copy), [0.0, 10.0]);
    assert!(!model.objects()[0].auto_drop());

    // "Auto orient" the same, though it stands the best way already.
    moved(&mut model, copies[1], -4.0);
    let scope = OrientScope::Selected(&copies[1..]);
    let done = model.orient(Some(&BED), None, scope).unwrap();
    assert_eq!(done.turned, copies[1..]);
    near(heights(&model, copies[1]), [0.0, 10.0]);
    let scope = OrientScope::Selected(&copies[1..]);
    let done = model.orient(Some(&BED), None, scope).unwrap();
    assert!(done.turned.is_empty());

    // "Drop": together, by the lowest of them. The first keeps heights, the
    // second is 4 mm deep: it comes up 4 mm and the first with it.
    moved(&mut model, copy, 3.0);
    moved(&mut model, copies[1], -4.0);
    model.drop_to_bed(Some(&BED), &copies).unwrap();
    near(heights(&model, copy), [7.0, 17.0]);
    near(heights(&model, copies[1]), [0.0, 10.0]);
    // By itself the first comes down.
    model.drop_to_bed(Some(&BED), &[copy]).unwrap();
    near(heights(&model, copy), [0.0, 10.0]);
    assert!(!model.objects()[0].auto_drop());
    assert!(model.drop_to_bed(Some(&BED), &[]).is_err());
}

#[test]
fn a_part_moved_down_sinks_its_object_and_drops_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(
        dir.path(),
        &[
            ([20.0, 20.0, 10.0], [50.0, 50.0, 0.0]),
            ([10.0, 10.0, 6.0], [70.0, 50.0, 0.0]),
        ],
    );
    let copy = model.assemble(Some(&BED), &copies).unwrap();
    let object = &model.objects()[0];
    let (id, second) = (object.id(), object.shape().part_ids()[1]);
    let down = (object.shape().parts()[1].transform).then(&Transform::translation([0., 0., -2.5]));
    model
        .set_part_transforms(Some(&BED), id, &[(second, down)])
        .unwrap();
    near(heights(&model, copy), [-2.5, 10.0]);
    model.drop_parts(Some(&BED), copy, &[second]).unwrap();
    near(heights(&model, copy), [0.0, 10.0]);
    // Lifted within the object the other part still carries it.
    let up = (model.objects()[0].shape().parts()[1].transform)
        .then(&Transform::translation([0.0, 0.0, 8.0]));
    model
        .set_part_transforms(Some(&BED), id, &[(second, up)])
        .unwrap();
    near(heights(&model, copy), [0.0, 14.0]);
}

#[test]
fn only_what_is_over_the_bed_has_to_be_on_the_plate() {
    let dir = tempfile::tempdir().unwrap();
    // A plate of 40 mm, 2 mm thick, with a pillar of 10 mm in its middle.
    let (mut model, copies) = boxes(
        dir.path(),
        &[
            ([40.0, 40.0, 2.0], [5.0, 50.0, 0.0]),
            ([10.0, 10.0, 12.0], [20.0, 65.0, 0.0]),
        ],
    );
    let copy = model.assemble(Some(&BED), &copies).unwrap();
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    // 10 mm of the plate over the edge.
    put(
        &mut model,
        copy,
        scene.then(&Transform::translation([-15.0, 0.0, 0.0])),
    );
    assert!(model.overhangs(Some(&BED), copy));
    // The plate under the bed, only the pillar is printed, from x 5.
    moved(&mut model, copy, -3.0);
    assert!(!model.overhangs(Some(&BED), copy));
    // A slanted wall counts where it goes through the bed: 1 mm of the
    // plate is over it again.
    moved(&mut model, copy, 2.0);
    assert!(model.overhangs(Some(&BED), copy));
}

/// A round bed has no corners: what stands in one of the box round it is
/// off the bed, also when that box is not left.
#[test]
fn over_a_round_beds_edge() {
    let corners: Vec<String> = (0..72)
        .map(|at| f64::from(at) * std::f64::consts::TAU / 72.0)
        .map(|at| {
            format!(
                "\"{:.3}x{:.3}\"",
                100.0 + 100.0 * at.cos(),
                100.0 + 100.0 * at.sin()
            )
        })
        .collect();
    let settings = Settings::from_json(&format!(
        r#"{{"printable_area": [{}]}}"#,
        corners.join(", ")
    ))
    .unwrap();
    let edge = BedEdge::in_settings(&settings).unwrap();
    assert!(matches!(edge, BedEdge::Round { .. }));
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(
        dir.path(),
        &[
            ([20.0, 20.0, 10.0], [90.0, 90.0, 0.0]),
            ([20.0, 20.0, 10.0], [30.0, 30.0, 0.0]),
            ([20.0, 20.0, 10.0], [28.0, 28.0, 0.0]),
            ([20.0, 20.0, 10.0], [2.0, 2.0, 0.0]),
        ],
    );
    let over: Vec<bool> = (copies.iter())
        .map(|copy| model.over_the_curve(Some(&BED), &edge, *copy))
        .collect();
    // The third one's corner is 102 mm from the middle.
    assert_eq!(over, [false, false, true, true]);
    assert!(!model.overhangs(Some(&BED), copies[3]));
    // Turned an eighth its side faces the edge and it fits.
    let (scene, _) = model.in_scene(Some(&BED), copies[2]).unwrap();
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let turned = Transform::translation([-38.0, -38.0, 0.0])
        .then(&Transform {
            rows: [
                [half, half, 0.0],
                [-half, half, 0.0],
                [0.0, 0.0, 1.0],
                [0.0; 3],
            ],
        })
        .then(&Transform::translation([38.0, 38.0, 0.0]));
    put(&mut model, copies[2], scene.then(&turned));
    assert!(!model.over_the_curve(Some(&BED), &edge, copies[2]));
    // Beside the bed's box it is on no plate and in nobody's way.
    let (scene, _) = model.in_scene(Some(&BED), copies[3]).unwrap();
    let away = Transform::translation([-60.0, 0.0, 0.0]);
    put(&mut model, copies[3], scene.then(&away));
    assert!(!model.over_the_curve(Some(&BED), &edge, copies[3]));
}

#[test]
fn arranging_and_a_saved_project_keep_the_depth() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, copies) = boxes(
        dir.path(),
        &[
            ([20.0, 20.0, 10.0], [5.0, 5.0, 0.0]),
            ([20.0, 20.0, 10.0], [10.0, 5.0, 0.0]),
        ],
    );
    moved(&mut model, copies[0], -4.0);
    model.arrange(Some(&BED), None).unwrap();
    let place = |model: &Model, copy| model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let (a, b) = (place(&model, copies[0]), place(&model, copies[1]));
    assert!(a[1][0] <= b[0][0] || b[1][0] <= a[0][0] || a[1][1] <= b[0][1] || b[1][1] <= a[0][1]);
    near(heights(&model, copies[0]), [-4.0, 6.0]);
    near(heights(&model, copies[1]), [0.0, 10.0]);

    let path = dir.path().join("sunk.3mf");
    // A file that names no printer is no project: its objects are stood on
    // the bed when it is read.
    let mut settings = Settings::default();
    settings.insert("printer_settings_id", Value::One("A printer".into()));
    let saving = Saving::Settings {
        settings,
        presets: false,
    };
    model.save(&path, &saving, Some(&BED)).unwrap();
    let read = Model::open_in_window(&path).unwrap();
    let deep = read.objects()[0].copies()[0].id();
    near(heights(&read, deep), [-4.0, 6.0]);
    assert!((read.sunk(deep) - 4.0).abs() < 1e-6);
}

/// On a smaller bed than a project was laid out for, what stands on a plate
/// goes to the middle of it together where any of it reached over the edge.
#[test]
fn a_layout_too_near_the_edge_of_a_smaller_bed_goes_to_its_middle() {
    let dir = tempfile::tempdir().unwrap();
    let laid = [
        ([10.0; 3], [10.0, 10.0, 0.0]),
        ([40.0; 3], [150.0, 40.0, 0.0]),
    ];
    let (mut model, copies) = boxes(dir.path(), &laid);
    let small = Bed {
        min: [0.0, 0.0],
        max: [180.0, 180.0],
    };
    let across = |model: &Model| -> Vec<[f64; 2]> {
        (copies.iter())
            .map(|copy| model.in_scene(Some(&small), *copy).unwrap().1.unwrap()[0])
            .map(|low| [low[0].round(), low[1].round()])
            .collect()
    };
    assert_eq!(model.centre_overflowing(&BED), 0);
    assert_eq!(across(&model), [[10.0, 10.0], [150.0, 40.0]]);
    // 180 mm across and 70 mm deep in all.
    assert_eq!(model.centre_overflowing(&small), 1);
    assert_eq!(across(&model), [[0.0, 55.0], [140.0, 85.0]]);
    assert_eq!(model.centre_overflowing(&small), 0);
}
