//! Paint as part of a model: painted, saved, read back; what the slice is
//! given of it; and what each edit of a part does to it, as the reference
//! decides (Model.cpp: `ModelVolume::split` starts each piece unpainted,
//! `ModelVolume::mirror` and a scale only change the volume's
//! transformation and keep it).

use std::path::{Path, PathBuf};

use edge_engine::{Bed, Model, PaintKind, Saving, selector};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

fn boxes(dir: &Path, name: &str, boxes: &[([f32; 3], [f32; 3])]) -> PathBuf {
    let soup = boxes
        .iter()
        .flat_map(|(at, size)| cuboid(*at, [at[0] + size[0], at[1] + size[1], at[2] + size[2]]));
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join(name);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    path
}

fn codes(list: &[(u32, &str)]) -> Vec<(u32, String)> {
    list.iter()
        .map(|(at, code)| (*at, (*code).to_owned()))
        .collect()
}

#[test]
fn paint_is_kept_saved_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(dir.path(), "cube.stl", &[([0.0; 3], [10.0, 10.0, 10.0])]);
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let before = model.objects()[0].shape().clone();
    let plate_before = model.stamp(None);

    // A seam on two triangles, an enforcer and a blocker split in four.
    let seam = codes(&[(0, "4"), (5, "80443")]);
    assert!(
        model
            .set_paint(Some(&BED), object, PaintKind::Seam, &[(part, seam.clone())])
            .unwrap()
    );
    let shape = model.objects()[0].shape().clone();
    assert_eq!(shape.parts()[0].paint_codes(PaintKind::Seam), seam);
    assert_eq!(shape.parts()[0].seam.as_ref().unwrap().len(), 4);
    // The slice is another; what is drawn is not.
    assert_ne!(model.stamp(None), plate_before);
    assert!(std::sync::Arc::ptr_eq(shape.look(), before.look()));
    // The same paint again changes nothing.
    assert!(
        !model
            .set_paint(Some(&BED), object, PaintKind::Seam, &[(part, seam.clone())])
            .unwrap()
    );

    // Colours change what is drawn.
    let colour = codes(&[(2, "8"), (3, "0C")]);
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Color,
            &[(part, colour.clone())],
        )
        .unwrap();
    let painted = model.objects()[0].shape().clone();
    assert!(!std::sync::Arc::ptr_eq(painted.look(), shape.look()));
    assert_eq!(
        painted.parts()[0]
            .paint
            .as_ref()
            .unwrap()
            .iter()
            .filter(|facet| facet.filament > 0)
            .count(),
        2
    );
    assert_eq!(model.place(None).unwrap().painted.len(), 1);

    // Supports and fuzzy skin are kept, and noted as not followed.
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(part, codes(&[(7, "4")]))],
        )
        .unwrap();
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::FuzzySkin,
            &[(part, codes(&[(7, "4"), (8, "4")]))],
        )
        .unwrap();
    // Fuzzy skin painted goes with it to the slice.
    let fuzzy = |model: &Model| -> usize {
        (model.place(None).unwrap().fuzzy_painted.iter())
            .flat_map(|object| &object.facets)
            .filter(|facet| facet.filament == 1)
            .count()
    };
    assert_eq!(fuzzy(&model), 2);
    // All of them on one triangle, in the reference's order.
    let file = dir.path().join("painted.3mf");
    model.save(&file, &Saving::None, Some(&BED)).unwrap();
    let back = Model::open(&file).unwrap();
    let part_back = &back.objects()[0].shape().parts()[0];
    for (kind, expected) in [
        (PaintKind::Seam, seam.clone()),
        (PaintKind::Color, colour.clone()),
        (PaintKind::Supports, codes(&[(7, "4")])),
        (PaintKind::FuzzySkin, codes(&[(7, "4"), (8, "4")])),
    ] {
        assert_eq!(part_back.paint_codes(kind), expected, "{kind:?}");
    }
    let text = {
        use std::io::Read;
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
        let at = (0..zip.len())
            .find(|&at| {
                zip.by_index(at)
                    .unwrap()
                    .name()
                    .unwrap()
                    .starts_with("3D/Objects/")
            })
            .unwrap();
        let mut text = String::new();
        zip.by_index(at).unwrap().read_to_string(&mut text).unwrap();
        text
    };
    assert!(
        text.contains(r#" paint_supports="4" paint_fuzzy_skin="4"/>"#),
        "{text}"
    );
    assert_eq!(fuzzy(&back), 2);

    // Erased, it is gone.
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(part, Vec::new())],
        )
        .unwrap();
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::FuzzySkin,
            &[(part, Vec::new())],
        )
        .unwrap();
    assert!(model.place(None).unwrap().fuzzy_painted.is_empty());
    assert!(!model.objects()[0].shape().parts()[0].has_paint(PaintKind::Supports));
}

#[test]
fn a_mirror_a_scale_and_a_split_do_to_paint_what_the_reference_does() {
    let dir = tempfile::tempdir().unwrap();
    // Two boxes apart in one mesh, so that its one part can be split.
    let path = boxes(
        dir.path(),
        "two.stl",
        &[
            ([0.0; 3], [10.0, 10.0, 10.0]),
            ([20.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
        ],
    );
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let paint = codes(&[(1, "4"), (13, "8")]);
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Seam,
            &[(part, paint.clone())],
        )
        .unwrap();

    // Mirrored, the copy keeps its paint on the same triangles.
    model.mirror(Some(&BED), &[copy], 0).unwrap();
    assert_eq!(
        model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Seam),
        paint
    );
    model.mirror_parts(Some(&BED), copy, &[part], 1).unwrap();
    assert_eq!(
        model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Seam),
        paint
    );
    // Scaled likewise.
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    let bigger = edge_engine::Transform::scaling(2.0).then(&scene);
    model.set_transforms(Some(&BED), &[(copy, bigger)]).unwrap();
    assert_eq!(
        model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Seam),
        paint
    );

    // Split to parts: each piece has its own triangles' (PaintTransfer.cpp
    // `SplitPainter`).
    let whole = model.objects()[0].shape().parts()[0].clone();
    model.split_to_parts(Some(&BED), object).unwrap();
    let on = |model: &Model| -> Vec<_> {
        (model.objects()[0].shape().parts().iter())
            .map(|piece| piece.paint_codes(PaintKind::Seam))
            .collect()
    };
    let pieces = on(&model);
    // The pieces' triangles are in another order: each painted one is
    // found by its corners.
    for (at, (triangle, code)) in [(1, "4"), (13, "8")].into_iter().enumerate() {
        let [(painted, text)] = pieces[at].as_slice() else {
            panic!("{:?}", pieces[at]);
        };
        assert_eq!(text, code);
        let piece = &model.objects()[0].shape().parts()[at];
        let corners = |part: &edge_3mf::Part, t: usize| {
            (part.mesh.triangle(t)).map(|p| part.transform.apply(p.map(f64::from)))
        };
        let now = corners(piece, *painted as usize);
        let then = corners(&whole, triangle);
        for (now, then) in now.iter().zip(&then) {
            assert!((0..3).all(|k| (now[k] - then[k]).abs() < 1e-4));
        }
    }
    let file = dir.path().join("split.3mf");
    model.save(&file, &Saving::None, Some(&BED)).unwrap();
    let back = Model::open(&file).unwrap();
    assert_eq!(on(&back), pieces);
}

#[test]
fn a_part_split_to_objects_keeps_its_paint() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "two.stl",
        &[
            ([0.0; 3], [10.0, 10.0, 10.0]),
            ([20.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
        ],
    );
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(Some(&BED), object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(parts[1], codes(&[(3, "8")]))],
        )
        .unwrap();
    // An object of several parts split to objects: each part whole, with
    // its paint (Model.cpp `ModelObject::split` assigns the facets).
    model.split_to_objects(Some(&BED), object).unwrap();
    assert_eq!(model.objects().len(), 2);
    assert!(
        model.objects()[0].shape().parts()[0]
            .paint_codes(PaintKind::Supports)
            .is_empty()
    );
    assert_eq!(
        model.objects()[1].shape().parts()[0].paint_codes(PaintKind::Supports),
        codes(&[(3, "8")])
    );
}

#[test]
fn a_selector_paints_what_the_model_keeps() {
    // The tools' way round: a selector loaded from the part, a stroke, its
    // codes given back.
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(dir.path(), "cube.stl", &[([0.0; 3], [10.0, 10.0, 10.0])]);
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let mesh = model.objects()[0].shape().parts()[0].mesh.clone();
    let mut s = selector::Selector::new(&mesh, selector::Topology::of(&mesh));
    let top = (0..mesh.triangles.len())
        .find(|&at| mesh.triangle(at).iter().all(|p| p[2] == 10.0))
        .unwrap();
    let cursor = selector::Cursor::new(
        selector::Shape::Sphere,
        [5.0, 5.0, 10.0],
        [5.0, 5.0, 10.0],
        [5.0, 5.0, 50.0],
        2.0,
        selector::Affine::IDENTITY,
        None,
    );
    s.select_patch(
        top,
        cursor,
        1,
        &selector::Affine::IDENTITY,
        true,
        0.0,
        false,
    );
    let painted = s.serialize();
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Seam,
            &[(part, painted.clone())],
        )
        .unwrap();
    assert_eq!(
        model.objects()[0].shape().parts()[0].paint_codes(PaintKind::Seam),
        painted
    );
}

/// How long painting takes on a large model: `EDGE_PAINT_BENCH=<project.3mf>
/// cargo test --release -p edge-engine --test paint -- --ignored --nocapture`.
/// What it printed on the Mac mini is in UI_PARITY.md, section 11.
#[test]
#[ignore]
fn timings_on_a_large_model() {
    use std::time::Instant;
    let Ok(path) = std::env::var("EDGE_PAINT_BENCH") else {
        return;
    };
    let model = Model::open(Path::new(&path)).unwrap();
    let object = model
        .objects()
        .iter()
        .max_by_key(|object| {
            object
                .shape()
                .parts()
                .iter()
                .map(|part| part.mesh.triangles.len())
                .sum::<usize>()
        })
        .unwrap();
    let part = &object.shape().parts()[0];
    let mesh = &part.mesh;
    println!(
        "{} triangles, {} vertices",
        mesh.triangles.len(),
        mesh.vertices.len()
    );
    let clock = Instant::now();
    let topology = selector::Topology::of(mesh);
    println!("topology: {:.1} ms", clock.elapsed().as_secs_f64() * 1e3);
    let clock = Instant::now();
    let tree = edge_engine::raycast::Tree::new(mesh);
    println!("tree: {:.1} ms", clock.elapsed().as_secs_f64() * 1e3);
    let clock = Instant::now();
    let mut s = selector::Selector::new(mesh, topology);
    println!("selector: {:.1} ms", clock.elapsed().as_secs_f64() * 1e3);
    let (low, high) = mesh.bounds().unwrap();
    let centre: [f64; 3] = std::array::from_fn(|i| f64::from(low[i] + high[i]) / 2.0);
    // Rays from the front at points across the middle, as a stroke.
    let steps = 400;
    let mut hits = Vec::new();
    let clock = Instant::now();
    for step in 0..steps {
        let x = f64::from(low[0])
            + (f64::from(high[0] - low[0])) * (0.2 + 0.6 * step as f64 / steps as f64);
        let origin = [x, f64::from(low[1]) - 100.0, centre[2]];
        if let Some(hit) = tree.hit(origin, [0.0, 1.0, 0.0], (0.0, f64::INFINITY), &|_| true) {
            hits.push(hit);
        }
    }
    let cast = clock.elapsed().as_secs_f64() * 1e3;
    println!(
        "{} rays, {} hits: {:.3} ms a ray",
        steps,
        hits.len(),
        cast / steps as f64
    );
    let eye = [
        centre[0] as f32,
        (f64::from(low[1]) - 300.0) as f32,
        centre[2] as f32,
    ];
    for (name, radius) in [("small", 1.0f32), ("large", 5.0)] {
        let mut s2 = s.clone();
        let clock = Instant::now();
        let mut worst = 0.0f64;
        for pair in hits.windows(2) {
            let one = Instant::now();
            let a = pair[0].point.map(|c| c as f32);
            let b = pair[1].point.map(|c| c as f32);
            let cursor = selector::Cursor::new(
                selector::Shape::Capsule2D,
                a,
                b,
                eye,
                radius,
                selector::Affine::IDENTITY,
                None,
            );
            s2.select_patch(
                pair[0].triangle,
                cursor,
                1,
                &selector::Affine::IDENTITY,
                true,
                0.0,
                false,
            );
            worst = worst.max(one.elapsed().as_secs_f64() * 1e3);
        }
        let total = clock.elapsed().as_secs_f64() * 1e3;
        println!(
            "stroke ({name}, radius {radius} mm): {:.3} ms a step, {worst:.2} ms at most; {} triangles touched",
            total / (hits.len() - 1) as f64,
            s2.take_changed().len()
        );
        let clock = Instant::now();
        let codes = s2.serialize();
        println!(
            "  serialize: {:.1} ms, {} codes",
            clock.elapsed().as_secs_f64() * 1e3,
            codes.len()
        );
    }
    // A smart fill of everything at 90 degrees, and putting it on.
    let clock = Instant::now();
    let hit = hits[hits.len() / 2];
    s.seed_fill(
        hit.point.map(|c| c as f32),
        hit.triangle,
        &selector::Affine::IDENTITY,
        None,
        30.0,
        0.0,
        true,
    );
    println!(
        "smart fill at 30 degrees: {:.1} ms",
        clock.elapsed().as_secs_f64() * 1e3
    );
    let clock = Instant::now();
    s.apply_fill(1);
    println!("  applied: {:.1} ms", clock.elapsed().as_secs_f64() * 1e3);
}

#[test]
fn supports_painted_through_the_model_are_what_the_slice_reads() {
    // Painted supports are read from the triangles' kept attributes
    // (`Part::support_paint`, for `regions`): paint made with
    // `Model::set_paint` must reach them, in the world where the copy
    // stands, and an erased part none.
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(dir.path(), "cube.stl", &[([0.0; 3], [10.0, 10.0, 10.0])]);
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    assert!(model.place(None).unwrap().own.is_empty());
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(part, codes(&[(0, "4"), (1, "8"), (2, "80443")]))],
        )
        .unwrap();
    let placed = model.place(None).unwrap();
    assert_eq!(
        placed.own.len(),
        1,
        "a painted object sets something for itself"
    );
    let paint = &placed.own[0].support_paint;
    // Two whole triangles and the three painted pieces of the third.
    assert_eq!(paint.len(), 5);
    let enforcers = paint
        .iter()
        .filter(|(_, kind)| *kind == edge_3mf::SeamPaint::Enforcer)
        .count();
    assert_eq!(enforcers, 3);
    // In the world: the copy stands in the middle of the bed.
    assert!(
        paint
            .iter()
            .all(|(corners, _)| corners.iter().all(|p| p[0] >= 90.0 && p[0] <= 110.0))
    );
    model
        .set_paint(
            Some(&BED),
            object,
            PaintKind::Supports,
            &[(part, Vec::new())],
        )
        .unwrap();
    assert!(model.place(None).unwrap().own.is_empty());
}

/// The filaments (from 1) that lay each feature named in a slice of a cube
/// with one side painted in filament 2, on a U1 whose process sets `set`.
fn printed_in(set: &str, features: [&str; 2]) -> [Vec<usize>; 2] {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [10.0, 10.0, 2.0])],
    );
    let mut model = Model::open(&path).unwrap();
    paint_far_side(&mut model, 0);
    laid_in(model.place(None).unwrap(), set, features)
}

/// Paints the side of an object that is furthest along X in filament 2.
fn paint_far_side(model: &mut Model, at: usize) {
    paint_far_side_with(model, at, PaintKind::Color, "8");
}

/// Paints that side with `code` of a kind of paint.
fn paint_far_side_with(model: &mut Model, at: usize, kind: PaintKind, code: &str) {
    let object = model.objects()[at].id();
    let shape = model.objects()[at].shape().clone();
    let mesh = &shape.parts()[0].mesh;
    let far = mesh.bounds().unwrap().1[0];
    let side: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
        .filter(|(_, corners)| (corners.iter()).all(|at| mesh.vertices[*at as usize][0] >= far))
        .map(|(at, _)| (at as u32, code.to_owned()))
        .collect();
    assert_eq!(side.len(), 2);
    let part = shape.part_ids()[0];
    model
        .set_paint(None, object, kind, &[(part, side)])
        .unwrap();
}

/// The filaments (from 1) that lay each feature named in a slice of a model
/// on a U1 with three filaments, whose process sets `set`.
fn laid_in(placed: edge_engine::Loaded, set: &str, features: [&str; 2]) -> [Vec<usize>; 2] {
    let laid = lines_in(placed, set);
    features.map(|name| {
        let tools: std::collections::BTreeSet<usize> = (laid.keys())
            .filter(|(feature, ..)| feature == name)
            .map(|(_, tool, _)| *tool)
            .collect();
        tools.into_iter().collect()
    })
}

/// How long each feature's lines are in a slice as [`laid_in`] makes it, in
/// mm: by the feature, the filament (from 1) and the layer (from 0).
fn lines_in(
    placed: edge_engine::Loaded,
    set: &str,
) -> std::collections::BTreeMap<(String, usize, usize), f64> {
    use edge_config::{Kind, Settings, Vendor};
    use edge_engine::{Chosen, Overrides, Unwatched};
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament; 3],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(placed, &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
    let (mut tool, mut feature, mut layer) = (0, "", 0);
    let mut at = [0.0_f64; 2];
    let mut laid = std::collections::BTreeMap::new();
    for line in gcode.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            feature = name.trim();
        } else if line == ";LAYER_CHANGE" {
            layer += 1;
        } else if let Some(Ok(to)) = line.strip_prefix('T').map(|to| to.trim().parse::<usize>()) {
            tool = to + 1;
        } else if line.starts_with("G0 ") || line.starts_with("G1 ") {
            let axis = |name: char| -> Option<f64> {
                (line.split(' ')).find_map(|word| word.strip_prefix(name)?.parse().ok())
            };
            let to = [axis('X').unwrap_or(at[0]), axis('Y').unwrap_or(at[1])];
            let long = (to[0] - at[0]).hypot(to[1] - at[1]);
            at = to;
            // The start G-code's own lines are of no layer.
            if long > 0.0 && layer > 0 && axis('E').is_some_and(|e| e > 0.0) {
                *laid
                    .entry((feature.to_owned(), tool, layer - 1))
                    .or_insert(0.0) += long;
            }
        }
    }
    laid
}

/// A part 14 mm high has no layer whose middle is there, though a taller one
/// beside it has (`generate_object_layers`): paint on its top goes as deep
/// as without that one. With layers of 0.32 mm on a first of 0.4 mm that
/// middle comes out a rounding below 14 mm.
#[test]
fn a_painted_top_is_as_deep_beside_a_taller_part() {
    let dir = tempfile::tempdir().unwrap();
    let laid = |more: &[([f32; 3], [f32; 3])]| {
        let mut all = vec![([125.0, 125.0, 0.0], [10.0, 10.0, 14.0])];
        all.extend(more);
        let path = boxes(dir.path(), "blocks.stl", &all);
        let mut model = Model::open(&path).unwrap();
        if !more.is_empty() {
            let object = model.objects()[0].id();
            model.split_to_objects(None, object).unwrap();
        }
        let (object, shape) = (model.objects()[0].id(), model.objects()[0].shape().clone());
        let mesh = &shape.parts()[0].mesh;
        let top = mesh.bounds().unwrap().1[2];
        let painted: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
            .filter(|(_, corners)| {
                corners
                    .iter()
                    .all(|at| mesh.vertices[*at as usize][2] >= top)
            })
            .map(|(at, _)| (at as u32, "8".to_owned()))
            .collect();
        assert_eq!(painted.len(), 2);
        let part = shape.part_ids()[0];
        (model.set_paint(None, object, PaintKind::Color, &[(part, painted)])).unwrap();
        let mut lines = lines_in(
            model.place(None).unwrap(),
            r#"{"layer_height": "0.32", "initial_layer_print_height": "0.4"}"#,
        );
        lines.retain(|(feature, tool, _), _| *tool == 2 && feature != "Prime tower");
        // To a hundredth of a millimetre.
        (lines.into_iter())
            .map(|(at, long)| (at, (long * 100.0).round() as i64))
            .collect::<Vec<_>>()
    };
    let alone = laid(&[]);
    assert!(
        alone
            .iter()
            .any(|((feature, ..), _)| feature == "Top surface")
    );
    assert_eq!(laid(&[([152.0, 125.0, 0.0], [10.0, 10.0, 16.0])]), alone);
}

/// PrintApply.cpp `paint_surface_filaments`, with the filaments named by the
/// process and the model given none.
#[test]
fn paint_is_on_walls_the_process_names_a_filament_for() {
    assert_eq!(
        printed_in(
            r#"{"outer_wall_filament": "3"}"#,
            ["Outer wall", "Inner wall"]
        ),
        [vec![2, 3], vec![1, 2]]
    );
    assert_eq!(
        printed_in(r#"{"wall_filament": "3"}"#, ["Outer wall", "Inner wall"]),
        [vec![2, 3], vec![2, 3]]
    );
}

/// "Override paint" on a modifier is for the filament it names: with none
/// it leaves the paint as it is, as in the reference (PrintObject.cpp
/// `region_config_from_model_volume`). The reference's own test project: a
/// cube with colour on it, and a modifier in filament 1.
#[test]
fn a_modifier_overrides_paint_only_with_a_filament_of_its_own() {
    let laid = |name: &str, change: &dyn Fn(&mut Model, u64, u64)| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data")
            .join(name);
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        let modifier = model.objects()[0].shape().part_ids()[1];
        change(&mut model, object, modifier);
        lines_in(model.place(None).unwrap(), "{}")
    };
    let bare = |model: &mut Model, object: u64, modifier: u64| {
        model
            .set_part_filament(None, object, &[modifier], None)
            .unwrap();
    };
    let as_it_is = |_: &mut Model, _: u64, _: u64| {};
    let painted = laid("override_paint_off.3mf", &bare);
    assert_eq!(laid("override_paint_on.3mf", &bare), painted);
    assert_ne!(laid("override_paint_on.3mf", &as_it_is), painted);
}

/// Paint is its part's alone (PrintApply.cpp
/// `mm_paint_applies_to_parent_region`): a part painted all over prints as
/// one in that filament does, and takes nothing of a plain part it stands in,
/// though the corner where the two outlines meet is as near to one as to the
/// other.
#[test]
fn paint_on_one_part_takes_nothing_of_another() {
    let dir = tempfile::tempdir().unwrap();
    let laid = |change: &dyn Fn(&mut Model, u64, u64)| {
        let path = boxes(
            dir.path(),
            "two.stl",
            &[
                ([125.0, 125.0, 0.0], [20.0, 20.0, 2.0]),
                ([144.0, 130.0, 0.0], [11.0, 10.0, 2.0]),
            ],
        );
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        model.split_to_parts(None, object).unwrap();
        let parts = model.objects()[0].shape().part_ids().to_vec();
        assert_eq!(parts.len(), 2);
        // Of another filament than the plain one, or the two are one region,
        // which paint on either takes from.
        model
            .set_part_filament(None, object, &[parts[1]], Some(3))
            .unwrap();
        change(&mut model, object, parts[1]);
        lines_in(model.place(None).unwrap(), "{}")
    };
    let given = laid(&|model, object, part| {
        model
            .set_part_filament(None, object, &[part], Some(2))
            .unwrap();
    });
    let painted = laid(&|model, object, part| {
        let triangles = model.objects()[0].shape().parts()[1].mesh.triangles.len() as u32;
        let all = (0..triangles).map(|at| (at, "8".to_owned())).collect();
        model
            .set_paint(None, object, PaintKind::Color, &[(part, all)])
            .unwrap();
    });
    let parts = |laid: &std::collections::BTreeMap<(String, usize, usize), f64>| {
        (laid.iter())
            .filter(|((feature, ..), _)| feature != "Prime tower")
            .map(|((feature, tool, _), long)| (feature.clone(), *tool, *long))
            .fold(std::collections::BTreeMap::new(), |mut all, next| {
                *all.entry((next.0, next.1)).or_insert(0.0) += next.2;
                all
            })
    };
    let (given, painted) = (parts(&given), parts(&painted));
    assert!(given.keys().eq(painted.keys()));
    for (what, long) in &given {
        let other = painted[what];
        assert!(
            (long - other).abs() < 0.005 * long,
            "{what:?}: {long} and {other}"
        );
    }
}

/// What is painted on an object goes over its own filaments, not those of
/// whichever object the plate has first.
#[test]
fn an_objects_own_outer_wall_filament_is_painted_over_beside_another() {
    let dir = tempfile::tempdir().unwrap();
    for named in [0, 1] {
        let path = boxes(
            dir.path(),
            "two.stl",
            &[
                ([110.0, 125.0, 0.0], [10.0, 10.0, 2.0]),
                ([140.0, 125.0, 0.0], [10.0, 10.0, 2.0]),
            ],
        );
        let mut model = Model::open(&path).unwrap();
        let both = model.objects()[0].id();
        model.split_to_objects(None, both).unwrap();
        let id = model.objects()[named].id();
        let own = [("outer_wall_filament".to_owned(), Some("3".to_owned()))];
        model.set_object_settings(None, id, &own).unwrap();
        paint_far_side(&mut model, named);
        // Filament 1 lays the other object's; the paint is on this one's.
        assert_eq!(
            laid_in(
                model.place(None).unwrap(),
                "{}",
                ["Outer wall", "Inner wall"]
            ),
            [vec![1, 2, 3], vec![1, 2]],
            "object {named}"
        );
        // Painted is the other one: its outer wall takes the paint.
        let mut model = Model::open(&path).unwrap();
        let both = model.objects()[0].id();
        model.split_to_objects(None, both).unwrap();
        let id = model.objects()[named].id();
        model.set_object_settings(None, id, &own).unwrap();
        paint_far_side(&mut model, 1 - named);
        assert_eq!(
            laid_in(
                model.place(None).unwrap(),
                "{}",
                ["Outer wall", "Inner wall"]
            ),
            [vec![1, 2, 3], vec![1, 2]],
            "beside object {named}"
        );
    }
}

/// A model that slicing moves to the middle of the bed takes its paint
/// along: here one read from beside it, without settings of its own.
#[test]
fn paint_goes_to_the_middle_of_the_bed_with_its_model() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(dir.path(), "cube.stl", &[([0.0; 3], [10.0, 10.0, 2.0])]);
    let mut model = Model::open(&path).unwrap();
    paint_far_side(&mut model, 0);
    let mut placed = model.place(None).unwrap();
    placed.placed = false;
    assert_eq!(
        laid_in(placed, "{}", ["Outer wall", "Inner wall"]),
        [vec![1, 2], vec![1, 2]]
    );
}

/// Every kind of paint stands on its object on each plate, wherever the
/// plate lies in the project.
#[test]
fn paint_is_on_its_object_on_every_plate() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(dir.path(), "cube.stl", &[([0.0; 3], [10.0, 10.0, 10.0])]);
    let mut model = Model::open(&path).unwrap();
    model.add_plate(Some(&BED)).unwrap();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let whole = codes(&[(0, "4"), (1, "8"), (2, "4"), (3, "8")]);
    for kind in [PaintKind::Color, PaintKind::Seam, PaintKind::Supports] {
        model
            .set_paint(Some(&BED), object, kind, &[(part, whole.clone())])
            .unwrap();
    }
    let (copy, _) = model.duplicate_plate(Some(&BED), 1).unwrap();
    let saved = dir.path().join("plates.3mf");
    let bed = r#"{"printable_area": ["0x0", "200x0", "200x200", "0x200"]}"#;
    let saving = Saving::Settings {
        settings: edge_config::Settings::from_json(bed).unwrap(),
        presets: false,
    };
    model.save(&saved, &saving, Some(&BED)).unwrap();
    let opened = Model::open(&saved).unwrap();
    let places = |plate: u32| {
        [
            model.place(Some(plate)),
            opened.place(Some(plate)),
            edge_engine::open(&saved, Some(plate)).unwrap().place(),
        ]
        .map(|placed| (plate, placed))
    };
    for (plate, placed) in [copy, 1].into_iter().flat_map(places) {
        let placed = placed.unwrap();
        let (low, high) = placed.objects[0].bounds().unwrap();
        assert!(low[0] >= 0.0 && high[0] <= 200.0, "{low:?} {high:?}");
        let on = |corner: &[f32; 3]| {
            (0..3).all(|k| (low[k] - 1e-3..=high[k] + 1e-3).contains(&corner[k]))
        };
        let supports = &placed.own[0].support_paint;
        let seams = [&placed.parts[0].enforcers, &placed.parts[0].blockers];
        let coloured = &placed.painted[0].facets;
        assert_eq!([supports.len(), seams[0].len(), seams[1].len()], [4, 2, 2]);
        for (what, corners) in [
            (
                "supports",
                supports.iter().map(|(at, _)| at).collect::<Vec<_>>(),
            ),
            ("seams", seams.into_iter().flatten().collect()),
            (
                "colour",
                coloured.iter().map(|facet| &facet.corners).collect(),
            ),
        ] {
            let there = corners.into_iter().flatten().all(on);
            assert!(there, "{what} on plate {plate}");
        }
    }
}

/// Colour painted on an object prints with what the object sets: as it does
/// with the same settings in the process (PrintApply.cpp, a painted region
/// is made of the region it is painted over).
#[test]
fn paint_takes_the_settings_of_the_object_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [12.0, 12.0, 3.0])],
    );
    let painted = |own: &[(&str, &str)]| {
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        let own: Vec<_> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(None, object, &own).unwrap();
        paint_far_side(&mut model, 0);
        model.place(None).unwrap()
    };
    let set = r#"{"wall_loops": "4", "sparse_infill_density": "50%"}"#;
    let by_object = lines_in(
        painted(&[("wall_loops", "4"), ("sparse_infill_density", "50%")]),
        "{}",
    );
    assert_eq!(by_object, lines_in(painted(&[]), set));
    let inner = |laid: &std::collections::BTreeMap<(String, usize, usize), f64>| -> f64 {
        (laid.iter())
            .filter(|((feature, tool, _), _)| feature == "Inner wall" && *tool == 2)
            .map(|(_, long)| long)
            .sum()
    };
    let plain = lines_in(painted(&[]), "{}");
    assert!(inner(&by_object) > 1.5 * inner(&plain));
}

/// PrintObject.cpp `discover_vertical_shells` goes object by object: the
/// walls of what stands beside a painted object make no more of it solid.
#[test]
fn the_shell_of_a_painted_object_goes_by_its_own_walls() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "two.stl",
        &[
            ([100.0, 125.0, 0.0], [20.0, 20.0, 4.0]),
            ([140.0, 125.0, 0.0], [10.0, 10.0, 4.0]),
        ],
    );
    // What the painted one, in filaments 1 and 2, is laid with beside one
    // with `walls` in filament 3.
    let beside = |walls: &str| {
        let mut model = Model::open(&path).unwrap();
        let both = model.objects()[0].id();
        model.split_to_objects(None, both).unwrap();
        let ids = [0, 1].map(|at| model.objects()[at].id());
        for (at, (walls, filament)) in [("1", 1), (walls, 3)].into_iter().enumerate() {
            let own = [("wall_loops".to_owned(), Some(walls.to_owned()))];
            model.set_object_settings(None, ids[at], &own).unwrap();
            let parts = model.objects()[at].shape().part_ids().to_vec();
            (model.set_part_filament(None, ids[at], &parts, Some(filament))).unwrap();
        }
        let shape = model.objects()[0].shape().clone();
        let mesh = &shape.parts()[0].mesh;
        let top: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
            .filter(|(_, corners)| (corners.iter()).all(|at| mesh.vertices[*at as usize][2] >= 4.0))
            .map(|(at, _)| (at as u32, "8".to_owned()))
            .collect();
        assert_eq!(top.len(), 2);
        let part = shape.part_ids()[0];
        model
            .set_paint(None, ids[0], PaintKind::Color, &[(part, top)])
            .unwrap();
        let mut laid = lines_in(model.place(None).unwrap(), "{}");
        laid.retain(|(feature, tool, _), _| *tool <= 2 && feature != "Prime tower");
        assert!(laid.keys().any(|(_, tool, _)| *tool == 2));
        laid
    };
    assert_eq!(beside("1"), beside("4"));
}

/// MultiMaterialSegmentation.cpp `compute_layer_color_stat`: a colour
/// painted on a top goes as many layers down as
/// `top_color_penetration_layers` says, whatever the shell, and with 0 as
/// many as the shell has.
#[test]
fn colour_on_a_top_goes_as_deep_as_it_is_set_to() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "slab.stl",
        &[([125.0, 125.0, 0.0], [20.0, 20.0, 3.0])],
    );
    let layers = |own: &[(&str, &str)], set: &str| {
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        let own: Vec<_> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(None, object, &own).unwrap();
        let shape = model.objects()[0].shape().clone();
        let mesh = &shape.parts()[0].mesh;
        let top: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
            .filter(|(_, corners)| {
                corners
                    .iter()
                    .all(|at| mesh.vertices[*at as usize][2] >= 3.0)
            })
            .map(|(at, _)| (at as u32, "8".to_owned()))
            .collect();
        let part = shape.part_ids()[0];
        model
            .set_paint(None, object, PaintKind::Color, &[(part, top)])
            .unwrap();
        let found: std::collections::BTreeSet<usize> = (lines_in(model.place(None).unwrap(), set)
            .keys())
        .filter(|(feature, tool, _)| *tool == 2 && feature != "Prime tower")
        .map(|(_, _, layer)| *layer)
        .collect();
        found.into_iter().collect::<Vec<_>>()
    };
    let shell = r#"{"top_shell_layers": "5", "top_shell_thickness": "0"}"#;
    assert_eq!(layers(&[], shell), [10, 11, 12, 13, 14]);
    let three = r#"{"top_shell_layers": "5", "top_shell_thickness": "0",
        "top_color_penetration_layers": "3"}"#;
    assert_eq!(layers(&[], three), [12, 13, 14]);
    // An object's own, deeper than its shell.
    assert_eq!(
        layers(&[("top_color_penetration_layers", "8")], shell),
        [7, 8, 9, 10, 11, 12, 13, 14]
    );
}

/// PrintApply.cpp `fuzzy_skin_painted_regions`, FuzzySkin.cpp
/// `apply_fuzzy_skin`: the outer wall is rough along the side fuzzy skin is
/// painted on, whatever `fuzzy_skin` says but `disabled_fuzzy`, and every
/// other line is as it was. A modifier that asks for it roughens the wall
/// inside it and parts no walls.
#[test]
fn fuzzy_skin_painted_on_a_side_roughens_the_wall_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [20.0, 20.0, 3.0])],
    );
    let plain = Model::open(&path).unwrap();
    let mut painted = plain.clone();
    paint_far_side_with(&mut painted, 0, PaintKind::FuzzySkin, "4");
    let laid = |model: &Model, set: &str| {
        let laid = lines_in(model.place(None).unwrap(), set);
        let long = |name: &str| laid.get(&(name.to_owned(), 1, 7)).copied().unwrap_or(0.0);
        (long("Outer wall"), long("Inner wall"))
    };
    let same = |a: f64, b: f64| (a - b).abs() < 0.05;
    let (smooth, behind) = laid(&plain, "{}");
    let (all_over, _) = laid(&plain, r#"{"fuzzy_skin": "external"}"#);
    let (side, behind_side) = laid(&painted, "{}");
    // One side of four.
    let share = (side - smooth) / (all_over - smooth);
    assert!((0.15..0.35).contains(&share), "{smooth} {side} {all_over}");
    assert!(same(behind, behind_side), "{behind} {behind_side}");
    let (off, _) = laid(&painted, r#"{"fuzzy_skin": "disabled_fuzzy"}"#);
    assert!(same(off, smooth), "{off} {smooth}");

    let mut modified = plain.clone();
    let object = modified.objects()[0].id();
    // A box over the right half of it and past its sides.
    let (within, half) = {
        let cube = &modified.objects()[0].shape().parts()[0];
        let (low, high) = cube.mesh.bounds().unwrap();
        let from = [(low[0] + high[0]) / 2.0, low[1] - 1.0, low[2]];
        let to = [high[0] + 1.0, high[1] + 1.0, high[2]];
        (cube.transform, Mesh::from_triangle_soup(cuboid(from, to)))
    };
    let part = modified
        .add_part(
            None,
            object,
            edge_engine::NewPart {
                name: "rough".to_owned(),
                kind: edge_engine::PartKind::Modifier,
                mesh: half,
                transform: within,
            },
        )
        .unwrap();
    modified
        .set_part_settings(
            None,
            object,
            part,
            &[("fuzzy_skin".to_owned(), Some("external".to_owned()))],
        )
        .unwrap();
    let (some, behind_some) = laid(&modified, "{}");
    assert!(some > smooth + 0.2, "{some} {smooth}");
    assert!(some < all_over, "{some} {all_over}");
    assert!(same(behind, behind_some), "{behind} {behind_some}");
}

/// What is painted on a part grows with it where the part is made larger by
/// what its plastic shrinks (`crate::shrinkage`), whatever kind it is.
#[test]
fn paint_of_every_kind_is_on_a_part_made_larger() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [20.0, 20.0, 3.0])],
    );
    let plain = Model::open(&path).unwrap();
    // Twice as wide and twice as tall: the 23rd layer is above the part as
    // it was, its far side 10 mm further out.
    let twice = r#"{"filament_shrink": ["50%", "50%", "50%"],
        "filament_shrinkage_compensation_z": ["50%", "50%", "50%"]}"#;
    let laid = |model: &Model, tool: usize| {
        let laid = lines_in(model.place(None).unwrap(), twice);
        let long = laid.get(&("Outer wall".to_owned(), tool, 22)).copied();
        long.unwrap_or(0.0)
    };
    let smooth = laid(&plain, 1);
    assert!((155.0..161.0).contains(&smooth), "{smooth}");
    let mut fuzzy = plain.clone();
    paint_far_side_with(&mut fuzzy, 0, PaintKind::FuzzySkin, "4");
    let rough = laid(&fuzzy, 1);
    assert!(rough > smooth + 1.0, "{rough} {smooth}");
    let mut coloured = plain.clone();
    paint_far_side(&mut coloured, 0);
    let side = laid(&coloured, 2);
    // As much as on a part that is as large to begin with.
    let path = boxes(
        dir.path(),
        "large.stl",
        &[([115.0, 115.0, 0.0], [40.0, 40.0, 6.0])],
    );
    let mut large = Model::open(&path).unwrap();
    paint_far_side(&mut large, 0);
    let there = lines_in(large.place(None).unwrap(), "{}");
    let there = there[&("Outer wall".to_owned(), 2, 22)];
    assert!((side - there).abs() < 0.5, "{side} {there}");
}

/// MultiMaterialSegmentation.cpp `multi_material_segmentation_by_painting`:
/// a depth counted in walls goes by the widest walls any region of the
/// object has, also where that region is not: here a height range above.
#[test]
fn a_depth_in_walls_goes_by_the_widest_walls_of_the_object() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [16.0, 16.0, 3.0])],
    );
    let set = r#"{"paint_depth_mode": "walls", "paint_depth_walls": "3"}"#;
    let painted = |ranges: &[edge_engine::LayerRange]| -> f64 {
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        model
            .set_height_ranges(None, object, ranges.to_vec())
            .unwrap();
        paint_far_side(&mut model, 0);
        (lines_in(model.place(None).unwrap(), set).iter())
            .filter(|((feature, tool, layer), _)| {
                *tool == 2 && (6..9).contains(layer) && feature != "Prime tower"
            })
            .map(|(_, long)| long)
            .sum()
    };
    let wide = [
        ("outer_wall_line_width", "0.6"),
        ("inner_wall_line_width", "0.7"),
    ];
    let above = edge_engine::LayerRange {
        min_z: 2.6,
        max_z: 3.0,
        settings: (wide.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    };
    let (plain, by_widest) = (painted(&[]), painted(&[above]));
    assert!(by_widest > 1.2 * plain, "{by_widest} {plain}");
}

/// InterlockingGenerator.cpp: painted colour is keyed into what it is
/// painted on by beams, on the object that asks for them alone and away
/// from its bottom and top.
#[test]
fn painted_colour_is_keyed_by_beams_where_an_object_asks_for_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = boxes(
        dir.path(),
        "cube.stl",
        &[([125.0, 125.0, 0.0], [20.0, 20.0, 4.0])],
    );
    let walls = |own: &[(&str, &str)], set: &str| -> Vec<f64> {
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        let own: Vec<_> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(None, object, &own).unwrap();
        paint_far_side(&mut model, 0);
        let mut by_layer = vec![0.0; 20];
        for ((feature, tool, layer), long) in lines_in(model.place(None).unwrap(), set) {
            if feature == "Outer wall" && tool == 2 {
                by_layer[layer] += long;
            }
        }
        by_layer
    };
    let plain = walls(&[], "{}");
    let own = walls(&[("interlocking_beam", "1")], "{}");
    assert_eq!(own, walls(&[], r#"{"interlocking_beam": "1"}"#));
    for layer in [0, 1, 18, 19] {
        assert!((own[layer] - plain[layer]).abs() < 0.5, "layer {layer}");
    }
    assert!(own[9] > 1.3 * plain[9], "{} {}", own[9], plain[9]);
}
