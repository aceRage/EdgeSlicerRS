use std::sync::Arc;

use edge_measure::vec3::{Vec3, distance};
use edge_mesh::boolean::check;
use edge_mesh::primitives::{cuboid, sphere};
use edge_mesh::selector::code;
use edge_mesh::{Mesh, Transform};

use super::*;

const TOOLS: [Tool; 11] = [
    Tool::Grab,
    Tool::Inflate,
    Tool::Deflate,
    Tool::Smooth,
    Tool::Flatten,
    Tool::Crease,
    Tool::Pinch,
    Tool::Nudge,
    Tool::SnakeHook,
    Tool::ClayStrips,
    Tool::Mask,
];

fn plain() -> Transform {
    Transform::translation([0.0; 3])
}

/// A block of 20 by 20 by 10 with edges of about 0.6 mm.
fn block() -> Mesh {
    let mut mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
    for _ in 0..5 {
        mesh = subdivided(&mesh).unwrap();
    }
    mesh
}

fn sculpt(mesh: Mesh, placed: &Transform) -> Sculpt {
    Sculpt::new(Arc::new(mesh), placed).unwrap()
}

fn how(tool: Tool) -> Settings {
    Settings {
        tool,
        radius: 4.0,
        strength: 0.5,
        soft: true,
        keep: false,
        clay: 0.12,
    }
}

/// Straight down.
fn over(x: f64, y: f64) -> Ray {
    Ray {
        from: [x, y, 100.0],
        way: [0.0, 0.0, -1.0],
    }
}

/// From the front, for a camera that looks along y.
fn front(x: f64, z: f64) -> Ray {
    Ray {
        from: [x, -100.0, z],
        way: [0.0, 1.0, 0.0],
    }
}

/// Pressed over a place on the top, and drawn on `times` over it.
fn dab(part: &mut Sculpt, how: Settings, at: [f64; 2], times: usize, turned: bool) {
    let ray = over(at[0], at[1]);
    let (mut stroke, _) = Stroke::press(part, how, ray, [0.0, 0.0, -1.0], turned).unwrap();
    for _ in 1..times {
        stroke.draw(part, ray, turned);
    }
    part.keep();
}

/// How high the part is over a place.
fn high(part: &Sculpt, x: f64, y: f64) -> f64 {
    part.sight(over(x, y)).unwrap()[2]
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

#[test]
fn a_brush_weakens_to_its_rim() {
    assert_eq!(falloff(0.0, 2.0), 1.0);
    assert_eq!(falloff(2.0, 2.0), 0.0);
    assert_eq!(falloff(3.0, 2.0), 0.0);
    assert_eq!(falloff(0.0, 0.0), 0.0);
    near(falloff(1.0, 2.0), 0.5625, 1e-12);
}

/// Whatever the brush, the triangles are the same ones, the part stays
/// closed, and nothing moves that is not said to have.
#[test]
fn a_stroke_moves_only_what_it_says() {
    for tool in TOOLS {
        let mesh = block();
        let mut part = sculpt(mesh.clone(), &plain());
        let mut said = vec![false; mesh.triangles.len()];
        // From the front, by the upper edge, drawn up and aside.
        let (mut stroke, first) = Stroke::press(
            &mut part,
            how(tool),
            front(10.0, 9.0),
            [0.0, 1.0, 0.0],
            false,
        )
        .unwrap();
        let mut all = first;
        for k in 1..10 {
            let on = 0.3 * f64::from(k);
            all.extend(stroke.draw(&mut part, front(10.0 + on, 9.0 + on), false));
        }
        all.iter().for_each(|t| said[*t as usize] = true);
        assert!(all.len() > 20, "{tool:?} did nothing");
        for (t, corners) in mesh.triangles.iter().enumerate() {
            let was = corners.map(|c| mesh.vertices[c as usize]);
            assert!(said[t] || part.corners(t) == was, "{tool:?}");
        }
        assert_eq!(part.keep(), tool != Tool::Mask, "{tool:?}");
        assert_eq!(part.mesh().triangles, mesh.triangles);
        assert!(check::is_closed(part.mesh()));
        assert_eq!(part.masked(), tool == Tool::Mask);
        // Far from the brush nothing moved, to the last bit.
        for (was, is) in mesh.vertices.iter().zip(&part.mesh().vertices) {
            if distance(was.map(f64::from), [11.5, 0.0, 10.0]) > 8.0 {
                assert_eq!(was, is, "{tool:?}");
            }
        }
    }
}

/// What is taken hold of goes along by "Strength" of the whole drag, and
/// back to where it was.
#[test]
fn grab_holds_on() {
    let mut part = sculpt(block(), &plain());
    let was = part.mesh().clone();
    let (mut stroke, first) = Stroke::press(
        &mut part,
        how(Tool::Grab),
        front(10.0, 5.0),
        [0.0, 1.0, 0.0],
        false,
    )
    .unwrap();
    assert!(first.is_empty());
    let top = |part: &Sculpt| {
        let corner = (was.vertices.iter()).position(|v| *v == [10.0, 0.0, 5.0]);
        part.at[corner.unwrap()]
    };
    for k in 1..=20 {
        stroke.draw(&mut part, front(10.0, 5.0 + 0.5 * f64::from(k)), false);
    }
    near(top(&part)[2], 10.0, 1e-9);
    stroke.draw(&mut part, front(10.0, 5.0), false);
    near(top(&part)[2], 5.0, 1e-9);
}

#[test]
fn snake_hook_draws_out_a_horn() {
    let mut part = sculpt(block(), &plain());
    let mut settings = how(Tool::SnakeHook);
    settings.strength = 1.0;
    let (mut stroke, _) = Stroke::press(
        &mut part,
        settings,
        Ray {
            from: [10.0, -100.0, 109.9],
            way: [0.0, 1.0, -0.999],
        },
        [0.0, 1.0, 0.0],
        false,
    )
    .unwrap();
    let at = stroke.at();
    for k in 1..=20 {
        stroke.draw(&mut part, front(at[0], at[2] + 0.5 * f64::from(k)), false);
    }
    let highest = part.at.iter().map(|v| v[2]).fold(0.0, f64::max);
    assert!(highest > 15.0, "{highest}");
}

/// The side on the bed holds, also under a brush at the lowest edge, and is
/// found as the part is turned.
#[test]
fn what_is_on_the_bed_stays() {
    let upside = Transform {
        rows: [
            [1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 20.0, 10.0],
        ],
    };
    for placed in [plain(), upside] {
        let mesh = block();
        let mut part = sculpt(mesh.clone(), &placed);
        assert!(part.on_bed());
        let (mut stroke, _) = Stroke::press(
            &mut part,
            how(Tool::Grab),
            front(10.0, 1.0),
            [0.0, 1.0, 0.0],
            false,
        )
        .unwrap();
        stroke.draw(&mut part, front(10.0, -2.0), false);
        assert!(part.keep());
        for (was, is) in mesh.vertices.iter().zip(&part.mesh().vertices) {
            if placed.apply(was.map(f64::from))[2] == 0.0 {
                assert_eq!(was, is);
            }
        }
        // Let go, it moves.
        part.protect(false, None);
        let (mut stroke, _) = Stroke::press(
            &mut part,
            how(Tool::Grab),
            front(10.0, 1.0),
            [0.0, 1.0, 0.0],
            false,
        )
        .unwrap();
        stroke.draw(&mut part, front(10.0, -2.0), false);
        let lowest = part.at.iter().map(|v| v[2]).fold(0.0, f64::min);
        assert!(lowest < -0.5, "{lowest}");
    }
    assert!(!sculpt(sphere(10.0), &plain()).on_bed());
}

#[test]
fn sharp_edges_hold_when_told_to() {
    let mesh = block();
    let mut part = sculpt(mesh.clone(), &plain());
    part.protect(true, Some(60.0));
    dab(&mut part, how(Tool::Inflate), [10.0, 1.0], 10, false);
    let mut faces = 0;
    for (was, is) in mesh.vertices.iter().zip(&part.mesh().vertices) {
        if was[2] == 10.0 && was[1] == 0.0 {
            assert_eq!(was, is);
        } else if was != is {
            faces += 1;
        }
    }
    assert!(faces > 20);
    // Nothing on a block turns by more than 90°.
    part.protect(true, Some(100.0));
    assert!(part.masks.sharp.is_empty());
}

#[test]
fn inflate_goes_out_and_deflate_in_mirrored_or_not() {
    let mirrored = Transform {
        rows: [
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [20.0, 0.0, 0.0],
        ],
    };
    for placed in [plain(), mirrored] {
        for (tool, turned, out) in [
            (Tool::Inflate, false, true),
            (Tool::Inflate, true, false),
            (Tool::Deflate, false, false),
            (Tool::Deflate, true, true),
        ] {
            let mut part = sculpt(block(), &placed);
            dab(&mut part, how(tool), [10.0, 10.0], 5, turned);
            let by = high(&part, 10.0, 10.0) - 10.0;
            // Five touches of 6 % of 4 mm at half the strength.
            near(by, if out { 0.6 } else { -0.6 }, 0.01);
        }
    }
}

/// "Clay Strips" builds a plateau and stops; turned about it carves one.
#[test]
fn clay_comes_to_an_end() {
    for (turned, end) in [(false, 10.48), (true, 9.52)] {
        let mut part = sculpt(block(), &plain());
        dab(&mut part, how(Tool::ClayStrips), [10.0, 10.0], 100, turned);
        near(high(&part, 10.0, 10.0), end, 1e-3);
        near(high(&part, 12.5, 10.0), end, 0.02);
        near(high(&part, 14.5, 10.0), 10.0, 1e-6);
    }
}

#[test]
fn flatten_levels_and_fill_only_lifts() {
    // A bump and a dent beside each other.
    let mut rough = sculpt(block(), &plain());
    let mut small = how(Tool::Inflate);
    small.radius = 2.0;
    dab(&mut rough, small, [8.5, 10.0], 10, false);
    dab(&mut rough, small, [11.5, 10.0], 10, true);
    let rough = rough.mesh().clone();
    let spread = |part: &Sculpt| high(part, 8.5, 10.0) - high(part, 11.5, 10.0);

    let mut part = Sculpt::new(rough.clone(), &plain()).unwrap();
    let was = (spread(&part), high(&part, 8.5, 10.0));
    assert!(was.0 > 1.0);
    dab(&mut part, how(Tool::Flatten), [10.0, 10.0], 30, false);
    // To the plane as the surface lies in the mean, which leans a little.
    let after = spread(&part);
    assert!(after < 0.25 * was.0, "{} {after}", was.0);
    let middle = high(&part, 10.0, 10.0);
    near(high(&part, 8.5, 10.0) - middle, 0.5 * after, 0.01);

    let mut part = Sculpt::new(rough, &plain()).unwrap();
    dab(&mut part, how(Tool::Flatten), [10.0, 10.0], 30, true);
    near(high(&part, 8.5, 10.0), was.1, 1e-6);
    assert!(high(&part, 11.5, 10.0) > 9.9);
}

#[test]
fn crease_cuts_and_pinch_draws_together() {
    let mut part = sculpt(block(), &plain());
    dab(&mut part, how(Tool::Crease), [10.0, 10.0], 1, false);
    near(high(&part, 10.0, 10.0), 9.5, 0.01);
    let mut part = sculpt(block(), &plain());
    dab(&mut part, how(Tool::Crease), [10.0, 10.0], 1, true);
    near(high(&part, 10.0, 10.0), 10.5, 0.01);

    let close = |part: &Sculpt| {
        let near = |v: &&Vec3| v[2] > 9.9 && distance(**v, [10.0, 10.0, 10.0]) < 1.5;
        part.at.iter().filter(near).count()
    };
    let was = close(&sculpt(block(), &plain()));
    for (turned, more) in [(false, true), (true, false)] {
        let mut part = sculpt(block(), &plain());
        dab(&mut part, how(Tool::Pinch), [10.0, 10.0], 1, turned);
        assert_eq!(close(&part) > was, more, "{was} {}", close(&part));
        // The surface stays level.
        near(high(&part, 10.0, 10.0), 10.0, 1e-6);
    }
}

#[test]
fn nudge_stays_in_the_surface() {
    let mut part = sculpt(block(), &plain());
    // The camera from above and before: the drag has a part upwards.
    let look = |x: f64| Ray {
        from: [x, -90.0, 110.0],
        way: [0.0, 1.0, -1.0],
    };
    let forward = [0.3, 1.0, -1.0];
    let (mut stroke, _) =
        Stroke::press(&mut part, how(Tool::Nudge), look(9.0), forward, false).unwrap();
    for k in 1..=4 {
        stroke.draw(&mut part, look(9.0 + 0.5 * f64::from(k)), false);
    }
    assert!(part.keep());
    let level = |v: &[f32; 3]| v[2] <= 10.0 + 1e-4;
    assert!(part.mesh().vertices.iter().all(level));
}

/// Smoothing takes a bump down; with the volume kept, less of it.
#[test]
fn smooth_evens_out() {
    let mut rough = sculpt(sphere(10.0), &plain());
    let ray = over(1.0, 0.0);
    let mut small = how(Tool::Inflate);
    small.radius = 3.0;
    let (mut stroke, _) = Stroke::press(&mut rough, small, ray, [0.0, 0.0, -1.0], false).unwrap();
    for _ in 0..10 {
        stroke.draw(&mut rough, ray, false);
    }
    rough.keep();
    let rough = rough.mesh().clone();
    let after = |keep: bool| {
        let mut part = Sculpt::new(rough.clone(), &plain()).unwrap();
        let settings = Settings {
            keep,
            ..how(Tool::Smooth)
        };
        dab(&mut part, settings, [1.0, 0.0], 10, false);
        part.mesh().signed_volume()
    };
    let (was, plain, kept) = (rough.signed_volume(), after(false), after(true));
    assert!(plain < was);
    assert!(
        (kept - was).abs() < 0.5 * (plain - was).abs(),
        "{was} {plain} {kept}"
    );
}

#[test]
fn a_mask_holds_and_comes_off() {
    let mut part = sculpt(block(), &plain());
    let full = Settings {
        strength: 1.0,
        soft: false,
        ..how(Tool::Mask)
    };
    dab(&mut part, full, [10.0, 10.0], 1, false);
    assert!(part.masked());
    dab(&mut part, how(Tool::Inflate), [10.0, 10.0], 5, false);
    near(high(&part, 10.0, 10.0), 10.0, 1e-9);
    // It stays with the part, also if a brush is put to it elsewhere and
    // that is undone.
    let was = part.mesh().clone();
    dab(&mut part, how(Tool::Inflate), [3.0, 3.0], 5, false);
    let mut back = Sculpt::new(was, &plain()).unwrap();
    back.follow(&part);
    assert!(back.masked());
    assert!(!sculpt(sphere(5.0), &plain()).masked());
    // Rubbed out, the part moves again.
    dab(&mut back, full, [10.0, 10.0], 1, true);
    assert!(!back.masked());
    dab(&mut back, how(Tool::Inflate), [10.0, 10.0], 5, false);
    assert!(high(&back, 10.0, 10.0) > 10.5);
    dab(&mut back, full, [10.0, 10.0], 1, false);
    back.clear_mask();
    assert!(!back.masked());
}

/// On a part scaled unevenly the brush is round where it is seen.
#[test]
fn a_brush_is_round_in_the_scene() {
    let long = Transform {
        rows: [
            [3.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0],
        ],
    };
    let mesh = block();
    let mut part = sculpt(mesh.clone(), &long);
    dab(&mut part, how(Tool::Inflate), [30.0, 10.0], 1, false);
    let mut reach = [0f64; 2];
    for (was, is) in mesh.vertices.iter().zip(&part.mesh().vertices) {
        if was != is {
            let at = long.apply(was.map(f64::from));
            assert!(distance(at, [30.0, 10.0, 10.0]) < 4.0);
            reach[0] = reach[0].max((at[0] - 30.0).abs());
            reach[1] = reach[1].max((at[1] - 10.0).abs());
        }
    }
    assert!(reach[0] > 2.0 && reach[1] > 3.0, "{reach:?}");
}

#[test]
fn subdividing_leaves_the_shape() {
    let mesh = sphere(10.0);
    let fine = subdivided(&mesh).unwrap();
    assert_eq!(fine.triangles.len(), 4 * mesh.triangles.len());
    assert!(check::is_closed(&fine));
    near(fine.signed_volume(), mesh.signed_volume(), 0.01);
    // As a painted triangle is cut in four.
    for t in 0..mesh.triangles.len() {
        let fours = code::split_corners(mesh.triangle(t), 3, 0);
        for (k, four) in fours.into_iter().enumerate() {
            assert_eq!(fine.triangle(4 * t + k), four);
        }
    }
    let part = |mesh| sculpt(mesh, &plain()).edges(None).unwrap();
    near(part(fine), 0.5 * part(mesh), 1e-3);
    let many = Mesh {
        vertices: vec![[0.0; 3]],
        triangles: vec![[0; 3]; MOST_TRIANGLES / 4 + 1],
    };
    assert!(subdivided(&many).is_none());
}

#[test]
fn a_dropped_stroke_leaves_nothing() {
    let mut part = sculpt(block(), &plain());
    let (at, normals) = (part.at.clone(), part.normals.clone());
    let ray = over(10.0, 10.0);
    Stroke::press(&mut part, how(Tool::Inflate), ray, [0.0, 0.0, -1.0], false).unwrap();
    assert!(part.at != at);
    assert!(!part.drop_stroke().is_empty());
    assert!(part.drop_stroke().is_empty());
    assert!(part.at == at && part.normals == normals);
    assert!(!part.keep());
}

#[test]
fn nonsense_does_nothing() {
    let empty = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    let mut part = sculpt(empty, &plain());
    let down = [0.0, 0.0, -1.0];
    assert!(Stroke::press(&mut part, how(Tool::Grab), over(0.0, 0.0), down, false).is_none());
    assert!(part.edges(None).is_none() && !part.on_bed());

    let mut part = sculpt(block(), &plain());
    let was = part.mesh().clone();
    let bad = [f64::NAN, f64::INFINITY, -1.0];
    for tool in TOOLS {
        for bad in bad {
            let ray = Ray {
                from: [bad; 3],
                way: [bad; 3],
            };
            assert!(Stroke::press(&mut part, how(tool), ray, down, false).is_none());
            let settings = Settings {
                radius: bad,
                strength: bad,
                clay: bad,
                ..how(tool)
            };
            let (mut stroke, _) =
                Stroke::press(&mut part, settings, over(10.0, 10.0), [bad; 3], false).unwrap();
            stroke.draw(&mut part, ray, true);
            stroke.draw(&mut part, over(11.0, 11.0), true);
            part.drop_stroke();
        }
    }
    assert!(!part.keep() && part.mesh().vertices == was.vertices);
    let flat = Transform {
        rows: [[0.0; 3]; 4],
    };
    assert!(Sculpt::new(was, &flat).is_none());
}
