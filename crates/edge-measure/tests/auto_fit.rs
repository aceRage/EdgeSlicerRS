//! "Auto-Fit Assembly": what parts are put together by.

use edge_measure::auto_fit::{Fitting, fit, fittings};
use edge_mesh::{
    Mesh, Transform,
    primitives::{cylinder, sphere},
};

fn cuboid(low: [f32; 3], high: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(low, high))
}

fn pin_of(radius: f64) -> Mesh {
    cylinder(radius, 100.0)
}

fn put(mesh: &Mesh, to: &Transform) -> Mesh {
    let mut out = Mesh::default();
    out.append(mesh, to);
    out
}

fn turned() -> Transform {
    edge_measure::mate::turn([3.0, 1.0, 2.0], [0.6, 0.0, 0.8], 0.7)
        .then(&Transform::translation([40.0, -7.0, 5.0]))
}

fn reach(mesh: &Mesh) -> [[f64; 3]; 2] {
    let mut out = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for vertex in &mesh.vertices {
        for k in 0..3 {
            out[0][k] = out[0][k].min(f64::from(vertex[k]));
            out[1][k] = out[1][k].max(f64::from(vertex[k]));
        }
    }
    out
}

/// A lid as large as the box's top, lying askew beside it, is put on a face
/// of its size, square with it and outside it.
#[test]
fn a_lid_goes_on_the_face_of_its_size() {
    let box_ = cuboid([0.0; 3], [30.0, 20.0, 50.0]);
    let lid = put(&cuboid([0.0; 3], [30.0, 20.0, 2.0]), &turned());
    let to = fit(&mut fittings(&box_), &fittings(&lid)).unwrap();
    let [low, high] = reach(&put(&lid, &to));
    for (k, size) in [(0, 30.0), (1, 20.0)] {
        assert!(
            low[k].abs() < 1e-3 && (high[k] - size).abs() < 1e-3,
            "{low:?} {high:?}"
        );
    }
    // Of the two faces of that size, on the upper.
    assert!((low[2] - 50.0).abs() < 1e-3, "{low:?} {high:?}");
}

/// A pin is told from its ways alone and goes on the axis of what is of
/// nearly its radius; one much thicker does not.
#[test]
fn a_pin_goes_on_the_axis_of_its_radius() {
    let pin = put(&pin_of(5.0), &turned());
    let radius = |mesh: &Mesh| {
        fittings(mesh).all.into_iter().find_map(|one| match one {
            Fitting::Shaft { radius, .. } => Some(radius),
            _ => None,
        })
    };
    assert!((radius(&pin).unwrap() - 5.0).abs() < 0.05);
    assert_eq!(radius(&cuboid([0.0; 3], [10.0; 3])), None);
    let post = pin_of(5.2);
    let to = fit(&mut fittings(&post), &fittings(&pin)).unwrap();
    let [low, high] = reach(&put(&pin, &to));
    for k in 0..2 {
        assert!((low[k] + high[k]).abs() < 0.1, "{low:?} {high:?}");
        assert!((high[k] - low[k] - 10.0).abs() < 0.1, "{low:?} {high:?}");
    }
}

/// A ball goes to the middle of a ball of its size, unturned.
#[test]
fn a_ball_goes_to_the_middle_of_another() {
    let ball = sphere(8.0);
    let to = fit(&mut fittings(&ball), &fittings(&put(&ball, &turned()))).unwrap();
    let centre = |mesh: &Mesh| {
        fittings(mesh).all.into_iter().find_map(|one| match one {
            Fitting::Ball { centre, .. } => Some(centre),
            _ => None,
        })
    };
    let [a, b] = [
        centre(&ball).unwrap(),
        centre(&put(&put(&ball, &turned()), &to)).unwrap(),
    ];
    assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-3), "{a:?} {b:?}");
}

/// A peg goes into a hole of its radius and does not stand on it.
#[test]
fn a_peg_goes_into_its_hole() {
    use edge_mesh::boolean::{Op, Solid};
    let hole = put(
        &cylinder(4.0, 12.0),
        &Transform::translation([15.0, 10.0, 16.0]),
    );
    let [block, hole] =
        [&cuboid([0.0; 3], [30.0, 20.0, 20.0]), &hole].map(|m| Solid::new(m).unwrap());
    let block = block
        .boolean(&hole, Op::Difference)
        .unwrap()
        .mesh()
        .unwrap();
    let peg = put(&cylinder(3.9, 10.0), &turned());
    let to = fit(&mut fittings(&block), &fittings(&peg)).unwrap();
    let [low, high] = reach(&put(&peg, &to));
    let is = [low[0], low[1], low[2], high[2]];
    let want = [11.1, 6.1, 10.0, 20.0];
    assert!((0..4).all(|k| (is[k] - want[k]).abs() < 0.05), "{is:?}");
}

/// Two parts are not put in one place: the second lid goes on the other
/// face of its size, and a second peg finds no hole left.
#[test]
fn a_place_is_used_once() {
    let mut box_ = fittings(&cuboid([0.0; 3], [30.0, 20.0, 50.0]));
    let lid = put(&cuboid([0.0; 3], [30.0, 20.0, 2.0]), &turned());
    let mut feet: Vec<f64> = (0..2)
        .map(|_| reach(&put(&lid, &fit(&mut box_, &fittings(&lid)).unwrap()))[0][2])
        .collect();
    feet.sort_by(f64::total_cmp);
    assert!(
        (feet[0] + 2.0).abs() < 1e-3 && (feet[1] - 50.0).abs() < 1e-3,
        "{feet:?}"
    );

    let mut post = fittings(&pin_of(5.0));
    let round = |of: &edge_measure::auto_fit::Fittings| {
        (of.all.iter()).any(|one| !matches!(one, Fitting::Face { .. }))
    };
    assert!(round(&post));
    fit(&mut post, &fittings(&pin_of(5.0))).unwrap();
    assert!(!round(&post));
}
