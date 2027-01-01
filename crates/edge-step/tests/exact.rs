//! Parts of STEP files written again with the surfaces of their files.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use edge_mesh::{Mesh, Transform};
use edge_step::{Fineness, Object, Part, Shape, Source, StepFile, Written, write};

static GO: AtomicBool = AtomicBool::new(false);

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("files")
}

fn files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = (std::fs::read_dir(folder()).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "step"))
        .collect();
    files.sort();
    files
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

/// Turned by 37 degrees about z, then by 50 about x, and moved.
fn away() -> Transform {
    let ((s, c), (t, d)) = (
        37.0f64.to_radians().sin_cos(),
        50.0f64.to_radians().sin_cos(),
    );
    Transform {
        rows: [
            [c, s * d, s * t],
            [-s, c * d, c * t],
            [0.0, -t, d],
            [31.5, -12.25, 7.0],
        ],
    }
}

fn written(source: &Source, part: &Part, place: Transform) -> Result<(String, Written), String> {
    let found = source.find(&part.name, &part.mesh, [0.0; 3], &GO)?;
    let exact = found.at(&place).ok_or("not square")?;
    let objects = [Object {
        name: part.name.clone(),
        parts: vec![Shape {
            name: part.name.clone(),
            mesh: &part.mesh,
            place,
            colour: None,
            exact: Some(exact),
        }],
    }];
    let mut out = Vec::new();
    let written = write(&mut out, "x.step", &objects, &GO).unwrap();
    Ok((String::from_utf8(out).unwrap(), written))
}

/// The surfaces that faces may lie on, and how many of each a text has.
fn surfaces(text: &str) -> Vec<(&'static str, usize)> {
    let kinds = [
        "PLANE(",
        "CYLINDRICAL_SURFACE(",
        "CONICAL_SURFACE(",
        "SPHERICAL_SURFACE(",
        "TOROIDAL_SURFACE(",
        "SURFACE_OF_LINEAR_EXTRUSION(",
        "SURFACE_OF_REVOLUTION(",
        "B_SPLINE_SURFACE(",
        "B_SPLINE_SURFACE_WITH_KNOTS(",
        "OFFSET_SURFACE(",
        "ADVANCED_FACE(",
    ];
    (kinds.iter())
        .map(|kind| (*kind, text.matches(kind).count()))
        .collect()
}

fn bounds_off(a: &Mesh, b: &Mesh) -> f32 {
    let (a, b) = (a.bounds().unwrap(), b.bounds().unwrap());
    (0..3)
        .flat_map(|k| [a.0[k] - b.0[k], a.1[k] - b.1[k]])
        .fold(0.0, |most, off| most.max(off.abs()))
}

fn part(text: &str) -> Part {
    let file = StepFile::parse(text.as_bytes()).unwrap();
    file.parts(Fineness::default(), false).unwrap().remove(0)
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(folder().join(format!("{name}.step"))).unwrap()
}

/// Why a mesh is not the source's any more.
fn why(source: &str, part: &Part) -> &'static str {
    let source = Source::parse(source.as_bytes()).unwrap();
    (source.find(&part.name, &part.mesh, [0.0; 3], &GO))
        .err()
        .expect("it was changed")
}

/// However finely a part was made, what comes out is its source's solid.
#[test]
fn every_file_comes_back_with_its_own_surfaces() {
    let fine = Fineness {
        linear: 0.001,
        angular: 0.1,
    };
    let (mut exact, mut flat) = (0, Vec::new());
    for path in files() {
        let bytes = std::fs::read(&path).unwrap();
        let source = Source::parse(&bytes).unwrap();
        let file = StepFile::parse(&bytes).unwrap();
        for split in [false, true] {
            let own = file.parts(fine, split).unwrap();
            let mut first: Vec<String> = Vec::new();
            for (linear, angular) in [(0.003, 0.5), (0.1, 1.0), (0.01, 0.1)] {
                let parts = file.parts(Fineness { linear, angular }, split).unwrap();
                for (k, (part, own)) in parts.iter().zip(&own).enumerate() {
                    let what = format!("{} {linear} {split} {}", stem(&path), part.name);
                    let (text, written) = match written(&source, part, away()) {
                        Ok(written) => written,
                        Err(why) => {
                            flat.push(format!("{}: {why}", stem(&path)));
                            continue;
                        }
                    };
                    exact += 1;
                    if let Some(first) = first.get(k) {
                        assert!(*first == text, "{what}");
                        continue;
                    }
                    let back = StepFile::parse(text.as_bytes()).unwrap();
                    let back = back.parts(fine, false).unwrap();
                    assert_eq!((back.len(), &back[0].name), (1, &part.name), "{what}");
                    assert!(back[0].notes.is_empty(), "{what}");
                    let mut there = Mesh::default();
                    there.append(&own.mesh, &away());
                    let volumes = [&there, &back[0].mesh].map(Mesh::signed_volume);
                    let off = (volumes[1] / volumes[0] - 1.0).abs();
                    assert!(off < 1e-4, "{what}: {volumes:?}");
                    assert!(bounds_off(&there, &back[0].mesh) < 0.002, "{what}");
                    if file.parts(fine, true).unwrap().len() == 1 && stem(&path) != "mapped" {
                        let source = String::from_utf8_lossy(&bytes);
                        assert_eq!(surfaces(&text), surfaces(&source), "{what}");
                    }
                    assert_eq!(written.exact, 1, "{what}");
                    let faces = ["=ADVANCED_FACE(", "=FACE_SURFACE(", "=FACE("];
                    let faces = faces.map(|kind| text.matches(kind).count());
                    assert_eq!(faces.iter().sum::<usize>(), written.faces, "{what}");
                    first.push(text);
                }
            }
        }
    }
    flat.sort();
    flat.dedup();
    assert_eq!(
        flat,
        [
            "apple: its source has entities that cannot be passed on",
            "facets: its source has entities that cannot be passed on",
            "sphere_bitten: other programs may read its source differently",
            "sphere_offset: other programs may read its source differently",
            "spheroid: its source is not a sound solid",
            "tessellated: its source has triangles, no exact surfaces",
            "torus_boss: other programs may read its source differently"
        ]
    );
    assert!(exact > 210, "{exact}");
}

/// The reference's own model of 572 faces, a good part of them splines,
/// made coarsely.
#[test]
fn a_real_part_comes_back_exact() {
    let folder = folder().join("../../../../reference/EdgeSlicer/resources/calib/volumetric_speed");
    for (name, faces) in [("step", 572), ("stp", 494)] {
        let bytes = std::fs::read(folder.join(format!("SpeedTestStructure.{name}"))).unwrap();
        let source = Source::parse(&bytes).unwrap();
        let coarse = Fineness {
            linear: 0.1,
            angular: 1.0,
        };
        let file = StepFile::parse(&bytes).unwrap();
        let coarse = file.parts(coarse, false).unwrap().remove(0);
        let (text, made) = written(&source, &coarse, away()).unwrap();
        assert_eq!((made.solids, made.faces), (1, faces));
        // Its volume, by ever finer cuts; the coarse mesh is 950 short.
        let volume = part(&text).mesh.signed_volume();
        assert!((volume - 3_187_292.0).abs() < 40.0, "{name}: {volume}");
        // Who made it, where and when is not in there.
        for told in ["Rhino", "FILE_NAME('x.step','',(''),('')"] {
            assert_eq!(text.contains(told), told.starts_with("FILE"), "{name}");
        }
    }
}

/// A 2 mm pin of an inch file, a block of a metre file and a flat block, in
/// one object: each in its own unit, all where they belong.
#[test]
fn parts_in_different_units_and_a_flat_one_go_together() {
    let texts = ["block_inch", "block_metre"].map(fixture);
    let sources = [0, 1].map(|k| Source::parse(texts[k].as_bytes()).unwrap());
    let parts = [0, 1].map(|k| part(&texts[k]));
    let flat = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [5.0; 3]));
    let at = |x: f64| Transform::translation([x, 0.0, 0.0]);
    let mut shapes: Vec<Shape> = (0..2)
        .map(|k| {
            let found = sources[k]
                .find("part", &parts[k].mesh, [0.0; 3], &GO)
                .unwrap();
            let place = away().then(&at(100.0 * k as f64));
            Shape {
                name: format!("part {k}"),
                mesh: &parts[k].mesh,
                place,
                colour: Some([255, 0, 0]),
                exact: found.at(&place),
            }
        })
        .collect();
    shapes.push(Shape {
        name: "flat".into(),
        mesh: &flat,
        place: at(-50.0),
        colour: Some([255, 0, 0]),
        exact: None,
    });
    let objects = [Object {
        name: "all".into(),
        parts: shapes.clone(),
    }];
    let mut out = Vec::new();
    let written = write(&mut out, "x.step", &objects, &GO).unwrap();
    assert_eq!((written.parts, written.exact, written.solids), (3, 2, 3));
    let text = String::from_utf8(out).unwrap();
    // A context each, and the colours of each in its own.
    assert_eq!(
        text.matches("(GEOMETRIC_REPRESENTATION_CONTEXT(3)").count(),
        3
    );
    assert_eq!(text.matches("=MECHANICAL_DESIGN_").count(), 3);
    assert_eq!(text.matches("COLOUR_RGB(").count(), 1);
    assert!(text.contains("CONVERSION_BASED_UNIT('INCH'") && text.contains("SI_UNIT($,.METRE.)"));
    let back = StepFile::parse(text.as_bytes()).unwrap();
    let back = back.parts(Fineness::default(), false).unwrap();
    assert_eq!(back.len(), 3);
    for (back, shape) in back.iter().zip(&shapes) {
        assert_eq!(back.name, shape.name);
        let mut there = Mesh::default();
        there.append(shape.mesh, &shape.place);
        assert!(bounds_off(&there, &back.mesh) < 1e-4);
        assert!((back.mesh.signed_volume() / there.signed_volume() - 1.0).abs() < 1e-5);
    }
}

#[test]
fn a_part_is_only_turned_and_moved() {
    let text = fixture("cylinder_seam");
    let source = Source::parse(text.as_bytes()).unwrap();
    let part = part(&text);
    let found = source.find("any", &part.mesh, [0.0; 3], &GO).unwrap();
    assert!(found.at(&away()).is_some());
    let mut mirrored = away();
    mirrored.rows[0] = mirrored.rows[0].map(|v| -v);
    let mut stretched = away();
    stretched.rows[2] = stretched.rows[2].map(|v| v * 1.01);
    for place in [mirrored, stretched, away().then(&Transform::scaling(2.0))] {
        assert!(found.at(&place).is_none());
    }
}

/// The mesh as it is kept after an import by the other slicer, round its own
/// middle, and one moved without a word.
#[test]
fn a_mesh_that_was_moved_is_still_its_source() {
    for name in ["countersunk", "assembly"] {
        let text = fixture(name);
        let source = Source::parse(text.as_bytes()).unwrap();
        let mut part = part(&text);
        let whole = part.mesh.clone();
        part.mesh = Mesh::default();
        part.mesh
            .append(&whole, &Transform::translation([-3.1, 47.3, 0.007]));
        for offset in [[3.1, -47.3, -0.007], [0.0; 3]] {
            let found = source.find(&part.name, &part.mesh, offset, &GO).unwrap();
            let objects = [Object {
                name: "x".into(),
                parts: vec![Shape {
                    name: "x".into(),
                    mesh: &part.mesh,
                    place: Transform::IDENTITY,
                    colour: None,
                    exact: found.at(&Transform::IDENTITY),
                }],
            }];
            let mut out = Vec::new();
            write(&mut out, "x", &objects, &GO).unwrap();
            let back = self::part(std::str::from_utf8(&out).unwrap());
            assert!(bounds_off(&back.mesh, &part.mesh) < 0.003, "{name}");
        }
    }
}

#[test]
fn what_was_changed_is_not_the_source() {
    const CHANGED: &str = "the part or its source STEP file was changed since";
    let text = fixture("cylinder_seam");
    let cylinder = part(&text);
    // The file's cylinder is 10 wide and 12 high: one a hundredth wider, and
    // one a hundredth higher.
    assert!(text.contains("(0., 0., 12.)") && text.contains(",5.)"));
    let wider = text.replace("(5.,", "(5.005,").replace(",5.)", ",5.005)");
    let higher = text.replace("12.", "12.01");
    assert_eq!(why(&wider, &cylinder), CHANGED);
    assert_eq!(why(&higher, &cylinder), CHANGED);
    let mut other = cylinder.clone();
    other.name = "other".into();
    assert_eq!(
        why(&fixture("block"), &other),
        "no solid of the source STEP file matches the part"
    );

    let text = fixture("countersunk");
    let drilled = part(&text);
    let change = |change: &dyn Fn(&mut Mesh)| {
        let mut part = drilled.clone();
        change(&mut part.mesh);
        why(&text, &part)
    };
    // Scaled, cut, a hair of it moved, a face away, and with a hole closed.
    let scaled = change(&|mesh| {
        for point in &mut mesh.vertices {
            *point = point.map(|c| c * 1.001);
        }
    });
    assert_eq!(scaled, CHANGED);
    let (_, high) = drilled.mesh.bounds().unwrap();
    let cut = change(&|mesh| {
        for point in &mut mesh.vertices {
            point[2] = point[2].min(0.5 * high[2]);
        }
    });
    assert_eq!(cut, CHANGED);
    // Which points are no corners: all but the ends of edges, some on
    // round edges.
    let bent = |far: f32| {
        change(&|mesh| {
            let rim = |p: &[f32; 3]| p[0].hypot(p[1]) < 5.0 && p[1].abs() > 1.0 && p[2] < 0.01;
            let at = mesh.vertices.iter().position(rim).unwrap();
            mesh.vertices[at][2] -= far;
        })
    };
    assert_eq!(
        bent(0.1),
        "the part's mesh is no longer on the surface of its source"
    );
    let open = change(&|mesh| {
        mesh.triangles.pop();
    });
    assert_eq!(open, "the part's mesh is not closed");
    assert_eq!(
        change(&|mesh| mesh.triangles.clear()),
        "the part has no mesh"
    );
    let inside_out = change(&|mesh| {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
    });
    assert_eq!(inside_out, "the part's mesh has faces away from its source");
}

/// What is read here but what another program reads otherwise or not at all.
#[test]
fn what_others_may_not_read_is_flat() {
    let cannot = "its source has entities that cannot be passed on";
    let other = "other programs may read its source differently";
    let text = fixture("cylinder_seam");
    let cylinder = part(&text);
    let change = |from: &str, to: &str| {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text.replace(from, to)
    };
    // An edge that ends in a point, where a vertex belongs.
    let ends = "=EDGE_CURVE('',#12,#12,#10,.T.)";
    let text_of = change(ends, "=EDGE_CURVE('',#12,#11,#10,.T.)");
    assert_eq!(why(&text_of, &cylinder), cannot);
    // A knot a billion beside the next.
    let loft = fixture("lofted");
    let knots = "B_SPLINE_CURVE_WITH_KNOTS((3,2,2,2,3),(0.,1.,2.,3.,4.)";
    assert_eq!(loft.matches(knots).count(), 2);
    let far = loft.replacen(knots, &knots.replace("4.", "1.E9"), 1);
    let lofted = part(&loft);
    assert_eq!(why(&far, &lofted), cannot);
    // A degree, and how often a knot counts, with a point.
    for (from, to) in [
        ("B_SPLINE_CURVE(2,", "B_SPLINE_CURVE(2.,"),
        ("KNOTS((3,2,2,2,3),(0.", "KNOTS((3,2.,2,2,3),(0."),
    ] {
        assert!(loft.contains(from));
        assert_eq!(why(&loft.replacen(from, to, 1), &lofted), cannot);
    }
    // What a file says of its precision is taken for no more than is likely.
    let precise = |said: &str| {
        let text = change("LENGTH_MEASURE(1.E-06)", &format!("LENGTH_MEASURE({said})"));
        let source = Source::parse(text.as_bytes()).unwrap();
        written(&source, &cylinder, away()).unwrap().0
    };
    assert!(precise("1e9").contains("LENGTH_MEASURE(0.02)"));
    assert!(precise("0.001").contains("LENGTH_MEASURE(0.001)"));

    // A sphere is cut open from pole to pole: with its axis turned away from
    // that cut it is the same sphere, but not one others can lay flat.
    let sphere = fixture("sphere_seam");
    let ball = part(&sphere);
    let axis = "=AXIS2_PLACEMENT_3D('',#6,#16,#8);\n#18=";
    assert_eq!(sphere.matches(axis).count(), 1);
    let tilted = "=AXIS2_PLACEMENT_3D('',#6,#900,#8);\n#900=DIRECTION('',(1.,0.,1.));\n#18=";
    let tilted = sphere.replace(axis, tilted);
    assert_eq!(why(&tilted, &ball), other);
    // Turned about its axis it is as good as it was.
    let about = "=AXIS2_PLACEMENT_3D('',#6,#16,#900);\n#900=DIRECTION('',(3.,4.,0.));\n#18=";
    let about = Source::parse(sphere.replace(axis, about).as_bytes()).unwrap();
    assert!(written(&about, &ball, away()).is_ok());
}

/// A body its own file scales or mirrors, and one that is a surface only.
#[test]
fn what_is_no_solid_in_its_place_is_flat() {
    let text = fixture("mapped");
    let place = "=AXIS2_PLACEMENT_3D('',#125,#21,#7);";
    assert_eq!(text.matches(place).count(), 1);
    // The second of two blocks of 64 mm³, as the file would have it.
    for (y, scale, volume) in [("1.", "2.", 576.0), ("-1.", "1.", 128.0)] {
        let other = format!(
            "=CARTESIAN_TRANSFORMATION_OPERATOR_3D('',#7,#900,#125,{scale},#21);\n\
             #900=DIRECTION('',(0.,{y},0.));"
        );
        let text = text.replace(place, &other);
        let pair = part(&text);
        assert!((pair.mesh.signed_volume() - volume).abs() < 1e-3);
        let within = "its source is mirrored or scaled within the file";
        assert_eq!(why(&text, &pair), within);
    }
    let text = fixture("cylinder_seam");
    let at = text.find("=MANIFOLD_SOLID_BREP('',").unwrap();
    let (before, solid) = text.split_at(at);
    let (solid, after) = solid.split_once(");").unwrap();
    let shell = solid.strip_prefix("=MANIFOLD_SOLID_BREP('',").unwrap();
    let text = format!("{before}=SHELL_BASED_SURFACE_MODEL('',({shell}));{after}");
    let surface = "its source is an open surface, not a solid";
    assert_eq!(why(&text, &part(&text)), surface);
}

/// What a file says beside its solid, and twice: names of any kind, and the
/// curves on their surfaces, which are not read here.
#[test]
fn only_the_solid_is_taken_from_the_file() {
    let text = fixture("cylinder_seam");
    let rim = "=EDGE_CURVE('',#12,#12,#10,.T.)";
    assert!(text.contains(rim));
    let text = text
        .replace(rim, "=EDGE_CURVE('A. Person',#12,#12,#9001,.T.)")
        .replace("=PLANE('',", "=PLANE('Secret works',")
        .replace(
            "ENDSEC;\nEND-ISO",
            "#9001=SURFACE_CURVE('Secret works',#10,(#9002),.PCURVE_S1.);\n\
             #9002=PCURVE('',#37,#9003);\n\
             #9003=DEFINITIONAL_REPRESENTATION('Secret works',(#9004),#5);\n\
             #9004=LINE('',#9005,#9006);\n\
             #9005=CARTESIAN_POINT('',(0.,0.));\n\
             #9006=VECTOR('',#9007,1.);\n\
             #9007=DIRECTION('',(1.,0.));\n\
             #9008=PERSON('A. Person','Secret works',$,$,$,$);\n\
             ENDSEC;\nEND-ISO",
        );
    let source = Source::parse(text.as_bytes()).unwrap();
    let (out, _) = written(&source, &part(&text), away()).unwrap();
    assert!(!out.contains("Secret") && !out.contains("Person") && !out.contains("PERSON"));
    assert!(!out.contains("PCURVE") && !out.contains("SURFACE_CURVE"));
    let plain = fixture("cylinder_seam");
    let plain = Source::parse(plain.as_bytes()).unwrap();
    assert_eq!(out, written(&plain, &part(&text), away()).unwrap().0);

    // Nor is an entity that is not known to hold nothing else.
    let text = text.replace("=CIRCLE('',#22,5.)", "=CIRCLE('',#22,5.,#9008)");
    let cannot = "its source has entities that cannot be passed on";
    assert_eq!(why(&text, &part(&text)), cannot);
}

/// A plate with a hole filled by its own rim's points: every point of it is
/// one of the source's, however narrow the hole.
#[test]
fn a_hole_closed_over_is_seen() {
    for wide in [10.0, 1.0, 0.3] {
        let text = plate(wide);
        let part = part(&text);
        let source = Source::parse(text.as_bytes()).unwrap();
        assert!(
            source.find("plate", &part.mesh, [0.0; 3], &GO).is_ok(),
            "{wide}"
        );
        // Without the walls of the hole, each of its rims closed by a fan.
        let mut closed = part.clone();
        let points = &part.mesh.vertices;
        let on_rim = |at: u32| {
            let [x, y, _] = points[at as usize];
            (x.hypot(y) - 0.5 * wide as f32).abs() < 1e-3
        };
        closed
            .mesh
            .triangles
            .retain(|triangle| !triangle.iter().all(|&at| on_rim(at)));
        let around = |high: bool| {
            let mut rim: Vec<u32> = (0..points.len() as u32)
                .filter(|&at| on_rim(at) && (points[at as usize][2] > 1.0) == high)
                .collect();
            let turn = |at: u32| points[at as usize][1].atan2(points[at as usize][0]);
            rim.sort_by(|&a, &b| turn(a).total_cmp(&turn(b)));
            rim
        };
        for high in [false, true] {
            let rim = around(high);
            for pair in rim[1..].windows(2) {
                let [a, b, c] = [rim[0], pair[0], pair[1]];
                closed
                    .mesh
                    .triangles
                    .push(if high { [a, b, c] } else { [a, c, b] });
            }
        }
        assert!((closed.mesh.signed_volume() - 800.0).abs() < 1e-2, "{wide}");
        why(&text, &closed);
    }
}

/// A 20 x 20 x 2 plate with a round hole through its middle.
fn plate(wide: f64) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut add = |what: String| {
        lines.push(format!("#{}={what};", lines.len() + 1));
        lines.len()
    };
    let mut at = |x: f64, y: f64, z: f64| {
        let point = add(format!("CARTESIAN_POINT('',({x:?},{y:?},{z:?}))"));
        (point, add(format!("VERTEX_POINT('',#{point})")))
    };
    let corners = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
    let low = corners.map(|(x, y)| at(x, y, 0.0));
    let high = corners.map(|(x, y)| at(x, y, 2.0));
    let ends = [at(0.5 * wide, 0.0, 0.0), at(0.5 * wide, 0.0, 2.0)];
    let middles = [at(0.0, 0.0, 0.0).0, at(0.0, 0.0, 2.0).0];
    let ways = [(1, 0, 0), (0, 1, 0), (0, 0, 1), (-1, 0, 0), (0, -1, 0)]
        .map(|(x, y, z)| add(format!("DIRECTION('',({x}.,{y}.,{z}.))")));
    let [x, y, z, back_x, back_y] = ways;
    let mut line = |from: (usize, usize), to: (usize, usize), way: usize| {
        let along = add(format!("VECTOR('',#{way},1.)"));
        let line = add(format!("LINE('',#{},#{along})", from.0));
        add(format!("EDGE_CURVE('',#{},#{},#{line},.T.)", from.1, to.1))
    };
    let around = [x, y, back_x, back_y];
    let sides =
        [low, high].map(|ring| [0, 1, 2, 3].map(|k| line(ring[k], ring[(k + 1) % 4], around[k])));
    let posts = [0, 1, 2, 3].map(|k| line(low[k], high[k], z));
    let seam = line(ends[0], ends[1], z);
    let axes = middles.map(|at| add(format!("AXIS2_PLACEMENT_3D('',#{at},#{z},#{x})")));
    let rims = [0, 1].map(|k| {
        let circle = add(format!("CIRCLE('',#{},{:?})", axes[k], 0.5 * wide));
        add(format!("EDGE_CURVE('',#{0},#{0},#{circle},.T.)", ends[k].1))
    });
    let mut ring = |edges: &[(usize, bool)]| {
        let uses: Vec<String> = (edges.iter())
            .map(|&(edge, with)| {
                let with = if with { 'T' } else { 'F' };
                format!(
                    "#{}",
                    add(format!("ORIENTED_EDGE('',*,*,#{edge},.{with}.)"))
                )
            })
            .collect();
        let ring = add(format!("EDGE_LOOP('',({}))", uses.join(",")));
        format!("#{}", add(format!("FACE_BOUND('',#{ring},.T.)")))
    };
    let mut bounds = Vec::new();
    let low_side = [3, 2, 1, 0].map(|k| (sides[0][k], false));
    bounds.push((ring(&low_side) + "," + &ring(&[(rims[0], true)]), 0));
    let high_side = [0, 1, 2, 3].map(|k| (sides[1][k], true));
    bounds.push((ring(&high_side) + "," + &ring(&[(rims[1], false)]), 1));
    for k in 0..4 {
        let next = (k + 1) % 4;
        let edges = [
            (sides[0][k], true),
            (posts[next], true),
            (sides[1][k], false),
            (posts[k], false),
        ];
        bounds.push((ring(&edges), 2 + k));
    }
    let wall = [
        (rims[0], false),
        (seam, true),
        (rims[1], true),
        (seam, false),
    ];
    bounds.push((ring(&wall), 6));
    let out = [back_y, x, y, back_x];
    let mut faces = Vec::new();
    for (bounds, kind) in bounds {
        let surface = match kind {
            0 | 1 => add(format!("PLANE('',#{})", axes[kind])),
            6 => add(format!(
                "CYLINDRICAL_SURFACE('',#{},{:?})",
                axes[0],
                0.5 * wide
            )),
            k => {
                let at = low[k - 2].0;
                let axes = add(format!("AXIS2_PLACEMENT_3D('',#{at},#{},#{z})", out[k - 2]));
                add(format!("PLANE('',#{axes})"))
            }
        };
        let with = if matches!(kind, 0 | 6) { 'F' } else { 'T' };
        let face = add(format!("ADVANCED_FACE('',({bounds}),#{surface},.{with}.)"));
        faces.push(format!("#{face}"));
    }
    let shell = add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
    let solid = add(format!("MANIFOLD_SOLID_BREP('',#{shell})"));
    add(format!("SHAPE_REPRESENTATION('',(#{solid}),$)"));
    format!(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
        lines.join("\n")
    )
}
