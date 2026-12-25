//! A part edited by its faces and edges ("Edit", GLGizmoEdit.cpp): pushed
//! and cut as it stands in the scene, with what is painted on it.

use edge_engine::{
    Bed, Model, PaintKind, Transform,
    edited::{Along, Bevel, Grow, Looks, PushError},
    measure::{Anchor, Pick, Surfaces, Take},
};
use edge_mesh::{Mesh, boolean::check, primitives::cuboid, selector::code};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};
const FLAT: Grow = Grow::Flat { within: 1.0 };
const EDGES: Along = Along {
    bend: 30.0,
    on: 35.0,
};

fn block() -> (Model, u64, u64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let read = Model::open(&path).unwrap();
    let mut model = Model::new();
    model.add_plate(Some(&BED)).unwrap();
    model.import(Some(&BED), &read, None).unwrap();
    let object = &model.objects()[0];
    let (copy, part) = (object.copies()[0].id(), object.shape().part_ids()[0]);
    (model, copy, part)
}

/// What a line down onto the first copy meets, `on` from the middle of
/// its box.
fn pick(model: &Model, on: [f64; 2]) -> Anchor {
    let [low, high] = bounds(model);
    let from = [
        (low[0] + high[0]) / 2.0 + on[0],
        (low[1] + high[1]) / 2.0 + on[1],
        100.0,
    ];
    let hit = model.measure_hit(
        Some(&BED),
        &Surfaces::default(),
        from,
        [0.0, 0.0, -1.0],
        &|_| 0.0,
        Pick::Triangle,
        Take::Point,
    );
    hit.unwrap().0
}

/// The first copy's box in the scene.
fn bounds(model: &Model) -> [[f64; 3]; 2] {
    let object = &model.objects()[0];
    let part = &object.shape().parts()[0];
    let world = part.transform.then(&object.copies()[0].transform());
    let mut out = [[f64::MAX; 3], [f64::MIN; 3]];
    for corner in &part.mesh.vertices {
        let at = world.apply(corner.map(f64::from));
        for k in 0..3 {
            out[0][k] = out[0][k].min(at[k]);
            out[1][k] = out[1][k].max(at[k]);
        }
    }
    out
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

/// How much of the part is painted with each of two states, in mm² of its
/// own mesh.
fn painted(model: &Model, kind: PaintKind) -> [f64; 2] {
    let part = &model.objects()[0].shape().parts()[0];
    let mut out = [0.0; 2];
    for (t, text) in part.paint_codes(kind) {
        for ([a, b, c], state) in code::pieces(&text, part.mesh.triangle(t as usize)).unwrap() {
            let side =
                |p: [f32; 3]| -> [f64; 3] { std::array::from_fn(|k| f64::from(p[k] - a[k])) };
            let ([ux, uy, uz], [vx, vy, vz]) = (side(b), side(c));
            let area = (uy * vz - uz * vy)
                .hypot(uz * vx - ux * vz)
                .hypot(ux * vy - uy * vx)
                / 2.0;
            if (1..=2).contains(&state) {
                out[usize::from(state) - 1] += area;
            }
        }
    }
    out
}

#[test]
fn a_push_is_as_far_as_it_is_told_and_keeps_the_paint() {
    let (mut model, copy, _) = block();
    // Twice as high in the scene.
    let (object, own) = (
        model.objects()[0].id(),
        model.objects()[0].copies()[0].transform(),
    );
    let mut high = Transform::scaling(1.0);
    high.rows[2][2] = 2.0;
    model
        .set_transforms(Some(&BED), &[(copy, high.then(&own))])
        .unwrap();
    let anchor = pick(&model, [3.0, 2.0]);
    let part = anchor.part;
    let codes = vec![(anchor.triangle, "8".to_owned()), (0, "4".to_owned())];
    model
        .set_paint(Some(&BED), object, PaintKind::Color, &[(part, codes)])
        .unwrap();
    let before = painted(&model, PaintKind::Color);
    near(before[1], 200.0, 1e-6);
    let looks = Looks::default();
    let look = model.edit_look(Some(&BED), &looks, &anchor).unwrap();
    near(look.face(FLAT).unwrap().area, 400.0, 1e-3);
    let done = model.edit_push(Some(&BED), &looks, &anchor, FLAT, 5.0);
    assert_eq!(done.unwrap(), Ok(()));
    let [low, top] = bounds(&model);
    near(low[2], 0.0, 1e-4);
    near(top[2], 25.0, 1e-4);
    near(painted(&model, PaintKind::Color)[1], 200.0, 1e-6);
    // The pick is still on the face, and one too far changes nothing.
    let done = model.edit_push(Some(&BED), &looks, &anchor, FLAT, -25.0);
    assert_eq!(done.unwrap(), Err(PushError::InsideOut));
    near(bounds(&model)[1][2], 25.0, 1e-4);
    let done = model.edit_push(Some(&BED), &looks, &anchor, FLAT, -15.0);
    assert_eq!(done.unwrap(), Ok(()));
    near(bounds(&model)[1][2], 10.0, 1e-4);
}

#[test]
fn a_chamfer_keeps_what_is_painted() {
    let (mut model, _, part) = block();
    let object = model.objects()[0].id();
    let anchor = pick(&model, [9.0, 0.5]);
    let up: Vec<u32> = {
        let mesh = &model.objects()[0].shape().parts()[0].mesh;
        let level = |t: &usize| {
            let [a, b, c] = mesh.triangle(*t);
            a[2] == b[2] && b[2] == c[2] && a[2] == mesh.bounds().unwrap().1[2]
        };
        (0..mesh.triangles.len())
            .filter(level)
            .map(|t| t as u32)
            .collect()
    };
    assert_eq!(up.len(), 2);
    // The top half one colour, half another, and supports on one piece in
    // four of one half.
    let codes = vec![(up[0], "4".to_owned()), (up[1], "8".to_owned())];
    model
        .set_paint(Some(&BED), object, PaintKind::Color, &[(part, codes)])
        .unwrap();
    let four = code::write(&[
        code::Node::Split {
            sides: 3,
            special: 0,
        },
        code::Node::Leaf(1),
        code::Node::Leaf(0),
        code::Node::Leaf(0),
        code::Node::Leaf(0),
    ]);
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(part, vec![(up[0], four)])],
        )
        .unwrap();
    near(painted(&model, PaintKind::Supports)[0], 50.0, 1e-3);
    let how = Bevel {
        width: 2.0,
        segments: 1,
    };
    let looks = Looks::default();
    let (chain, _) = (model.edit_look(Some(&BED), &looks, &anchor).unwrap())
        .chain(EDGES)
        .unwrap();
    assert_eq!(chain.edges.len(), 1);
    let done = model.edit_bevel(Some(&BED), &looks, &anchor, EDGES, &how);
    assert_eq!(done.unwrap(), Ok(2.0));
    let part = &model.objects()[0].shape().parts()[0];
    assert!(check::defects(&part.mesh).is_clean());
    near(part.mesh.signed_volume(), 4000.0 - 40.0, 1e-3);
    // The strip along the edge is as painted as what is beside it: the
    // half of the top nearest to it is its colour, the half of the side is
    // bare.
    let [one, two] = painted(&model, PaintKind::Color);
    let strip = 20.0 * 8.0_f64.sqrt();
    near(one + two, 360.0 + strip / 2.0, 12.0);
    assert!(one > 150.0 && two > 150.0, "{one} {two}");
    let supports = painted(&model, PaintKind::Supports)[0];
    near(supports, 50.0, 12.0);
    // The mesh is another one now: the pick is not on it any more.
    assert!(model.edit_look(Some(&BED), &looks, &anchor).is_err());
}
