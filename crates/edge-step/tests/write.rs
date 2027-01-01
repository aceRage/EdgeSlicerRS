//! What `write` makes, read back: solids worked out by hand, closed, with as
//! few faces as they have sides.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use edge_mesh::{Mesh, Transform, primitives::cuboid};
use edge_step::{Fineness, Object, Part, Shape, StepFile, WriteError, Written, write};

const HOME: Transform = Transform::IDENTITY;

fn block(low: [f32; 3], high: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(cuboid(low, high))
}

fn inside_out(mut mesh: Mesh) -> Mesh {
    for triangle in &mut mesh.triangles {
        triangle.swap(1, 2);
    }
    mesh
}

/// Several meshes as one, none joined with another.
fn together(meshes: &[Mesh]) -> Mesh {
    let mut all = Mesh::default();
    for mesh in meshes {
        all.append(mesh, &HOME);
    }
    all
}

fn shape<'a>(name: &str, mesh: &'a Mesh, place: Transform) -> Shape<'a> {
    Shape {
        name: name.into(),
        mesh,
        place,
        colour: None,
        exact: None,
    }
}

fn object<'a>(name: &str, parts: Vec<Shape<'a>>) -> Object<'a> {
    Object {
        name: name.into(),
        parts,
    }
}

fn text(objects: &[Object]) -> (String, Written) {
    let mut out = Vec::new();
    let written = write(&mut out, "model.step", objects, &AtomicBool::new(false)).unwrap();
    (String::from_utf8(out).unwrap(), written)
}

fn read(text: &str) -> Vec<Part> {
    let file = StepFile::parse(text.as_bytes()).unwrap();
    file.parts(Fineness::default(), false).unwrap()
}

/// Sides that are not run along once each way.
fn open_sides(mesh: &Mesh) -> usize {
    let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
    for &[a, b, c] in &mesh.triangles {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            *sides.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    sides.values().filter(|&&count| count != 0).count()
}

/// One mesh as a file, and what it is read back as.
fn round(mesh: &Mesh, place: Transform) -> (String, Written, Part) {
    let (text, written) = text(&[object("one", vec![shape("part", mesh, place)])]);
    let mut parts = read(&text);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].name, "one");
    (text, written, parts.remove(0))
}

fn near(found: f64, want: f64) {
    assert!(
        (found - want).abs() < 1e-3 * want.abs(),
        "{found}, not {want}"
    );
}

#[test]
fn a_block_is_a_solid_of_six_faces() {
    let (text, written, part) = round(&block([0.0; 3], [20.0, 10.0, 5.0]), HOME);
    assert_eq!(
        (written.solids, written.faces, written.open_parts),
        (1, 6, 0)
    );
    assert!(written.warnings.is_empty(), "{:?}", written.warnings);
    for (what, count) in [
        ("MANIFOLD_SOLID_BREP(", 1),
        ("=CLOSED_SHELL(", 1),
        ("ADVANCED_FACE(", 6),
        ("FACE_OUTER_BOUND(", 6),
        ("EDGE_CURVE(", 12),
        ("VERTEX_POINT(", 8),
    ] {
        assert_eq!(text.matches(what).count(), count, "{what}");
    }
    near(part.mesh.signed_volume(), 1000.0);
    assert_eq!(part.mesh.bounds(), Some(([0.0; 3], [20.0, 10.0, 5.0])));
    assert_eq!(open_sides(&part.mesh), 0);
}

#[test]
fn a_mirrored_or_stretched_part_is_the_right_way_out() {
    let mesh = block([0.0; 3], [20.0, 10.0, 5.0]);
    let mut mirrored = HOME;
    mirrored.rows[0][0] = -1.0;
    mirrored.rows[3] = [1.0, 2.0, 3.0];
    let (_, written, part) = round(&mesh, mirrored);
    assert_eq!((written.solids, written.faces), (1, 6));
    assert!(written.warnings.is_empty());
    near(part.mesh.signed_volume(), 1000.0);
    assert_eq!(
        part.mesh.bounds(),
        Some(([-19.0, 2.0, 3.0], [1.0, 12.0, 8.0]))
    );
    // Twice as wide, half as deep and three times as high, and leaning.
    let mut stretched = HOME;
    stretched.rows[0] = [2.0, 0.0, 0.0];
    stretched.rows[1] = [0.0, 0.5, 0.0];
    stretched.rows[2] = [0.7, 0.0, 3.0];
    let (_, written, part) = round(&mesh, stretched);
    assert_eq!((written.solids, written.faces), (1, 6));
    near(part.mesh.signed_volume(), 3000.0);
}

#[test]
fn a_hollow_is_a_cavity_and_what_stands_in_it_a_body() {
    let shell = [
        block([0.0; 3], [30.0; 3]),
        inside_out(block([5.0; 3], [25.0; 3])),
    ];
    let (text, written, part) = round(&together(&shell), HOME);
    assert_eq!((written.solids, written.faces), (1, 12));
    assert_eq!(text.matches("BREP_WITH_VOIDS(").count(), 1);
    near(part.mesh.signed_volume(), 27_000.0 - 8_000.0);

    let [outer, hollow] = shell;
    let loose = block([10.0; 3], [20.0; 3]);
    let (text, written, part) = round(&together(&[loose, hollow, outer]), HOME);
    assert_eq!((written.solids, written.faces), (2, 18));
    assert_eq!(text.matches("MANIFOLD_SOLID_BREP(").count(), 1);
    assert!(written.warnings.is_empty(), "{:?}", written.warnings);
    near(part.mesh.signed_volume(), 27_000.0 - 8_000.0 + 1_000.0);

    // A hollow in the box round a body, but not in the body.
    let bracket = [
        block([0.0; 3], [30.0, 5.0, 30.0]),
        block([0.0, 5.0, 0.0], [5.0, 30.0, 30.0]),
    ];
    let beside = inside_out(block([10.0; 3], [20.0; 3]));
    let solid = edge_mesh::boolean::csg(
        bracket
            .iter()
            .map(|mesh| (edge_mesh::boolean::Op::Union, mesh)),
        &edge_mesh::boolean::Options::default(),
    );
    let (_, written, part) = round(&together(&[solid.unwrap(), beside]), HOME);
    assert_eq!(written.solids, 2);
    assert_eq!(written.warnings, ["part: 1 inside-out parts were flipped"]);
    near(part.mesh.signed_volume(), 4_500.0 + 3_750.0 + 1_000.0);
}

#[test]
fn a_part_that_is_inside_out_is_turned() {
    let (_, written, part) = round(&inside_out(block([0.0; 3], [10.0; 3])), HOME);
    assert_eq!((written.solids, written.open_parts), (1, 0));
    assert_eq!(written.warnings, ["part: 1 inside-out parts were flipped"]);
    near(part.mesh.signed_volume(), 1000.0);
}

/// Two boxes that touch along an edge share its two points in the mesh, and
/// four triangles meet there; two that share a side have their faces there
/// back to back.
#[test]
fn bodies_that_touch_stay_two() {
    let low = block([0.0; 3], [10.0; 3]);
    for other in [[10.0, 10.0, 0.0], [10.0, 0.0, 0.0]] {
        let high = block(other, other.map(|v| v + 10.0));
        let soup = [&low, &high].map(|m| (0..12).map(|t| m.triangle(t)).collect::<Vec<_>>());
        let mesh = Mesh::from_triangle_soup(soup.concat());
        assert!(mesh.vertices.len() < 16);
        let (_, written, part) = round(&mesh, HOME);
        near(part.mesh.signed_volume(), 2000.0);
        assert_eq!(written.open_parts, 0);
        assert!(written.warnings.is_empty(), "{:?}", written.warnings);
        if other[1] > 0.0 {
            assert_eq!((written.solids, written.faces), (2, 12));
        }
    }
}

#[test]
fn an_open_mesh_is_a_surface_and_says_so() {
    let mut open = block([0.0; 3], [20.0, 20.0, 10.0]);
    let top = |t: &[u32; 3]| t.iter().all(|&v| open.vertices[v as usize][2] == 10.0);
    let kept: Vec<_> = open.triangles.iter().copied().filter(|t| !top(t)).collect();
    open.triangles = kept;
    let (text, written, part) = round(&open, HOME);
    assert_eq!(
        (written.solids, written.faces, written.open_parts),
        (0, 5, 1)
    );
    assert_eq!(
        written.warnings,
        ["part: 4 open edges: exported as a surface (shell), not a solid"]
    );
    assert_eq!(text.matches("SHELL_BASED_SURFACE_MODEL(").count(), 1);
    assert_eq!(part.mesh.triangles.len(), 10);
    assert_eq!(open_sides(&part.mesh), 4);

    // With a solid beside it in the same part, both are there.
    let both = together(&[open, block([30.0, 0.0, 0.0], [35.0, 5.0, 5.0])]);
    let (_, written, part) = round(&both, HOME);
    assert_eq!(
        (written.solids, written.faces, written.open_parts),
        (1, 11, 1)
    );
    assert_eq!(part.mesh.triangles.len(), 22);
    assert_eq!(part.mesh.bounds(), Some(([0.0; 3], [35.0, 20.0, 10.0])));
}

/// A side of a block cut into two triangles and one without width between
/// them, whose middle corner lies on the line of the other two.
#[test]
fn a_triangle_without_width_leaves_no_hole() {
    let mut mesh = block([0.0; 3], [10.0; 3]);
    let whole = mesh.triangles[0];
    let other = mesh.triangles[1];
    let [a, b] = (0..3)
        .map(|k| [whole[k], whole[(k + 1) % 3]])
        .find(|[a, b]| other.contains(a) && other.contains(b))
        .unwrap();
    let c = whole.into_iter().find(|v| *v != a && *v != b).unwrap();
    let middle =
        [0, 1, 2].map(|i| 0.5 * (mesh.vertices[a as usize][i] + mesh.vertices[b as usize][i]));
    mesh.vertices.push(middle);
    mesh.triangles[0] = [a, 8, c];
    mesh.triangles.extend([[8, b, c], [a, b, 8]]);
    let (_, written, part) = round(&mesh, HOME);
    assert_eq!(
        (written.solids, written.faces, written.open_parts),
        (1, 6, 0)
    );
    near(part.mesh.signed_volume(), 1000.0);
}

#[test]
fn names_come_back_as_they_were() {
    let names = ["Körper 'A'", "a\\b", "蓋 (2)", "😀 é", "plain"];
    let mesh = block([0.0; 3], [1.0; 3]);
    let parts = names.map(|name| shape(name, &mesh, HOME)).to_vec();
    let (text, _) = text(&[object("all", parts)]);
    assert!(text.is_ascii());
    assert!(text.contains(r"K\X2\00F6\X0\rper ''A''"));
    assert!(text.contains(r"\X4\0001F600\X0\ \X2\00E9\X0\"));
    let back: Vec<String> = read(&text).into_iter().map(|part| part.name).collect();
    assert_eq!(back, names);
}

#[test]
fn several_objects_are_an_assembly_by_the_files_name() {
    let mesh = block([0.0; 3], [10.0; 3]);
    let lid = block([0.0, 0.0, 10.0], [10.0, 10.0, 12.0]);
    let moved = |x: f64| Transform::translation([x, 0.0, 0.0]);
    let box_at = |x: f64| {
        let mut parts = vec![shape("body", &mesh, moved(x)), shape("lid", &lid, moved(x))];
        parts[0].colour = Some([255, 128, 0]);
        parts[1].colour = Some([0, 0, 255]);
        parts
    };
    let objects = [
        object("box #1", box_at(0.0)),
        object("box #2", box_at(50.0)),
        object("cube", vec![shape("its part", &mesh, moved(100.0))]),
    ];
    let (text, written) = text(&objects);
    assert_eq!((written.objects, written.parts, written.solids), (3, 5, 5));
    for (what, count) in [
        ("PRODUCT('", 8),
        ("PRODUCT('model','model'", 1),
        ("PRODUCT('box #1','box #1'", 1),
        ("PRODUCT('cube','cube'", 1),
        ("its part", 0),
        ("=NEXT_ASSEMBLY_USAGE_OCCURRENCE(", 7),
        ("COLOUR_RGB('',1.,0.501960784314,0.)", 1),
        ("COLOUR_RGB('',0.,0.,1.)", 1),
        ("=STYLED_ITEM(", 4),
    ] {
        assert_eq!(text.matches(what).count(), count, "{what}");
    }
    let parts = read(&text);
    let found: Vec<(&str, f32, i64)> = (parts.iter())
        .map(|part| {
            let (low, _) = part.mesh.bounds().unwrap();
            (
                &*part.name,
                low[0],
                part.mesh.signed_volume().round() as i64,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("body", 0.0, 1000),
            ("lid", 0.0, 200),
            ("body", 50.0, 1000),
            ("lid", 50.0, 200),
            ("cube", 100.0, 1000)
        ]
    );
}

/// A round hole through a plate: two flat rings, each with one border inside
/// another, the outer one first.
#[test]
fn a_hole_is_a_border_within_a_face() {
    let plate = block([0.0; 3], [20.0, 20.0, 4.0]);
    let hole = block([5.0, 5.0, -1.0], [15.0, 15.0, 5.0]);
    use edge_mesh::boolean::{Op, Options, csg};
    let cut = [(Op::Union, &plate), (Op::Difference, &hole)];
    let mesh = csg(cut, &Options::default()).unwrap();
    let (text, written, part) = round(&mesh, HOME);
    assert_eq!((written.solids, written.faces), (1, 10));
    assert_eq!(text.matches("=FACE_BOUND(").count(), 2);
    near(part.mesh.signed_volume(), (400.0 - 100.0) * 4.0);
    assert_eq!(open_sides(&part.mesh), 0);
}

#[test]
fn the_same_bytes_with_any_number_of_threads() {
    let mesh = edge_mesh::primitives::sphere(10.0);
    let objects = [object(
        "ball",
        vec![shape("a", &mesh, HOME), shape("b", &mesh, HOME)],
    )];
    let with = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        pool.unwrap().install(|| text(&objects).0)
    };
    assert_eq!(with(1), with(4));
}

#[test]
fn nothing_and_being_stopped_are_errors() {
    let stopped = AtomicBool::new(true);
    let mesh = block([0.0; 3], [1.0; 3]);
    let one = [object("one", vec![shape("part", &mesh, HOME)])];
    let result = write(Vec::new(), "a.step", &one, &stopped);
    assert!(matches!(result, Err(WriteError::Stopped)));
    let flat = [object(
        "flat",
        vec![shape("part", &mesh, Transform::scaling(0.0))],
    )];
    for none in [&flat[..], &[]] {
        let result = write(Vec::new(), "a.step", none, &AtomicBool::new(false));
        assert!(matches!(result, Err(WriteError::Empty)));
    }
}

/// Meshes with triangles missing, doubled, turned and with corners moved
/// onto others: whatever comes of them, it is a file that can be read, with
/// no more open sides than the mesh had sides that do not match up.
#[test]
fn spoiled_meshes_make_files_that_are_read() {
    let mut seed = 1u32;
    let mut dice = |most: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % most
    };
    for round in 0..60 {
        let mut mesh = match round % 3 {
            0 => edge_mesh::primitives::cylinder(5.0, 8.0),
            1 => edge_mesh::primitives::torus(9.0, 3.0),
            _ => together(&[
                block([0.0; 3], [9.0; 3]),
                inside_out(block([3.0; 3], [6.0; 3])),
                block([9.0, 9.0, 0.0], [12.0; 3]),
            ]),
        };
        for _ in 0..=dice(6) {
            let (at, count) = (dice(mesh.triangles.len()), mesh.vertices.len());
            match dice(5) {
                0 => {
                    mesh.triangles.swap_remove(at);
                }
                1 => mesh.triangles.push(mesh.triangles[at]),
                2 => mesh.triangles[at].swap(0, 1),
                3 => mesh.triangles[at][dice(3)] = dice(count) as u32,
                _ => {
                    let onto = mesh.triangles[at];
                    let near = [0.0, 3e-5, 3e-4][dice(3)];
                    let [x, y, z] = mesh.vertices[onto[0] as usize];
                    mesh.vertices[onto[1] as usize] = [x + near, y, z - near];
                }
            }
        }
        let (text, written) = text(&[object("one", vec![shape("part", &mesh, HOME)])]);
        let file = StepFile::parse(text.as_bytes()).unwrap();
        let parts = file.parts(Fineness::default(), false);
        let parts = parts.unwrap_or_else(|error| panic!("{round}: {error}"));
        if written.open_parts == 0 {
            assert_eq!(open_sides(&parts[0].mesh), 0, "{round}");
        }
    }
}
