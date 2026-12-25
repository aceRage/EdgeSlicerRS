//! The reference's own tests (tests/libslic3r/test_spread_paint.cpp), with
//! its shapes, figures and allowances.

use super::*;
use crate::{Mesh, primitives};

const PAINT: u8 = 3;

/// A square plane at z = 0 of `n` by `n` cells, two triangles each.
fn plane(size: f32, n: u32) -> Mesh {
    let at = |i: u32| size * i as f32 / n as f32;
    let corner = |i: u32, j: u32| j * (n + 1) + i;
    Mesh {
        vertices: (0..=n)
            .flat_map(|j| (0..=n).map(move |i| [at(i), at(j), 0.0]))
            .collect(),
        triangles: (0..n)
            .flat_map(|j| (0..n).map(move |i| (i, j)))
            .flat_map(|(i, j)| {
                let (a, b) = (corner(i, j), corner(i + 1, j));
                let (c, d) = (corner(i + 1, j + 1), corner(i, j + 1));
                [[a, b, c], [a, c, d]]
            })
            .collect(),
    }
}

/// A U-shaped channel along y: walls 2 mm thick, a slot 2 mm wide and
/// 10 mm deep between x 2 and 4.
fn channel() -> Mesh {
    let outline: [[f32; 2]; 8] = [
        [0.0, 0.0],
        [6.0, 0.0],
        [6.0, 12.0],
        [4.0, 12.0],
        [4.0, 2.0],
        [2.0, 2.0],
        [2.0, 12.0],
        [0.0, 12.0],
    ];
    let vertices: Vec<V3> = [0.0, 40.0]
        .into_iter()
        .flat_map(|y| outline.map(|[x, z]| [x, y, z]))
        .collect();
    let mut triangles = Vec::new();
    let mut facing = |t: [u32; 3], out: V3| {
        let [a, b, c] = t.map(|at| vertices[at as usize]);
        let turned = dot(cross(sub(b, a), sub(c, a)), out) < 0.0;
        triangles.push(if turned { [t[0], t[2], t[1]] } else { t });
    };
    for i in 0..8_u32 {
        let j = (i + 1) % 8;
        let [p, q] = [outline[i as usize], outline[j as usize]];
        let out = [q[1] - p[1], 0.0, p[0] - q[0]];
        facing([i, j, 8 + j], out);
        facing([i, 8 + j, 8 + i], out);
    }
    for t in [
        [0, 1, 4],
        [0, 4, 5],
        [1, 2, 3],
        [1, 3, 4],
        [0, 5, 6],
        [0, 6, 7],
    ] {
        facing(t, [0.0, -1.0, 0.0]);
        facing(t.map(|at| at + 8), [0.0, 1.0, 0.0]);
    }
    Mesh {
        vertices,
        triangles,
    }
}

fn selector(mesh: &Mesh) -> Selector {
    Selector::new(mesh, Topology::of(mesh))
}

fn area([a, b, c]: [V3; 3]) -> f64 {
    f64::from(length(cross(sub(b, a), sub(c, a)))) / 2.0
}

fn pieces(of: &Selector, state: u8) -> Vec<[V3; 3]> {
    let mut all = Vec::new();
    for at in 0..of.triangle_count() {
        of.leaves(at, &mut all);
    }
    (all.into_iter())
        .filter(|(_, held, _)| *held == state)
        .map(|(corners, ..)| corners)
        .collect()
}

fn painted(of: &Selector, state: u8) -> f64 {
    pieces(of, state).into_iter().map(area).sum()
}

fn normal(mesh: &Mesh, at: usize) -> V3 {
    let [a, b, c] = mesh.triangle(at);
    normalize(cross(sub(b, a), sub(c, a)))
}

fn middle(mesh: &Mesh, at: usize) -> V3 {
    let [a, b, c] = mesh.triangle(at);
    scale(add(a, add(b, c)), 1.0 / 3.0)
}

fn on([a, b, c]: [V3; 3], p: V3) -> bool {
    let n = normalize(cross(sub(b, a), sub(c, a)));
    dot(n, sub(p, a)).abs() < 1e-4 && holds([a, b, c], p)
}

fn params(mesh: &Mesh, hit: V3) -> Params {
    Params {
        hit,
        facet: (0..mesh.triangles.len())
            .find(|&at| on(mesh.triangle(at), hit))
            .expect("a point of the mesh"),
        world: Affine::IDENTITY,
        clip: None,
        state: PAINT,
        angle_deg: 30.0,
        from_seed: false,
        highlight_deg: 0.0,
        keep: false,
        edge_limit: 0.05,
    }
}

fn close(value: f64, to: f64) {
    assert!((value - to).abs() <= 1e-4 * to, "{value}, not {to}");
}

fn spread(mesh: &Mesh, with: Params, radius: f32) -> Selector {
    let mut on = selector(mesh);
    Spread::new(&on, with).grow(&mut on, radius);
    on
}

#[test]
fn on_a_plane_the_paint_is_a_disc_whatever_the_triangles() {
    let (radius, seed) = (10.0_f32, [50.0, 50.0, 0.0]);
    let disc = std::f64::consts::PI * 100.0;
    for n in [1, 100] {
        let mesh = plane(100.0, n);
        let on_it = spread(&mesh, params(&mesh, seed), radius);
        let all = pieces(&on_it, PAINT);
        let size = painted(&on_it, PAINT);
        assert!((size - disc).abs() / disc < 0.03, "{n}: {size}");
        let farthest = (all.iter().flatten())
            .map(|&at| length(sub(at, seed)))
            .fold(0.0, f32::max);
        assert!(farthest <= radius + 0.05, "{n}: {farthest}");
        for k in 0..24_u8 {
            let turn = std::f32::consts::TAU * f32::from(k) / 24.0;
            let way = |r: f32| add(seed, [r * turn.cos(), r * turn.sin(), 0.0]);
            let has = |p: V3| all.iter().any(|&piece| on(piece, p));
            assert!(has(way(radius - 0.3)), "{n}: {k} inside");
            assert!(!has(way(radius + 0.3)), "{n}: {k} outside");
        }
    }
}

#[test]
fn against_the_seed_it_stays_on_faces_that_turn_little() {
    // A cube's top, and a tenth of a circle's sides.
    let cube = Mesh::from_triangle_soup(primitives::cuboid([0.0; 3], [20.0; 3]));
    let mut with = params(&cube, [7.0, 9.0, 20.0]);
    with.from_seed = true;
    close(painted(&spread(&cube, with, 1000.0), PAINT), 400.0);

    let round = tube(36, 10.0, 20.0);
    let mut with = params(&round, middle(&round, 0));
    with.angle_deg = 15.0;
    // From each to the next, all the way round.
    let sides = |least: f32| -> f64 {
        (0..round.triangles.len())
            .filter(|&at| normal(&round, at)[2].abs() < 1e-3)
            .filter(|&at| dot(normal(&round, at), normal(&round, 0)) >= least)
            .map(|at| area(round.triangle(at)))
            .sum()
    };
    close(
        painted(&spread(&round, with, f32::INFINITY), PAINT),
        sides(-2.0),
    );
    with.from_seed = true;
    let within = sides(15.0_f32.to_radians().cos() - 1e-4);
    assert!(within < sides(-2.0) / 10.0);
    close(painted(&spread(&round, with, f32::INFINITY), PAINT), within);
}

/// A cylinder of `n` sides, its sides first.
fn tube(n: u32, radius: f32, height: f32) -> Mesh {
    let mut vertices = vec![[0.0, 0.0, 0.0], [0.0, 0.0, height]];
    let mut sides = Vec::new();
    let mut ends = Vec::new();
    for k in 0..n {
        let turn = std::f32::consts::TAU * k as f32 / n as f32;
        for z in [0.0, height] {
            vertices.push([radius * turn.cos(), radius * turn.sin(), z]);
        }
        let [a, b] = [2 + 2 * k, 2 + 2 * ((k + 1) % n)];
        sides.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
        ends.extend([[0, b, a], [1, a + 1, b + 1]]);
    }
    sides.extend(ends);
    Mesh {
        vertices,
        triangles: sides,
    }
}

#[test]
fn it_goes_round_a_slot_and_not_through_a_wall() {
    let mesh = channel();
    // The left wall's inner face, 1 mm under its rim.
    let mut with = params(&mesh, [2.0, 20.0, 11.0]);
    assert!(normal(&mesh, with.facet)[0] > 0.999);
    with.angle_deg = 90.0;
    with.edge_limit = 0.1;
    let on_it = spread(&mesh, with, 5.0);
    assert!(painted(&on_it, PAINT) > 10.0);
    // 2 mm away through the air, 20 over the surface.
    let across = |of: &Selector| {
        (pieces(of, PAINT).iter()).any(|piece| piece.iter().all(|at| (at[0] - 4.0).abs() < 1e-4))
    };
    assert!(!across(&on_it));
    assert!(across(&spread(&mesh, with, 30.0)));

    let sheet = Mesh::from_triangle_soup(primitives::cuboid([0.0; 3], [30.0, 30.0, 0.8]));
    let on_it = spread(&sheet, params(&sheet, [13.0, 17.0, 0.8]), 100.0);
    close(painted(&on_it, PAINT), 900.0);
    assert!((pieces(&on_it, PAINT).iter().flatten()).all(|at| (at[2] - 0.8).abs() < 1e-5));
}

#[test]
fn growing_in_steps_paints_what_one_step_does() {
    let round = tube(48, 6.0, 30.0);
    let side = middle(&round, 0);
    for (mesh, seed) in [
        (plane(100.0, 1), [40.0, 55.0, 0.0]),
        (plane(100.0, 50), [40.3, 55.7, 0.0]),
        (round, side),
    ] {
        let mut with = params(&mesh, seed);
        with.angle_deg = 40.0;
        with.edge_limit = 0.1;
        let mut steps = selector(&mesh);
        let mut held = Spread::new(&steps, with);
        let mut before = 0.0;
        for radius in [3.0, 7.0, 10.0] {
            held.grow(&mut steps, radius);
            let now = painted(&steps, PAINT);
            assert!(now > before);
            before = now;
        }
        assert_eq!(steps.serialize(), spread(&mesh, with, 10.0).serialize());
    }
}

#[test]
fn other_paint_is_kept_and_stops_it_where_that_is_asked() {
    // Cells of 2 mm, those between x 60 and 62 painted.
    let mesh = plane(100.0, 50);
    let striped = || {
        let mut on = selector(&mesh);
        for j in 0..50 {
            let first = 2 * (j * 50 + 30);
            on.set_facet(first, 2);
            on.set_facet(first + 1, 2);
        }
        on
    };
    let mut with = params(&mesh, [30.0, 50.0, 0.0]);
    with.keep = true;
    let mut on = striped();
    let mut held = Spread::new(&on, with);
    held.grow(&mut on, f32::INFINITY);
    assert!(held.done());
    close(painted(&on, 2), 200.0);
    close(painted(&on, PAINT), 6000.0);
    close(painted(&on, 0), 3800.0);

    // A dot of a brush within one triangle stays, and does not stop it.
    let dot = [20.5, 50.5, 0.0];
    let mut on = selector(&mesh);
    let brush = super::super::Cursor::new(
        super::super::Shape::Circle,
        dot,
        dot,
        [20.5, 50.5, 100.0],
        0.3,
        Affine::IDENTITY,
        None,
    );
    let under = params(&mesh, dot).facet;
    on.select_patch(under, brush, 2, &Affine::IDENTITY, true, 0.0, false);
    let size = painted(&on, 2);
    assert!(size > 0.1);
    Spread::new(&on, with).grow(&mut on, f32::INFINITY);
    close(painted(&on, 2), size);
    close(painted(&on, PAINT), 10_000.0 - size);

    // Not asked for: all of it is painted over.
    with.keep = false;
    let mut on = striped();
    Spread::new(&on, with).grow(&mut on, f32::INFINITY);
    assert!(!on.has_state(2));
    close(painted(&on, PAINT), 10_000.0);

    // Erased, asked to keep or not.
    with.keep = true;
    with.state = 0;
    Spread::new(&on, with).grow(&mut on, 10.0);
    let disc = std::f64::consts::PI * 100.0;
    let gone = 10_000.0 - painted(&on, PAINT);
    assert!((gone - disc).abs() / disc < 0.03, "{gone}");
    Spread::new(&on, with).grow(&mut on, f32::INFINITY);
    assert!(!on.is_painted());
}

#[test]
fn at_its_end_it_is_what_smart_fill_marks() {
    let flat = plane(100.0, 50);
    let round = tube(40, 10.0, 5.0);
    let clip = Clip {
        normal: [1.0, 0.0, 0.0],
        offset: 70.0,
    };
    let under = (0..round.triangles.len())
        .find(|&at| normal(&round, at)[2] < -0.9)
        .unwrap();
    for (mesh, facet, angle, highlight, clip) in [
        (&flat, 777, 30.0, 0.0, Some(clip)),
        (&round, under, 30.0, 45.0, None),
        (&round, 7, 20.0, 0.0, None),
    ] {
        let hit = middle(mesh, facet);
        let world = Affine::IDENTITY;
        let mut smart = selector(mesh);
        smart.seed_fill(hit, facet, &world, clip, angle, highlight, true);
        smart.apply_fill(PAINT);
        let mut with = params(mesh, hit);
        (with.facet, with.angle_deg, with.highlight_deg, with.clip) =
            (facet, angle, highlight, clip);
        let on_it = spread(mesh, with, f32::INFINITY);
        assert!(painted(&on_it, PAINT) > 0.0);
        assert_eq!(on_it.serialize(), smart.serialize());
    }
}

#[test]
fn a_spread_with_nowhere_to_go_is_done() {
    let mesh = Mesh::from_triangle_soup(primitives::cuboid([0.0; 3], [20.0; 3]));
    let mut on = selector(&mesh);
    let mut held = Spread::new(&on, params(&mesh, [5.0, 6.0, 20.0]));
    held.grow(&mut on, 3.0);
    assert!(!held.done());
    held.grow(&mut on, f32::INFINITY);
    assert!(held.done());
    assert!(held.reached() > 10.0);
    let kept = on.serialize();
    held.grow(&mut on, 1e9);
    assert_eq!(on.serialize(), kept);
    close(painted(&on, PAINT), 400.0);
}

/// A mesh scaled in the world: the distance is the world's.
#[test]
fn the_distance_is_measured_in_the_world() {
    let mesh = plane(100.0, 1);
    for (across, size) in [(2.0, 25.0), (0.5, 100.0)] {
        let mut with = params(&mesh, [50.0, 50.0, 0.0]);
        with.world.m[0][0] = 2.0;
        with.world.m[1][1] = across;
        with.world.m[2][2] = 2.0;
        let disc = std::f64::consts::PI * size;
        let made = painted(&spread(&mesh, with, 10.0), PAINT);
        assert!((made - disc).abs() / disc < 0.03, "{across}: {made}");
    }
}
