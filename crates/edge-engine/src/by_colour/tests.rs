use edge_mesh::boolean::check::{is_closed, self_intersects};
use edge_mesh::primitives::cuboid;
use edge_mesh::selector::code::evenly;
use edge_mesh::selector::{Affine, Cursor, Selector, Shape, Topology};
use edge_mesh::{Mesh, Transform};

use super::*;

const PLAIN: Depths = Depths {
    depth: Some(2.0),
    wall_stack: 0.87,
    cap_top: 1.0,
    cap_bottom: 0.6,
    layer: 0.2,
};

fn block(size: f32) -> Mesh {
    Mesh::from_triangle_soup(cuboid([0.0; 3], [size; 3]))
}

/// Paints the triangles whose corners all pass, `state` by the first that
/// names them.
fn painted(mesh: &Mesh, state: impl Fn(&[[f32; 3]; 3]) -> u8) -> Vec<(u32, String)> {
    (0..mesh.triangles.len())
        .filter_map(|at| match state(&mesh.triangle(at)) {
            0 => None,
            state => Some((at as u32, evenly(&[state]).unwrap())),
        })
        .collect()
}

/// `state` for the faces whose corners all have `value` on `axis`.
fn face(axis: usize, value: f32, state: u8) -> impl Fn(&[[f32; 3]; 3]) -> u8 {
    move |corners| u8::from(corners.iter().all(|p| p[axis] == value)) * state
}

fn bounds(mesh: &Mesh) -> [[f32; 3]; 2] {
    let (low, high) = mesh.bounds().unwrap();
    [low, high]
}

#[track_caller]
fn near(a: [[f32; 3]; 2], b: [[f32; 3]; 2]) {
    let far = (a.as_flattened().iter())
        .zip(b.as_flattened())
        .any(|(a, b)| (a - b).abs() > 2e-3);
    assert!(!far, "{a:?} is not {b:?}");
}

/// Every solid is sound, and together they are the part again.
#[track_caller]
fn sound(mesh: &Mesh, split: &Split) {
    let mut volume = 0.0;
    for piece in (split.body.iter()).chain(split.pieces.iter().map(|(_, piece)| piece)) {
        assert!(
            is_closed(piece) && !self_intersects(piece),
            "{} {} {:?}",
            is_closed(piece),
            self_intersects(piece),
            edge_mesh::boolean::check::defects(piece)
        );
        assert!(piece.signed_volume() > 0.0);
        volume += piece.signed_volume();
    }
    let whole = mesh.signed_volume();
    assert!((volume - whole).abs() < 1e-3 * whole, "{volume} of {whole}");
}

#[test]
fn a_painted_side_goes_in_as_deep_as_asked_and_keeps_its_walls_whole() {
    let mesh = block(20.0);
    let paint = painted(&mesh, face(0, 20.0, 2));
    let split = split(&mesh, &paint, &Transform::IDENTITY, PLAIN, 4).unwrap();
    sound(&mesh, &split);
    assert_eq!(split.notes, [""; 0]);
    let [(2, piece)] = &split.pieces[..] else {
        panic!("one piece in filament 2")
    };
    near(bounds(piece), [[18.0, 0.0, 0.0], [20.0, 20.0, 20.0]]);
    // The walls keep their full stack up to the top and down to the bottom;
    // behind them the colours part at 45°.
    let volume = piece.signed_volume();
    assert!((volume - 750.8).abs() < 0.5, "{volume}");
    near(
        bounds(split.body.as_ref().unwrap()),
        [[0.0; 3], [19.13, 20.0, 20.0]],
    );
}

#[test]
fn a_painted_top_is_as_thick_as_its_solid_layers_and_leaves_the_walls_below_it() {
    let mesh = block(20.0);
    let paint = painted(&mesh, |t| face(2, 20.0, 3)(t).max(face(2, 0.0, 2)(t)));
    let split = split(&mesh, &paint, &Transform::IDENTITY, PLAIN, 4).unwrap();
    sound(&mesh, &split);
    let [(2, bottom), (3, top)] = &split.pieces[..] else {
        panic!("two pieces")
    };
    near(bounds(top), [[0.0, 0.0, 19.0], [20.0; 3]]);
    near(bounds(bottom), [[0.0; 3], [20.0, 20.0, 0.6]]);
    // Under the top layer the piece keeps a wall stack off the sides.
    let below = 18.26 * 18.26 * 0.8;
    let volume = top.signed_volume();
    assert!(volume > below + 0.8 * 400.0 * 0.2 && volume < below + 400.0 * 0.2);
}

#[test]
fn without_a_depth_the_colours_meet_in_the_middle_and_nothing_is_left_over() {
    let mesh = block(20.0);
    let free = Depths {
        depth: None,
        ..PLAIN
    };
    let paint = painted(&mesh, |_| 2);
    let split = split(&mesh, &paint, &Transform::IDENTITY, free, 4).unwrap();
    sound(&mesh, &split);
    assert!(split.body.is_none());
    assert_eq!(split.pieces.len(), 1);

    // One half painted in one colour, the other in another.
    let paint = painted(&mesh, |t| match t.iter().all(|p| p[0] == 0.0) {
        true => 1,
        false => 2,
    });
    let two = super::split(&mesh, &paint, &Transform::IDENTITY, free, 4).unwrap();
    sound(&mesh, &two);
    assert!(two.body.is_none());
    assert_eq!(two.pieces.len(), 2);
}

#[test]
fn a_brushed_spot_is_cut_out_along_its_outline() {
    let mesh = block(20.0);
    let top = (0..mesh.triangles.len())
        .find(|&at| mesh.triangle(at).iter().all(|p| p[2] == 20.0))
        .unwrap();
    let mut selector = Selector::new(&mesh, Topology::of(&mesh));
    let cursor = Cursor::new(
        Shape::Sphere,
        [10.0, 10.0, 20.0],
        [10.0, 10.0, 20.0],
        [10.0, 10.0, 100.0],
        4.0,
        Affine::IDENTITY,
        None,
    );
    selector.select_patch(top, cursor, 2, &Affine::IDENTITY, true, 0.0, false);
    let paint = selector.serialize();
    let split = split(&mesh, &paint, &Transform::IDENTITY, PLAIN, 4).unwrap();
    sound(&mesh, &split);
    let piece = &split.pieces[0].1;
    let [low, high] = bounds(piece);
    assert!((low[2] - 19.0).abs() < 2e-3 && high[2] == 20.0);
    let disc = std::f64::consts::PI * 16.0;
    let volume = piece.signed_volume();
    assert!((volume - disc).abs() < 0.06 * disc, "{volume} of {disc}");
}

#[test]
fn depths_are_as_printed_however_the_part_stands() {
    let mesh = block(20.0);
    // Twice as large: a depth of 2 mm is 1 mm of the mesh.
    let paint = painted(&mesh, face(0, 20.0, 2));
    let double = split(&mesh, &paint, &Transform::scaling(2.0), PLAIN, 4).unwrap();
    sound(&mesh, &double);
    near(
        bounds(&double.pieces[0].1),
        [[19.0, 0.0, 0.0], [20.0, 20.0, 20.0]],
    );
    // Laid down so that the painted side is on top, stretched, and once
    // more mirrored: it is a top there, as thick as the solid layers.
    for side in [1.0, -1.0] {
        let lying = Transform {
            rows: [
                [0.0, 0.0, 0.5],
                [0.0, side, 0.0],
                [-1.0, 0.0, 0.0],
                [3.0, 4.0, 0.0],
            ],
        };
        let split = split(&mesh, &paint, &lying, PLAIN, 4).unwrap();
        sound(&mesh, &split);
        near(
            bounds(&split.pieces[0].1),
            [[18.0, 0.0, 0.0], [20.0, 20.0, 20.0]],
        );
    }
}

#[test]
fn a_hollow_with_painted_walls_stays_hollow() {
    let mut mesh = block(20.0);
    let mut hollow = Mesh::from_triangle_soup(cuboid([5.0; 3], [15.0; 3]));
    for triangle in &mut hollow.triangles {
        triangle.swap(1, 2);
    }
    let outer = mesh.triangles.len();
    mesh.append(&hollow, &Transform::IDENTITY);
    let paint: Vec<(u32, String)> = (outer..mesh.triangles.len())
        .map(|at| (at as u32, evenly(&[2]).unwrap()))
        .collect();
    let split = split(&mesh, &paint, &Transform::IDENTITY, PLAIN, 4).unwrap();
    sound(&mesh, &split);
    let piece = &split.pieces[0].1;
    assert!((bounds(piece)[0][0] - 3.0).abs() < 2e-3);
    assert!(split.body.as_ref().unwrap().signed_volume() < 8000.0 - 1000.0);
}

#[test]
fn what_cannot_be_split_is_said() {
    let mesh = block(20.0);
    let told = |mesh: &Mesh, paint: &[(u32, String)], placed: &Transform| {
        split(mesh, paint, placed, PLAIN, 4)
            .unwrap_err()
            .to_string()
    };
    let paint = painted(&mesh, face(0, 20.0, 9));
    let said = told(&mesh, &paint, &Transform::IDENTITY);
    assert!(said.contains("There is no filament 9"), "{said}");
    let paint = painted(&mesh, face(0, 20.0, 2));
    let said = told(&mesh, &paint, &Transform::scaling(0.0));
    assert!(said.contains("scaled to nothing"), "{said}");
    let mut open = mesh.clone();
    open.triangles.pop();
    let said = told(&open, &paint, &Transform::IDENTITY);
    assert!(said.contains("Repair it first"), "{said}");
}

#[test]
fn the_depths_come_from_the_process() {
    let settings = |mode: &str| {
        Settings::from_json(&format!(
            r#"{{"layer_height": "0.2", "paint_depth_mode": "{mode}", "paint_depth_walls": "2",
                "paint_depth_mm": "1.5", "nozzle_diameter": ["0.4", "0.6"],
                "outer_wall_line_width": "0.42", "inner_wall_line_width": "0.45",
                "top_shell_layers": "3", "top_shell_thickness": "1.0",
                "bottom_shell_layers": "0", "bottom_shell_thickness": "1.0"}}"#
        ))
        .unwrap()
    };
    let depths = Depths::of(&settings("millimeters"), &[1], None).unwrap();
    assert!((depths.depth.unwrap() - 1.5).abs() < 1e-6);
    assert!((depths.cap_top - 1.0).abs() < 1e-9 && (depths.cap_bottom - 0.2).abs() < 1e-9);
    assert!((0.7..0.84).contains(&depths.wall_stack), "{depths:?}");
    let free = Depths::of(&settings("unlimited"), &[1, 2], None).unwrap();
    assert!(!free.is_bounded());
    let asked = Depths::of(&settings("unlimited"), &[1], Some(3.0)).unwrap();
    assert_eq!(asked.depth, Some(3.0));
}

/// A square post with edges rounded far tighter than the colour is deep.
fn rounded_post() -> Mesh {
    const STEPS: usize = 6;
    let mut outline: Vec<[f32; 2]> = Vec::new();
    for (corner, centre) in [[19.5, 19.5], [0.5, 19.5], [0.5, 0.5], [19.5, 0.5]]
        .into_iter()
        .enumerate()
    {
        for step in 0..=STEPS {
            let turn = (corner as f32 + step as f32 / STEPS as f32) * std::f32::consts::FRAC_PI_2;
            outline.push([centre[0] + 0.5 * turn.cos(), centre[1] + 0.5 * turn.sin()]);
        }
    }
    let count = outline.len() as u32;
    let mut mesh = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    for z in [0.0, 10.0] {
        mesh.vertices
            .extend(outline.iter().map(|[x, y]| [*x, *y, z]));
        mesh.vertices.push([10.0, 10.0, z]);
    }
    let up = count + 1;
    for at in 0..count {
        let next = (at + 1) % count;
        mesh.triangles.extend([
            [at, next, up + next],
            [at, up + next, up + at],
            [next, at, count],
            [up + at, up + next, up + count],
        ]);
    }
    mesh
}

#[test]
fn a_rounding_tighter_than_the_depth_is_no_hindrance() {
    let mesh = rounded_post();
    let paint = painted(&mesh, |t| {
        u8::from(!(t.iter().all(|p| p[2] == 0.0) || t.iter().all(|p| p[2] == 10.0))) * 2
    });
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        (pool.unwrap()).install(|| split(&mesh, &paint, &Transform::IDENTITY, PLAIN, 4).unwrap())
    };
    let one = run(1);
    sound(&mesh, &one);
    assert_eq!(one.notes, [""; 0]);
    // A ring 2 mm wide, less what slopes away behind the walls at each end.
    let volume = one.pieces[0].1.signed_volume();
    assert!((1340.0..1440.0).contains(&volume), "{volume}");
    // The same at any thread count.
    let eight = run(8);
    assert!(format!("{one:?}") == format!("{eight:?}"));
}
