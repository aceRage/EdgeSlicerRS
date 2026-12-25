//! Shapes whose corners, edges, circles and faces are known.

use std::f64::consts::{FRAC_PI_2, PI};

use edge_measure::{FaceKind, Feature, Pick, Surface, Vec3, mate, measure, stretch};
use edge_mesh::{Mesh, Transform};

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-4, "{a} for {b}");
}

fn at(a: Vec3, b: Vec3) {
    assert!(
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4),
        "{a:?} for {b:?}"
    );
}

/// A shape `high` along Z over an outline (counter-clockwise) that is seen
/// whole from its first corner.
fn prism(outline: &[[f64; 2]], high: f64) -> Mesh {
    let point = |p: [f64; 2], z: f64| [p[0] as f32, p[1] as f32, z as f32];
    let mut soup = Vec::new();
    let count = outline.len();
    for i in 0..count {
        let (a, b) = (outline[i], outline[(i + 1) % count]);
        soup.push([point(a, 0.0), point(b, 0.0), point(b, high)]);
        soup.push([point(a, 0.0), point(b, high), point(a, high)]);
        if i > 0 && i + 1 < count {
            soup.push([point(outline[0], high), point(a, high), point(b, high)]);
            soup.push([point(outline[0], 0.0), point(b, 0.0), point(a, 0.0)]);
        }
    }
    Mesh::from_triangle_soup(soup)
}

fn block() -> Mesh {
    prism(&[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]], 5.0)
}

fn ring(count: usize, radius: f64) -> Vec<[f64; 2]> {
    (0..count)
        .map(|i| {
            let (sin, cos) = (i as f64 / count as f64 * 2.0 * PI).sin_cos();
            [radius * cos, radius * sin]
        })
        .collect()
}

/// What is picked at a point of the mesh seen from outside.
fn picked(mesh: &Mesh, surface: &Surface, on: Vec3, snap: f64) -> Feature {
    let triangle = (0..mesh.triangles.len())
        .min_by(|a, b| off(mesh, *a, on).total_cmp(&off(mesh, *b, on)))
        .unwrap();
    surface.pick(triangle as u32, on, snap, Pick::Any).unwrap()
}

/// How far a point is from a triangle it is in the plane of, roughly.
fn off(mesh: &Mesh, triangle: usize, p: Vec3) -> f64 {
    let [a, b, c] = mesh.triangle(triangle).map(|v| v.map(f64::from));
    let sub = |a: Vec3, b: Vec3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: Vec3, b: Vec3| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let long = |a: Vec3| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let whole = long(cross(sub(b, a), sub(c, a)));
    let parts = long(cross(sub(a, p), sub(b, p)))
        + long(cross(sub(b, p), sub(c, p)))
        + long(cross(sub(c, p), sub(a, p)));
    (parts - whole) / whole.sqrt()
}

#[test]
fn a_block_has_corners_edges_and_faces() {
    let mesh = block();
    let surface = Surface::new(&mesh, None);
    let Feature::Face(top) = picked(&mesh, &surface, [9.0, 4.0, 5.0], 1.0) else {
        panic!("a face")
    };
    assert_eq!((top.kind, top.triangles.len()), (FaceKind::Flat, 2));
    at(top.normal, [0.0, 0.0, 1.0]);
    at(top.centre, [10.0, 5.0, 5.0]);
    assert_eq!(top.edges.len(), 4);
    let Feature::Edge(edge, None) = picked(&mesh, &surface, [9.0, 0.3, 5.0], 1.0) else {
        panic!("an edge")
    };
    near((edge[0][0] - edge[1][0]).abs(), 20.0);
    let corner = picked(&mesh, &surface, [19.8, 0.3, 5.0], 1.0);
    let Feature::Point(corner) = corner else {
        panic!("a corner")
    };
    at(corner, [20.0, 0.0, 5.0]);
    // However far a snap reaches on a small part, a face's middle is its.
    assert!(matches!(
        picked(&mesh, &surface, [9.0, 4.0, 5.0], 1e9),
        Feature::Face(_)
    ));
    assert!(surface.pick(99, [0.0; 3], 1.0, Pick::Any).is_none());
}

#[test]
fn round_borders_are_circles_and_polygons_know_their_centre() {
    let mesh = prism(&ring(64, 8.0), 3.0);
    let surface = Surface::new(&mesh, None);
    let Feature::Circle {
        centre,
        normal,
        radius,
    } = picked(&mesh, &surface, [7.99, 0.0, 3.0], 1.0)
    else {
        panic!("a circle")
    };
    at(centre, [0.0, 0.0, 3.0]);
    at(normal, [0.0, 0.0, 1.0]);
    near(radius, 8.0);
    let mesh = prism(&ring(6, 8.0), 3.0);
    let surface = Surface::new(&mesh, None);
    let Feature::Edge(_, Some(centre)) = picked(&mesh, &surface, [0.0, 6.9, 3.0], 1.0) else {
        panic!("a side of a hexagon")
    };
    at(centre, [0.0, 0.0, 3.0]);
}

#[test]
fn an_arc_in_a_border_is_a_circle_and_the_rest_edges() {
    // A slot: two half circles joined by straight sides, one of them in
    // two pieces.
    let mut outline = vec![[-10.0, -4.0], [0.0, -4.0], [10.0, -4.0]];
    outline.extend((1..16).map(|i| {
        let (sin, cos) = (f64::from(i) / 16.0 * PI - FRAC_PI_2).sin_cos();
        [10.0 + 4.0 * cos, 4.0 * sin]
    }));
    outline.extend([[10.0, 4.0], [-10.0, 4.0]]);
    outline.extend((1..16).map(|i| {
        let (sin, cos) = (f64::from(i) / 16.0 * PI + FRAC_PI_2).sin_cos();
        [-10.0 + 4.0 * cos, 4.0 * sin]
    }));
    for turn in 0..outline.len() {
        outline.rotate_left(1);
        let mesh = prism(&outline, 3.0);
        let surface = Surface::new(&mesh, None);
        for (on, centre) in [([13.99, 0.0, 3.0], 10.0), ([-13.99, 0.0, 3.0], -10.0)] {
            // The shortest side of a triangle there is under a millimetre.
            let feature = picked(&mesh, &surface, on, 1.0);
            let Feature::Circle {
                centre: is, radius, ..
            } = feature
            else {
                panic!("an arc, not {feature:?}, from corner {turn}")
            };
            at(is, [centre, 0.0, 3.0]);
            near(radius, 4.0);
        }
        let Feature::Face(face) = picked(&mesh, &surface, [0.0, 0.5, 3.0], 0.0) else {
            panic!("the top")
        };
        assert_eq!(face.edges.len(), 2, "from corner {turn}");
        for edge in face.edges.iter() {
            near((edge[0][0] - edge[1][0]).abs(), 20.0);
        }
    }
}

#[test]
fn a_circle_scaled_to_an_ellipse_is_none() {
    let mesh = prism(&ring(64, 8.0), 3.0);
    let mut uneven = mate::turn([0.0; 3], [0.0, 0.0, 1.0], 0.4);
    let mut wide = Transform::IDENTITY;
    wide.rows[0][0] = -2.0;
    uneven = wide.then(&uneven);
    uneven.rows[3] = [5.0, 6.0, 7.0];
    let first = stretch(&uneven).unwrap();
    near(first.rows[0][0], 2.0);
    near(first.rows[1][1], 1.0);
    // What is left is a turn, or a mirror.
    let left = first.inverse().unwrap().then(&uneven);
    near(left.determinant(), -1.0);
    let surface = Surface::new(&mesh, Some(&first));
    let mut stretched = mesh.clone();
    for corner in &mut stretched.vertices {
        *corner = first.apply(corner.map(f64::from)).map(|c| c as f32);
    }
    let on = [15.98, 0.35, 3.0];
    let Feature::Edge(edge, None) = picked(&stretched, &surface, on, 1.0) else {
        panic!("a side of the ellipse")
    };
    assert!(edge.iter().all(|end| end[0] > 15.0));
    assert!(stretch(&Transform::scaling(3.0)).is_none());
    assert!(stretch(&mate::turn([1.0; 3], [0.0, 1.0, 0.0], 1.0)).is_none());
    // Evenly scaled, a circle grows, and a normal stays one long.
    let whole = Surface::new(&mesh, None);
    let circle = picked(&mesh, &whole, [7.99, 0.0, 3.0], 1.0).moved(&Transform::scaling(3.0));
    let Feature::Circle {
        radius,
        normal,
        centre,
    } = circle
    else {
        panic!("a circle")
    };
    near(radius, 24.0);
    at(normal, [0.0, 0.0, 1.0]);
    at(centre, [0.0, 0.0, 9.0]);
}

#[test]
fn a_sloped_normal_stays_square_to_its_face_when_stretched_or_mirrored() {
    // A wedge with a slope of 45 degrees, made twice as long.
    let mesh = prism(&[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]], 4.0);
    let surface = Surface::new(&mesh, None);
    let slope = picked(&mesh, &surface, [5.0, 5.0, 2.0], 0.0);
    for sign in [1.0, -1.0] {
        let mut long = Transform::IDENTITY;
        long.rows[0][0] = 2.0 * sign;
        let Feature::Face(face) = slope.moved(&long) else {
            panic!("a face")
        };
        let by = 5.0f64.sqrt();
        at(face.normal, [sign / by, 2.0 / by, 0.0]);
        at(face.centre, [10.0 * sign, 5.0, 2.0]);
    }
}

fn edge(a: Vec3, b: Vec3) -> Feature {
    Feature::Edge([a, b], None)
}

#[test]
fn distances_between_features() {
    let point = Feature::Point([1.0, 2.0, 3.0]);
    let is = measure(&point, &Feature::Point([4.0, 6.0, 3.0]));
    near(is.direct.unwrap().length, 5.0);
    at(is.axes.unwrap(), [3.0, 4.0, 0.0]);
    // Beside an edge, past its end.
    let is = measure(&point, &edge([5.0, 2.0, 0.0], [9.0, 2.0, 0.0]));
    near(is.plain.unwrap().length, 3.0);
    near(is.direct.unwrap().length, 5.0);
    assert!(is.both_differ());
    // The other way round it is the same, from the other end.
    let back = measure(&edge([5.0, 2.0, 0.0], [9.0, 2.0, 0.0]), &point);
    at(back.direct.unwrap().from, [5.0, 2.0, 0.0]);
    // Over a circle's centre: how high it is, not the radius.
    let circle = Feature::Circle {
        centre: [1.0, 2.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        radius: 9.0,
    };
    near(measure(&point, &circle).direct.unwrap().length, 3.0);
    // Two edges that pass one another in their middles.
    let is = measure(
        &edge([-5.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
        &edge([0.0, -5.0, 2.0], [0.0, 5.0, 2.0]),
    );
    near(is.plain.unwrap().length, 2.0);
    near(is.angle.unwrap().angle, FRAC_PI_2);
    // Edges alongside one another, of any length.
    let is = measure(
        &edge([0.0, 0.0, 0.0], [7.0, 0.0, 0.0]),
        &edge([3.0, 4.0, 0.0], [1.0, 4.0, 0.0]),
    );
    near(is.plain.unwrap().length, 4.0);
    near(is.angle.unwrap().angle, 0.0);
    // Lengths whose product with the angle is 1 are not "parallel".
    let is = measure(
        &edge([0.0; 3], [2.0, 0.0, 0.0]),
        &edge([0.0; 3], [0.5, 0.75f64.sqrt(), 0.0]),
    );
    near(is.angle.unwrap().angle, PI / 3.0);
}

#[test]
fn faces_measured() {
    let mesh = block();
    let surface = Surface::new(&mesh, None);
    let top = picked(&mesh, &surface, [9.0, 4.0, 5.0], 0.0);
    let bottom = picked(&mesh, &surface, [9.0, 4.0, 0.0], 0.0);
    let side = picked(&mesh, &surface, [20.0, 4.0, 2.0], 0.0);
    near(measure(&top, &bottom).plain.unwrap().length, 5.0);
    let is = measure(&top, &side);
    assert!(is.plain.is_none());
    near(is.angle.unwrap().angle, FRAC_PI_2);
    at(is.angle.unwrap().centre, [20.0, 5.0, 5.0]);
    // A rim over a face is as far as its centre is.
    let rim = Feature::Circle {
        centre: [50.0, 5.0, 8.0],
        normal: [0.0, 0.0, 1.0],
        radius: 2.0,
    };
    near(measure(&top, &rim).plain.unwrap().length, 3.0);
    // An edge leaning on a face at 30 degrees, and one straight out of it.
    let (sin, cos) = (PI / 6.0).sin_cos();
    let lean = edge([10.0, 5.0, 5.0], [10.0 + 4.0 * cos, 5.0, 5.0 + 4.0 * sin]);
    near(measure(&lean, &top).angle.unwrap().angle, PI / 6.0);
    let out = edge([1.0, 1.0, 9.0], [1.0, 1.0, 6.0]);
    let is = measure(&top, &out);
    near(is.angle.unwrap().angle, FRAC_PI_2);
    at(is.angle.unwrap().centre, [1.0, 1.0, 5.0]);
    near(is.plain.unwrap().length, 2.0f64.sqrt());
    // Along it: the distance to its plane.
    let along = edge([1.0, 1.0, 9.0], [90.0, 1.0, 9.0]);
    near(measure(&along, &top).plain.unwrap().length, 4.0);
}

#[test]
fn a_part_is_put_against_another() {
    let fixed = ([0.0, 0.0, 1.0], [10.0, 5.0, 5.0]);
    for normal in [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [0.6, 0.0, 0.8],
    ] {
        let moving = (normal, [40.0, 3.0, 2.0]);
        let to = mate::face_to_face(fixed, moving);
        at(to.apply(moving.1), fixed.1);
        let tip = std::array::from_fn(|k| moving.1[k] + normal[k]);
        at(to.apply(tip), [10.0, 5.0, 4.0]);
        near(to.determinant(), 1.0);
    }
    assert!(mate::parallel(fixed.0, [0.0, 0.0, 1.0], [0.0; 3]).is_none());
    let to = mate::parallel(fixed.0, [1.0, 0.0, 0.0], [3.0, 3.0, 3.0]).unwrap();
    at(to.apply([3.0; 3]), [3.0; 3]);
    at(to.apply([4.0, 3.0, 3.0]), [3.0, 3.0, 2.0]);
    let over = mate::flip(fixed);
    at(over.apply([10.0, 5.0, 7.0]), [10.0, 5.0, 3.0]);
    let round = mate::spin(fixed, FRAC_PI_2);
    at(round.apply([11.0, 5.0, 7.0]), [10.0, 6.0, 7.0]);
    let apart = mate::apart(fixed, [1.0, 1.0, 9.0], -1.0);
    at(apart.apply([1.0, 1.0, 9.0]), [1.0, 1.0, 4.0]);
}

#[test]
fn a_curved_patch_stops_at_a_sharp_edge() {
    let mesh = prism(&ring(90, 8.0), 3.0);
    let surface = Surface::new(&mesh, None);
    let wall = (0..mesh.triangles.len())
        .find(|t| {
            let [a, b, c] = mesh.triangle(*t);
            a[2] != b[2] || b[2] != c[2]
        })
        .unwrap() as u32;
    let count = |what| match surface.pick(wall, [0.0; 3], 0.0, what) {
        Some(Feature::Face(face)) => (face.kind, face.triangles.len(), face.normal),
        _ => panic!("a patch"),
    };
    // Four degrees a side: five to each side of the one picked, its own
    // two triangles among them.
    let (kind, some, normal) = count(Pick::CURVE);
    assert_eq!(kind, FaceKind::Curve);
    assert!((16..=22).contains(&some), "{some}");
    near(normal[2], 0.0);
    let (_, whole, _) = count(Pick::Curve {
        step: 8.0,
        spread: None,
    });
    assert_eq!(whole, 180);
    assert_eq!(count(Pick::Triangle).1, 1);
}

#[test]
fn a_mesh_that_does_not_hold_together_is_no_harm() {
    // One triangle, one with no area, and three on one edge.
    let mesh = Mesh {
        vertices: vec![
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
        ],
        triangles: vec![[0, 1, 2], [0, 1, 1], [1, 0, 3], [0, 1, 4], [2, 1, 0]],
    };
    let surface = Surface::new(&mesh, None);
    for triangle in 0..5 {
        for what in [Pick::Any, Pick::Triangle, Pick::CURVE] {
            let _ = surface.pick(triangle, [0.1, 0.1, 0.0], 5.0, what);
        }
    }
}

/// The corners of a rectangle `long` by `wide` round the origin, turned.
fn rectangle(long: f64, wide: f64, degrees: f64) -> Vec<[f64; 3]> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| (x * long / 2.0, y * wide / 2.0))
        .map(|(x, y)| [cos * x - sin * y, sin * x + cos * y, 0.0])
        .to_vec()
}

#[test]
fn an_outline_is_rolled_into_the_other() {
    let up = ([0.0, 0.0, 1.0], [0.0; 3]);
    // A smaller one into a larger one, and a larger one round a smaller:
    // the sides end exactly along one another, whichever way is nearer.
    for (small, by) in [(true, 33.37), (false, -71.93)] {
        let (fixed, moving) = if small {
            (
                rectangle(40.0, 20.0, 10.0),
                rectangle(38.0, 18.0, 10.0 - by),
            )
        } else {
            (rectangle(38.0, 18.0, 0.0), rectangle(40.0, 20.0, -by))
        };
        let roll = edge_measure::fit::roll_to_outline(up, &fixed, &moving).unwrap();
        let off = (roll.to_degrees() - by).rem_euclid(180.0);
        assert!(off.min(180.0 - off) < 1e-6, "{by}: {}", roll.to_degrees());
    }
    // Two points are no outline.
    let line = [[0.0; 3], [1.0, 0.0, 0.0]];
    assert_eq!(edge_measure::fit::roll_to_outline(up, &line, &line), None);
}

#[test]
fn a_body_is_rolled_out_of_the_other() {
    // An arm standing in the corner of an L that is not in the shared face:
    // it swings to where it is clear.
    let wall = edge_mesh::Mesh {
        vertices: vec![
            [5.0, -10.0, 1.0],
            [15.0, -10.0, 1.0],
            [15.0, 10.0, 1.0],
            [5.0, 10.0, 1.0],
            [5.0, -10.0, 9.0],
            [15.0, -10.0, 9.0],
            [15.0, 10.0, 9.0],
            [5.0, 10.0, 9.0],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    };
    let tree = edge_mesh::raycast::Tree::new(&wall);
    let arm: Vec<[f64; 3]> = (0..40)
        .map(|i| [f64::from(i) * 0.3, f64::from(i % 2), 5.0])
        .collect();
    let up = ([0.0, 0.0, 1.0], [0.0; 3]);
    let same = Transform::IDENTITY;
    let roll = edge_measure::fit::roll_out_of(up, &tree, &same, &arm).unwrap();
    assert!((60.0..=130.0).contains(&roll.to_degrees().abs()), "{roll}");
    // One that is clear already stays.
    let clear: Vec<[f64; 3]> = arm.iter().map(|p| [-p[0], p[1], p[2]]).collect();
    assert_eq!(
        edge_measure::fit::roll_out_of(up, &tree, &same, &clear),
        Some(0.0)
    );
}
