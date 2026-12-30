//! What was sprayed with the Airbrush, and painted, stays on a part that is
//! cut, simplified, booleaned, split or printed at another size
//! (Airbrush/AirbrushBake.cpp `airbrush_carry_field` and its callers,
//! tests/libslic3r/test_airbrush_p3.cpp "the field follows mesh edits and
//! scaling").

use std::{path::Path, sync::Arc};

use edge_3mf::Part;
use edge_engine::curved::Sheet;
use edge_engine::edited::{Grow, Looks};
use edge_engine::measure::{Pick, Surfaces, Take};
use edge_engine::{
    Bed, BooleanOp, CutOptions, Groove, Model, NewPart, PaintKind, PartKind, Saving, Sprayed,
    Transform,
};
use edge_mesh::{
    Mesh,
    airbrush::{Codes, Dab, Field, Params, Stroke, Surface, bake, touched_up},
    primitives::cuboid,
    raycast::Tree,
    selector::code,
};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

/// A cube of 20 mm sprayed with filament 3 round the middle of its front,
/// in a project of three filaments.
fn sprayed(dir: &Path) -> Model {
    let path = dir.join("cube.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    for colour in ["#E02020", "#2020E0"] {
        model
            .add_filament(None, colour, &Default::default())
            .unwrap();
    }
    let object = model.objects()[0].id();
    model.rename(Some(&BED), object, "cube").unwrap();
    spray(&mut model, 0, 0);
    model
}

/// Sprays the front of a part of an object.
fn spray(model: &mut Model, object: usize, part: usize) {
    let shape = model.objects()[object].shape();
    let (id, mesh) = (shape.part_ids()[part], shape.parts()[part].mesh.clone());
    let (low, high) = mesh.bounds().unwrap();
    let mut field = Field::default();
    let mut stroke = Stroke::new(field.slot(3));
    let surface = Surface::new(mesh.clone(), Arc::new(Tree::new(&mesh)));
    let dab = Dab {
        at: [(low[0] + high[0]) / 2.0, low[1], (low[2] + high[2]) / 2.0],
        radius: 7.0,
        hardness: 0.5,
        flow: 0.4,
        facing: [0.0, -1.0, 0.0],
    };
    for _ in 0..5 {
        field.dab(&surface, &mut stroke, &dab);
    }
    field.attach(&mesh);
    let params = Params::default();
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    field.set_params(&params);
    field.record = baked.record;
    let sprayed = Sprayed {
        part: id,
        codes: baked.paint,
        field: Some(Arc::new(field)),
    };
    let object = model.objects()[object].id();
    model.set_airbrush(Some(&BED), object, &[sprayed]).unwrap();
}

/// How much of a part, as it is in its object, is painted in `state`.
fn area(part: &Part, kind: PaintKind, state: u8) -> f64 {
    let place = |p: [f32; 3]| part.transform.apply(p.map(f64::from));
    let mut sum = 0.0;
    for (at, text) in part.paint_codes(kind) {
        for (corners, of) in code::pieces(&text, part.mesh.triangle(at as usize)).unwrap() {
            if of == state {
                let [a, b, c] = corners.map(place);
                let u: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
                let v: [f64; 3] = std::array::from_fn(|k| c[k] - a[k]);
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                sum += 0.5 * n.iter().map(|c| c * c).sum::<f64>().sqrt();
            }
        }
    }
    sum
}

fn coloured(part: &Part) -> f64 {
    area(part, PaintKind::Color, 3)
}

fn part(model: &Model, object: usize, part: usize) -> &Part {
    &model.objects()[object].shape().parts()[part]
}

/// That a part has a field its paint is of, to be sprayed on.
fn in_step(part: &Part) -> Arc<Field> {
    let field = part.airbrush().expect("what was sprayed is kept").clone();
    let codes: Codes = part.paint_codes(PaintKind::Color);
    assert_eq!(field.record.facets as usize, part.mesh.triangles.len());
    assert!(!touched_up(&field, &part.mesh, &codes));
    field
}

fn close(got: f64, want: f64, off: f64) {
    assert!((got / want - 1.0).abs() < off, "{got}, not {want}");
}

fn turned(degrees: f64, size: f64, at: [f64; 3]) -> Transform {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Transform {
        rows: [
            [size * cos, size * sin, 0.0],
            [-size * sin, size * cos, 0.0],
            [0.0, 0.0, size],
            at,
        ],
    }
}

fn level(z: f64) -> Transform {
    Transform::translation([135.0, 135.0, z])
}

#[test]
fn both_halves_of_a_cut_can_be_sprayed_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let full = coloured(part(&model, 0, 0));
    assert!(full > 60.0, "{full}");
    let copy = model.objects()[0].copies()[0].id();
    let before = model.clone();
    // As it stands, then turned and larger: the halves have that in their
    // meshes.
    for (degrees, size) in [(0.0, 1.0), (30.0, 1.5)] {
        model = before.clone();
        let at = [135.0, 135.0, 10.0 * size];
        model
            .set_transforms(Some(&BED), &[(copy, turned(degrees, size, at))])
            .unwrap();
        // The grain is a length as printed.
        let field = in_step(part(&model, 0, 0));
        assert!((f64::from(field.params().unwrap().scale) - size).abs() < 1e-5);
        model
            .cut(
                Some(&BED),
                copy,
                &level(10.0 * size),
                &CutOptions::default(),
            )
            .unwrap();
        assert_eq!(model.objects().len(), 2);
        let halves = [0, 1].map(|at| part(&model, at, 0));
        for half in halves {
            let field = in_step(half);
            assert_eq!(field.slots(), [3]);
            assert_eq!(field.params().unwrap().scale, 1.0);
            close(coloured(half), full * size * size / 2.0, 0.08);
        }
        let path = dir.path().join("halves.3mf");
        model.save(&path, &Saving::None, Some(&BED)).unwrap();
        let back = Model::open(&path).unwrap();
        for at in [0, 1] {
            let (now, then) = (part(&back, at, 0), part(&model, at, 0));
            assert_eq!(now.airbrush(), then.airbrush());
            let kind = PaintKind::Color;
            assert_eq!(now.paint_codes(kind), then.paint_codes(kind));
        }
    }
}

#[test]
fn a_half_off_the_spray_has_none_and_paint_under_and_over_it_stays() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    // The whole of one of the front's triangles painted over by hand, and
    // another side for supports.
    let held = part(&model, 0, 0).clone();
    let front = (0..held.mesh.triangles.len())
        .find(|t| {
            let low = held.mesh.bounds().unwrap().0[1];
            held.mesh.triangle(*t).iter().all(|p| p[1] == low)
        })
        .unwrap() as u32;
    let mut codes = held.paint_codes(PaintKind::Color);
    codes.retain(|(t, _)| *t != front);
    codes.push((front, code::write(&[code::Node::Leaf(2)])));
    codes.sort_unstable();
    let id = model.objects()[0].shape().part_ids()[0];
    model
        .set_paint(Some(&BED), object, PaintKind::Color, &[(id, codes)])
        .unwrap();
    let supports: Codes = (0..12).map(|t| (t, "4".to_owned())).collect();
    model
        .set_paint(Some(&BED), object, PaintKind::Supports, &[(id, supports)])
        .unwrap();
    let whole = coloured(part(&model, 0, 0));
    let mut cut = model.clone();
    cut.cut(Some(&BED), copy, &level(10.0), &CutOptions::default())
        .unwrap();
    let halves = [0, 1].map(|at| part(&cut, at, 0));
    let sum = |kind, state| {
        halves
            .iter()
            .map(|half| area(half, kind, state))
            .sum::<f64>()
    };
    close(sum(PaintKind::Color, 2), 200.0, 0.02);
    close(sum(PaintKind::Color, 3), whole, 0.08);
    // The caps are plain.
    close(sum(PaintKind::Supports, 1), 2400.0, 1e-3);
    for half in halves {
        let codes = half.paint_codes(PaintKind::Color);
        assert!(touched_up(half.airbrush().unwrap(), &half.mesh, &codes));
    }
    // Cut over the spray.
    model
        .cut(Some(&BED), copy, &level(18.5), &CutOptions::default())
        .unwrap();
    let fields = [0, 1].map(|at| part(&model, at, 0).airbrush().is_some());
    assert_eq!(fields, [false, true]);
}

/// Every triangle cut in four, `times` over.
fn finer(mesh: &Mesh, times: u32) -> Mesh {
    let mut soup: Vec<_> = (0..mesh.triangles.len())
        .map(|t| mesh.triangle(t))
        .collect();
    for _ in 0..times {
        soup = (soup.into_iter())
            .flat_map(|[a, b, c]| {
                let mid = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    Mesh::from_triangle_soup(soup)
}

#[test]
fn a_simplified_part_and_the_others_of_its_object_keep_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let id = model.objects()[0].shape().part_ids()[0];
    let other = model
        .add_part(
            Some(&BED),
            object,
            NewPart {
                name: "B".into(),
                kind: PartKind::Normal,
                mesh: Mesh::from_triangle_soup(cuboid([0.0; 3], [5.0; 3])),
                transform: Transform::translation([30.0, 0.0, 0.0]),
            },
        )
        .unwrap();
    let ten: Codes = (0..10).map(|t| (t, "8".to_owned())).collect();
    for part in [id, other] {
        model
            .set_paint(Some(&BED), object, PaintKind::Seam, &[(part, ten.clone())])
            .unwrap();
    }
    let before = part(&model, 0, 0).clone();
    let mesh = finer(&before.mesh, 3);
    let lost = model
        .set_part_mesh(Some(&BED), object, id, mesh, Default::default())
        .unwrap();
    assert!(!lost);
    let after = part(&model, 0, 0);
    assert_eq!(in_step(after).len(), before.airbrush().unwrap().len());
    close(coloured(after), coloured(&before), 0.05);
    let seam = |part: &Part| area(part, PaintKind::Seam, 2);
    close(seam(after), 2000.0, 0.01);
    assert_eq!(part(&model, 0, 1).paint_codes(PaintKind::Seam), ten);
}

#[test]
fn a_boolean_is_painted_from_both_its_parts() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let a = model.objects()[0].shape().part_ids()[0];
    let low = part(&model, 0, 0).mesh.bounds().unwrap().0.map(f64::from);
    let transform = part(&model, 0, 0).transform;
    let low = transform.apply(low);
    let b = model
        .add_part(
            Some(&BED),
            object,
            NewPart {
                name: "B".into(),
                kind: PartKind::Normal,
                mesh: Mesh::from_triangle_soup(cuboid([0.0; 3], [10.0, 20.0, 20.0])),
                transform: Transform::translation([low[0] + 10.0, low[1] - 5.0, low[2]]),
            },
        )
        .unwrap();
    model
        .set_part_filament(Some(&BED), object, &[b], Some(2))
        .unwrap();
    let full = coloured(part(&model, 0, 0));
    for (op, second) in [
        // B less what is in A: five faces less the back 15 mm of two.
        (
            BooleanOp::Union,
            2.0 * 10.0 * 5.0 + 200.0 + 2.0 * 5.0 * 20.0,
        ),
        (BooleanOp::Difference, 0.0),
    ] {
        let mut model = model.clone();
        model
            .mesh_boolean(Some(&BED), object, a, b, op, true)
            .unwrap();
        let made = part(&model, 0, 0);
        in_step(made);
        // B covers or takes half of the front.
        close(coloured(made), full / 2.0, 0.08);
        let skin = area(made, PaintKind::Color, 2);
        assert!((skin - second).abs() < 2.0, "{op:?}: {skin}, not {second}");
    }
    let mut one = model.clone();
    one.mesh_boolean_object(Some(&BED), object).unwrap();
    let made = part(&one, 0, 0);
    in_step(made);
    close(coloured(made), full / 2.0, 0.08);
}

#[test]
fn a_split_leaves_each_piece_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut two = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    let away = Mesh::from_triangle_soup(cuboid([30.0, 0.0, 0.0], [50.0, 20.0, 20.0]));
    two.append(&away, &Transform::IDENTITY);
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let id = model.objects()[0].shape().part_ids()[0];
    let mut whole = part(&model, 0, 0).mesh.bounds().unwrap().0;
    whole = whole.map(|c| c + 0.0);
    for p in &mut two.vertices {
        *p = std::array::from_fn(|k| p[k] + whole[k]);
    }
    model
        .set_part_mesh(Some(&BED), object, id, two, Default::default())
        .unwrap();
    let full = coloured(part(&model, 0, 0));
    let mut parts = model.clone();
    parts.split_part(Some(&BED), object, id).unwrap();
    let mut objects = model;
    objects.split_to_objects(Some(&BED), object).unwrap();
    for pieces in [
        [part(&parts, 0, 0), part(&parts, 0, 1)],
        [part(&objects, 0, 0), part(&objects, 1, 0)],
    ] {
        in_step(pieces[0]);
        close(coloured(pieces[0]), full, 1e-6);
        assert!(pieces[1].airbrush().is_none());
        assert_eq!(coloured(pieces[1]), 0.0);
    }
}

#[test]
fn a_dovetail_and_a_curved_cut_leave_each_half_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let model = sprayed(dir.path());
    let copy = model.objects()[0].copies()[0].id();
    let full = coloured(part(&model, 0, 0));
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let [x, y] = [0, 1].map(|k| (low[k] + high[k]) / 2.0);
    // Its tongue runs along the scene's x.
    let across = Transform {
        rows: [
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [x, y, 10.0],
        ],
    };
    let groove = Groove {
        depth: 4.0,
        width: 6.0,
        flaps_angle: std::f64::consts::PI / 3.0,
        angle: 0.0,
        depth_tolerance: 0.0,
        width_tolerance: 0.0,
        count: 1,
        gap: 4.0,
        plane_radius: 10.0,
    };
    let mut sheet = Sheet::flat(5, 5, 40.0, 40.0);
    sheet.z[12] = 6.0;
    let none = CutOptions::default();
    for options in [
        CutOptions {
            groove: Some(groove),
            ..none.clone()
        },
        CutOptions {
            sheet: Some(sheet),
            ..none
        },
    ] {
        let mut model = model.clone();
        model.cut(Some(&BED), copy, &across, &options).unwrap();
        let halves = [0, 1].map(|at| part(&model, at, 0));
        let each = halves.map(|half| {
            in_step(half);
            coloured(half)
        });
        assert!(each.iter().all(|one| *one > 0.1 * full), "{each:?}");
        close(each[0] + each[1], full, 0.08);
    }
}

#[test]
fn parts_side_by_side_keep_each_its_own_spray_in_a_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    model
        .add_part(
            Some(&BED),
            object,
            NewPart {
                name: "B".into(),
                kind: PartKind::Normal,
                mesh: Mesh::from_triangle_soup(cuboid([0.0; 3], [30.0, 20.0, 20.0])),
                transform: Transform::translation([30.0, 0.0, 0.0]),
            },
        )
        .unwrap();
    spray(&mut model, 0, 1);
    let was = [0, 1].map(|at| part(&model, 0, at).airbrush().unwrap().len());
    let full = [0, 1].map(|at| coloured(part(&model, 0, at)));
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let middle = [0, 1].map(|k| (low[k] + high[k]) / 2.0);
    let plane = Transform::translation([middle[0], middle[1], 10.0]);
    model
        .cut(Some(&BED), copy, &plane, &CutOptions::default())
        .unwrap();
    for side in [0, 1] {
        for at in [0, 1] {
            let half = part(&model, side, at);
            assert_eq!(in_step(half).len(), was[at]);
            close(coloured(half), full[at] / 2.0, 0.08);
        }
    }
}

#[test]
fn a_face_pushed_out_takes_its_spray_along() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let copy = model.objects()[0].copies()[0].id();
    let full = coloured(part(&model, 0, 0));
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let from = [(low[0] + high[0]) / 2.0 + 2.0, low[1] - 50.0, 9.0];
    let hit = model.measure_hit(
        Some(&BED),
        &Surfaces::default(),
        from,
        [0.0, 1.0, 0.0],
        &|_| 0.0,
        Pick::Triangle,
        Take::Point,
    );
    let anchor = hit.unwrap().0;
    let flat = Grow::Flat { within: 1.0 };
    let looks = Looks::default();
    let done = model.edit_push(Some(&BED), &looks, &anchor, flat, 5.0);
    assert_eq!(done.unwrap(), Ok(()));
    in_step(part(&model, 0, 0));
    close(coloured(part(&model, 0, 0)), full, 1e-6);
    // Baked again, for another size, it is still on the face.
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    assert!((high[1] - low[1] - 25.0).abs() < 1e-3);
    model
        .set_transforms(
            Some(&BED),
            &[(copy, turned(0.0, 1.5, [135.0, 135.0, 15.0]))],
        )
        .unwrap();
    let grown = part(&model, 0, 0);
    let params = in_step(grown).params().unwrap();
    assert!((params.scale - 1.5).abs() < 1e-5);
    close(coloured(grown), full, 0.08);
}

#[test]
fn a_cut_put_back_has_what_is_on_its_halves() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let object = model.objects()[0].id();
    let id = model.objects()[0].shape().part_ids()[0];
    let copy = model.objects()[0].copies()[0].id();
    let supports: Codes = (0..12).map(|t| (t, "4".to_owned())).collect();
    model
        .set_paint(Some(&BED), object, PaintKind::Supports, &[(id, supports)])
        .unwrap();
    let full = coloured(part(&model, 0, 0));
    // The upper half laid on its cut face, turned in its copy.
    let options = CutOptions {
        place_on_cut_upper: true,
        ..CutOptions::default()
    };
    model.cut(Some(&BED), copy, &level(10.0), &options).unwrap();
    let path = dir.path().join("halves.3mf");
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    for mut model in [model, Model::open(&path).unwrap()] {
        let half = model.objects()[0].copies()[0].id();
        // Moved in its half, a part no longer fits.
        let mut moved = model.clone();
        for at in [0, 1] {
            let (object, part) = {
                let object = &moved.objects()[at];
                (object.id(), object.shape().part_ids()[0])
            };
            let away = Transform::translation([3.0, 3.0, 3.0]);
            moved
                .set_part_transforms(Some(&BED), object, &[(part, away)])
                .unwrap();
        }
        assert!(moved.cut_edit(Some(&BED), half).unwrap().unpainted);

        let edit = model.cut_edit(Some(&BED), half).unwrap();
        assert!(!edit.unpainted);
        let whole = part(&model, 0, 0);
        in_step(whole);
        close(coloured(whole), full, 0.02);
        close(area(whole, PaintKind::Supports, 1), 2400.0, 1e-3);
        // All of its colour is the airbrush's, none of it paint under it.
        let field = whole.airbrush().unwrap();
        let codes = whole.paint_codes(PaintKind::Color);
        let under = field.without(whole.mesh.triangles.len(), &codes);
        assert!(under.is_empty(), "{under:?}");
    }
}
