use std::sync::Arc;

use edge_mesh::boolean::check;
use edge_mesh::primitives::{cuboid, cylinder};
use edge_mesh::{Mesh, Transform};

use super::*;

fn plain() -> Transform {
    Transform::translation([0.0; 3])
}

fn cube(size: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(cuboid([0.0; 3], size))
}

/// The edge nearest to a place.
fn edge_at(seen: &Seen, place: [f64; 3]) -> u32 {
    (0..seen.mesh.triangles.len())
        .filter_map(|t| seen.nearest_edge(t, place, 30.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0
}

/// A triangle that faces a way, the nearest to a place.
fn face_at(seen: &Seen, way: [f64; 3], place: [f64; 3]) -> usize {
    (0..seen.mesh.triangles.len())
        .filter(|t| {
            let region = seen.region(*t, Grow::Flat { within: 1.0 }).unwrap();
            select::turn(region.normal, way) < 1.0
        })
        .min_by(|a, b| {
            let far = |t: usize| seen.nearest_edge(t, place, 30.0).unwrap().1;
            far(*a).total_cmp(&far(*b))
        })
        .unwrap()
}

fn whole(mesh: &Mesh) {
    assert!(
        check::defects(mesh).is_clean(),
        "{:?}",
        check::defects(mesh)
    );
    assert!(!check::self_intersects(mesh));
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

/// A block with a step in it: 20 long, 10 high behind and 4 in front.
fn step() -> Mesh {
    let (low, high) = (
        cube([20.0, 20.0, 4.0]),
        Mesh::from_triangle_soup(cuboid([0.0, 10.0, 0.0], [20.0, 20.0, 10.0])),
    );
    edge_mesh::boolean::union(&low, &high).unwrap()
}

#[test]
fn a_cube_has_twelve_edges_and_six_faces() {
    let mesh = cube([20.0; 3]);
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let edges: Vec<u32> = (0..seen.edges.len() as u32)
        .filter(|edge| seen.bend(*edge).unwrap() > 45.0)
        .collect();
    assert_eq!(edges.len(), 12);
    for edge in edges {
        // Three meet at each corner, so none runs on.
        let chain = seen.chain(edge, 30.0, 35.0).unwrap();
        assert_eq!((chain.edges.len(), chain.corners.len()), (1, 2));
        assert!(!chain.closed);
    }
    for t in 0..12 {
        let face = seen.region(t, Grow::Flat { within: 1.0 }).unwrap();
        assert_eq!(face.triangles.len(), 2);
        near(face.area, 400.0, 1e-9);
    }
    // The line across a face is no edge.
    let flat = (0..seen.edges.len() as u32).find(|edge| seen.bend(*edge) == Some(0.0));
    assert_eq!(seen.chain(flat.unwrap(), 30.0, 35.0), None);
    assert!(seen.region(99, Grow::Flat { within: 1.0 }).is_none());
    assert!(seen.nearest_edge(99, [0.0; 3], 30.0).is_none());
    // From the middle of a face its edges are found, not the line across.
    let face = seen.region(0, Grow::Flat { within: 1.0 }).unwrap();
    let (_, far) = seen.nearest_edge(0, face.middle, 30.0).unwrap();
    near(far, 10.0, 1e-9);
}

#[test]
fn a_rim_is_one_chain_and_a_side_one_curved_face() {
    let mesh = cylinder(10.0, 20.0);
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let top = mesh.bounds().unwrap().1[2];
    let rim = edge_at(&seen, [10.0, 0.1, f64::from(top)]);
    let chain = seen.chain(rim, 30.0, 35.0).unwrap();
    assert!(chain.closed);
    assert_eq!(chain.edges.len(), chain.corners.len());
    let around = chain.edges.len();
    assert!(around > 20, "{around}");
    let side = (0..mesh.triangles.len())
        .find(|t| seen.faces[*t].unwrap()[2].abs() < 0.1)
        .unwrap();
    let flat = seen.region(side, Grow::Flat { within: 0.5 }).unwrap();
    assert_eq!(flat.triangles.len(), 2);
    let step = 360.0 / around as f64 + 0.1;
    let some = Grow::Curved {
        step,
        total: 4.0 * step,
    };
    assert_eq!(seen.region(side, some).unwrap().triangles.len(), 18);
    let all = Grow::Curved { step, total: 180.0 };
    let all = seen.region(side, all).unwrap();
    assert_eq!(all.triangles.len(), 2 * around);
}

#[test]
fn a_face_is_pushed_as_far_as_it_is_told_in_the_scene() {
    let mesh = cube([20.0, 20.0, 10.0]);
    // Twice as high, mirrored and turned on its side in the scene.
    let placed = Transform {
        rows: [
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 4.0, 5.0],
        ],
    };
    assert!(placed.is_mirrored());
    let seen = Seen::new(Arc::new(mesh.clone()), &placed).unwrap();
    // The part's top looks along X there.
    let top = face_at(&seen, [1.0, 0.0, 0.0], [23.0, 14.0, 15.0]);
    let face = seen.region(top, Grow::Flat { within: 1.0 }).unwrap();
    near(face.area, 400.0, 1e-9);
    near(face.middle[0], 23.0, 1e-9);
    let made = push(&seen, &face, 5.0).unwrap();
    assert_eq!(made.triangles, mesh.triangles);
    near(made.signed_volume(), 400.0 * 12.5, 1e-3);
    let made = push(&seen, &face, -5.0).unwrap();
    near(made.signed_volume(), 400.0 * 7.5, 1e-3);
    // As far as its other side, and past it.
    assert_eq!(push(&seen, &face, -20.0).err(), Some(PushError::InsideOut));
    assert_eq!(push(&seen, &face, -24.0).err(), Some(PushError::InsideOut));
    assert_eq!(push(&seen, &face, -1000.0).err(), Some(PushError::TooFar));
    assert_eq!(push(&seen, &face, 0.0).err(), Some(PushError::Nothing));
    assert_eq!(push(&seen, &face, f64::NAN).err(), Some(PushError::Nothing));
    let all = Grow::Curved {
        step: 180.0,
        total: 180.0,
    };
    let all = seen.region(top, all).unwrap();
    assert_eq!(push(&seen, &all, 1.0).err(), Some(PushError::Whole));
}

#[test]
fn a_face_may_be_pushed_into_the_part_across_from_it() {
    // A slot 4 wide between two blocks 8 thick on a base.
    let slot = Mesh::from_triangle_soup(cuboid([8.0, -1.0, 5.0], [12.0, 21.0, 21.0]));
    let mesh = edge_mesh::boolean::difference(&cube([20.0; 3]), &slot).unwrap();
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let wall = face_at(&seen, [1.0, 0.0, 0.0], [8.0, 10.0, 12.0]);
    let face = seen.region(wall, Grow::Flat { within: 1.0 }).unwrap();
    near(face.middle[0], 8.0, 1e-6);
    whole(&push(&seen, &face, 3.0).unwrap());
    // What it has twice counts twice.
    let made = push(&seen, &face, 5.0).unwrap();
    assert!(check::self_intersects(&made));
    near(made.signed_volume(), 6800.0 + 5.0 * 300.0, 1e-2);
}

#[test]
fn an_edge_is_cut_as_wide_as_it_is_told() {
    let mesh = cube([20.0; 3]);
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let chain = seen.chain(edge_at(&seen, [10.0, 0.0, 20.0]), 30.0, 35.0);
    let chain = chain.unwrap();
    let how = Bevel {
        width: 2.0,
        segments: 1,
    };
    let made = bevel(&seen, &chain, &how).unwrap();
    whole(&made.mesh);
    assert_eq!(made.width, 2.0);
    near(made.mesh.signed_volume(), 8000.0 - 2.0 * 20.0, 1e-3);
    assert!(made.mesh.triangles.len() <= 20);
    // Round, in eight pieces: a polygon in the quarter circle.
    let round = Bevel { segments: 8, ..how };
    let made = bevel(&seen, &chain, &round).unwrap();
    whole(&made.mesh);
    let piece = std::f64::consts::FRAC_PI_2 / 8.0;
    let off = 4.0 - 8.0 * 0.5 * 4.0 * piece.sin();
    near(made.mesh.signed_volume(), 8000.0 - off * 20.0, 1e-3);
    // No wider than half the face.
    let wide = Bevel { width: 15.0, ..how };
    let made = bevel(&seen, &chain, &wide).unwrap();
    near(made.width, 10.0, 1e-6);
    near(made.mesh.signed_volume(), 8000.0 - 50.0 * 20.0, 1e-3);
    for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let how = Bevel { width, ..how };
        assert_eq!(bevel(&seen, &chain, &how).err(), Some(BevelError::Small));
    }
}

#[test]
fn a_width_is_that_of_the_scene() {
    let mesh = cube([10.0; 3]);
    // Mirrored, three times as long along X and lying another way.
    let placed = Transform {
        rows: [
            [0.0, 3.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [7.0, -3.0, 2.0],
        ],
    };
    assert!(placed.is_mirrored());
    let seen = Seen::new(Arc::new(mesh.clone()), &placed).unwrap();
    // An edge along the part's Y, between its top and its far side in X.
    let chain = seen.chain(edge_at(&seen, [12.0, 27.0, 12.0]), 30.0, 35.0);
    let how = Bevel {
        width: 2.0,
        segments: 1,
    };
    let made = bevel(&seen, &chain.unwrap(), &how).unwrap();
    whole(&made.mesh);
    near(made.mesh.signed_volume() * 3.0, 3000.0 - 2.0 * 10.0, 1e-3);
}

#[test]
fn a_rim_is_cut_all_round() {
    let mesh = cylinder(10.0, 20.0);
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let top = f64::from(mesh.bounds().unwrap().1[2]);
    let chain = seen.chain(edge_at(&seen, [10.0, 0.1, top]), 30.0, 35.0);
    let chain = chain.unwrap();
    let sides = chain.edges.len() as f64;
    let turn = std::f64::consts::PI / sides;
    // A polygon of that many sides about a circle's points.
    let flat = |inner: f64| sides * turn.tan() * inner * inner;
    let inner = 10.0 * turn.cos();
    for width in [0.5, 3.0] {
        let how = Bevel { width, segments: 1 };
        let made = bevel(&seen, &chain, &how).unwrap();
        whole(&made.mesh);
        assert_eq!(made.width, width);
        // The top `width` is a frustum now.
        let (a, b) = (flat(inner), flat(inner - width));
        let frustum = width / 3.0 * (a + b + (a * b).sqrt());
        let was = mesh.signed_volume();
        near(
            made.mesh.signed_volume(),
            was - (a * width - frustum),
            2e-3 * was / 100.0,
        );
    }
    let round = Bevel {
        width: 3.0,
        segments: 6,
    };
    let made = bevel(&seen, &chain, &round).unwrap();
    whole(&made.mesh);
    // Half the height is all there is for it.
    let wide = Bevel {
        width: 40.0,
        segments: 1,
    };
    let made = bevel(&seen, &chain, &wide).unwrap();
    whole(&made.mesh);
    assert!(made.width > 9.0 && made.width < 10.0, "{}", made.width);
}

#[test]
fn an_edge_that_ends_at_a_wall_is_cut_up_to_it() {
    let mesh = step();
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    // The low part's edge along Y runs from the front to the wall.
    let chain = seen.chain(edge_at(&seen, [0.0, 5.0, 4.0]), 30.0, 35.0);
    let how = Bevel {
        width: 1.0,
        segments: 1,
    };
    let made = bevel(&seen, &chain.unwrap(), &how).unwrap();
    whole(&made.mesh);
    let was = mesh.signed_volume();
    near(was, 20.0 * 20.0 * 4.0 + 20.0 * 10.0 * 6.0, 1e-3);
    near(made.mesh.signed_volume(), was - 0.5 * 10.0, 2e-3);
}

#[test]
fn an_inside_corner_is_filled() {
    let mesh = step();
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let chain = seen.chain(edge_at(&seen, [10.0, 10.0, 4.0]), 30.0, 35.0);
    let chain = chain.unwrap();
    let was = mesh.signed_volume();
    for (segments, area) in [(1, 0.5), (12, 1.0 - std::f64::consts::FRAC_PI_4)] {
        let how = Bevel {
            width: 1.0,
            segments,
        };
        let made = bevel(&seen, &chain, &how).unwrap();
        whole(&made.mesh);
        near(made.mesh.signed_volume(), was + area * 20.0, 0.06);
        let [low, high] = [made.mesh.bounds().unwrap(), mesh.bounds().unwrap()];
        assert_eq!(low, high);
    }
}

#[test]
fn what_cannot_be_cut_is_said() {
    let mut mesh = cube([20.0; 3]);
    let how = Bevel {
        width: 1.0,
        segments: 1,
    };
    let flat = |seen: &Seen| {
        (0..seen.edges.len() as u32)
            .find(|edge| seen.bend(*edge) == Some(0.0))
            .unwrap()
    };
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let edge = flat(&seen);
    let chain = Chain {
        edges: vec![edge],
        corners: seen.edges[edge as usize].ends.to_vec(),
        closed: false,
    };
    assert_eq!(bevel(&seen, &chain, &how).err(), Some(BevelError::Flat));
    let none = Chain {
        edges: vec![4000],
        corners: vec![0, 1],
        closed: false,
    };
    assert_eq!(bevel(&seen, &none, &how).err(), Some(BevelError::Edges));
    // Open at an edge.
    mesh.triangles.pop();
    let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
    let open = (0..seen.edges.len() as u32)
        .find(|edge| seen.bend(*edge) == Some(180.0))
        .unwrap();
    let chain = seen.chain(open, 30.0, 35.0).unwrap();
    assert_eq!(bevel(&seen, &chain, &how).err(), Some(BevelError::Edges));
    // Flattened to nothing.
    assert!(Seen::new(Arc::new(mesh.clone()), &Transform::scaling(0.0)).is_none());
}

#[test]
fn edges_that_meet_are_cut_one_after_another() {
    let mut mesh = cube([20.0; 3]);
    let how = Bevel {
        width: 2.0,
        segments: 1,
    };
    // The three at one corner, then the three that end at the last cut.
    for (at, faces) in [
        ([10.0, 0.0, 20.0], 7),
        ([0.0, 10.0, 20.0], 8),
        ([0.0, 0.0, 10.0], 9),
        ([10.0, 20.0, 20.0], 10),
        ([20.0, 10.0, 20.0], 11),
        ([10.0, 0.0, 0.0], 12),
    ] {
        let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
        let chain = seen.chain(edge_at(&seen, at), 30.0, 35.0).unwrap();
        let made = bevel(&seen, &chain, &how).unwrap();
        assert_eq!(made.width, 2.0);
        assert!(made.mesh.signed_volume() < mesh.signed_volume());
        mesh = made.mesh;
        whole(&mesh);
        // Each cut is one flat face more.
        let seen = Seen::new(Arc::new(mesh.clone()), &plain()).unwrap();
        let mut found: Vec<Vec<u32>> = (0..mesh.triangles.len())
            .filter_map(|t| seen.region(t, Grow::Flat { within: 0.5 }))
            .map(|face| face.triangles)
            .collect();
        found.sort();
        found.dedup();
        assert_eq!(found.len(), faces, "{at:?}");
    }
}
