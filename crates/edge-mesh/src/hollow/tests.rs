use super::*;
use crate::primitives::{cuboid, cylinder, sphere};

fn found(mesh: &Mesh, thickness: f64) -> Option<Cavity> {
    cavity(mesh, thickness, &|| false).unwrap()
}

/// How far each corner of a cavity is from the part's surface, least and
/// most.
fn walls(part: &Mesh, cavity: &Mesh) -> (f64, f64) {
    let tree = Tree::new(part);
    (cavity.vertices.iter())
        .map(|p| tree.distance(p.map(f64::from), 1e9, None).0)
        .fold((f64::MAX, 0.0), |(low, high), d| (low.min(d), high.max(d)))
}

#[test]
fn a_block_keeps_a_shell_of_the_thickness_with_rounded_corners() {
    let part = Mesh::from_triangle_soup(cuboid([-15.0, -12.0, 0.0], [15.0, 12.0, 20.0]));
    let made = found(&part, 3.0).unwrap();
    assert_eq!((made.bodies, made.hollowed), (1, 1));
    let (low, high) = made.mesh.bounds().unwrap();
    for (got, wanted) in low
        .iter()
        .chain(&high)
        .zip([-12.0, -9.0, 3.0, 12.0, 9.0, 17.0])
    {
        assert!((got - wanted).abs() < 1e-3, "{got} for {wanted}");
    }
    let (least, _) = walls(&part, &made.mesh);
    assert!((least - 3.0).abs() < 1e-3, "{least}");
    // A box of 24 x 18 x 14 mm with every edge rounded by 2 mm: a box of 20
    // x 14 x 10 grown by a ball of that radius.
    let ball = std::f64::consts::PI * 4.0;
    let volume = 2800.0
        + 2.0 * 2.0 * (20.0 * 14.0 + 20.0 * 10.0 + 14.0 * 10.0)
        + ball * (20.0 + 14.0 + 10.0)
        + ball * 8.0 / 3.0;
    let got = made.mesh.signed_volume();
    // Less for the grid, which rounds the core's edges off by a step.
    assert!((got / volume - 1.0).abs() < 0.005, "{got} for {volume}");
}

#[test]
fn what_is_no_deeper_than_the_thickness_and_two_millimetres_stays_solid() {
    let block = |side: f32| Mesh::from_triangle_soup(cuboid([0.0; 3], [side, side, side]));
    assert!(found(&block(9.9), 3.0).is_none());
    assert!(found(&block(10.6), 3.0).is_some());
    assert!(found(&block(5.3), 0.5).is_some());
    assert!(found(&Mesh::default(), 3.0).is_none());
}

#[test]
fn a_ball_keeps_the_same_shell_all_round() {
    let made = found(&sphere(12.0), 2.5).unwrap();
    let (least, most) = walls(&sphere(12.0), &made.mesh);
    assert!(least > 2.49 && most < 2.52, "{least} to {most}");
    // Closed: every edge is met once each way.
    let mut edges = std::collections::HashMap::new();
    for t in &made.mesh.triangles {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
        }
    }
    assert!(edges.values().all(|round| *round == 0));
}

#[test]
fn bodies_that_overlap_are_one_and_a_void_of_the_part_is_no_surface() {
    let left = cuboid([0.0; 3], [12.0, 20.0, 20.0]);
    let whole = Mesh::from_triangle_soup(cuboid([0.0; 3], [22.0, 20.0, 20.0]));
    let mut both = Mesh::from_triangle_soup(left);
    both.append(
        &Mesh::from_triangle_soup(cuboid([10.0, 0.0, 0.0], [22.0, 20.0, 20.0])),
        &crate::Transform::IDENTITY,
    );
    let volume = |mesh: &Mesh| found(mesh, 3.0).unwrap().mesh.signed_volume();
    let wanted = volume(&whole);
    assert!((volume(&both) / wanted - 1.0).abs() < 1e-3);
    let mut void = whole.clone();
    let inner = crate::primitives::inverted(cuboid([10.0; 3], [12.0; 3]));
    void.append(
        &Mesh::from_triangle_soup(inner),
        &crate::Transform::IDENTITY,
    );
    assert_eq!(volume(&void), wanted);
    assert_eq!(found(&void, 3.0).unwrap().bodies, 1);
}

#[test]
fn a_body_too_thin_beside_one_that_is_not_is_counted() {
    let mut part = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    part.append(
        &cylinder(3.0, 20.0),
        &crate::Transform::translation([30.0, 10.0, 0.0]),
    );
    let made = found(&part, 3.0).unwrap();
    assert_eq!((made.bodies, made.hollowed), (2, 1));
    // The pin gets no cavity of its own.
    assert!(made.mesh.bounds().unwrap().1[0] < 17.01);
}

/// The reference's shell is up to 0.3 mm short of the thickness under the
/// rim of such a cavity's floor.
#[test]
fn the_shell_is_no_thinner_where_a_leaning_wall_meets_the_floor() {
    let part = crate::primitives::cone(16.0, 30.0);
    let made = found(&part, 2.4).unwrap();
    let (least, _) = walls(&part, &made.mesh);
    assert!(least > 2.39, "{least}");
}
