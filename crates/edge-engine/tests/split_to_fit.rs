//! "Split to fit the printer" on a model: the reference's own cases of
//! `split_apply` (tests/libslic3r/test_split_to_volume.cpp), and that what
//! is painted, set and placed goes with the parts, the project keeps them,
//! and they are laid out as the tool says.

use std::{cell::Cell, path::Path};

use edge_engine::{
    ArrangeOptions, Bed, Mesh, Model, ModelObject, NewPart, PaintKind, PartKind, SplitDone,
    SplitWatch, Transform, printer_volume,
    split::{self, Options, Plan, Usable, Warning},
    split_plan,
};
use edge_mesh::{cut, primitives};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [256.0, 256.0],
};

fn opened(dir: &Path, name: &str, mesh: &Mesh) -> Model {
    let path = dir.join(format!("{name}.stl"));
    std::fs::write(&path, edge_mesh::stl::to_binary(mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let id = model.objects()[0].id();
    model.rename(Some(&BED), id, name).unwrap();
    model
}

fn cuboid(from: [f32; 3], to: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(primitives::cuboid(from, to))
}

fn u_shape() -> Mesh {
    let outline = vec![
        [0.0, 0.0],
        [300.0, 0.0],
        [300.0, 300.0],
        [250.0, 300.0],
        [250.0, 50.0],
        [50.0, 50.0],
        [50.0, 300.0],
        [0.0, 300.0],
    ];
    let mut mesh = primitives::prism(&[(outline, Vec::new())], 0.0, 50.0).unwrap();
    for v in &mut mesh.vertices {
        *v = [v[0], 50.0 - v[2], v[1]];
    }
    mesh
}

/// A bar standing on an edge.
fn diamond() -> Mesh {
    let mut mesh = cuboid([0.0, -20.0, -20.0], [300.0, 20.0, 20.0]);
    let half = 0.5f32.sqrt();
    for v in &mut mesh.vertices {
        *v = [v[0], half * (v[1] - v[2]), half * (v[1] + v[2])];
    }
    mesh
}

fn room(x: f64, y: f64, z: f64) -> Usable {
    Usable {
        valid: true,
        rect: [[0.0; 2], [x, y]],
        size: [x, y, z],
        printer: [x, y, z],
        ..Usable::default()
    }
}

/// The default settings on a printer of 256 mm each way.
fn printer() -> edge_config::Settings {
    let settings = edge_config::Settings::from_json(
        r#"{"printable_height": "256", "printable_area": ["0x0", "256x0", "256x256", "0x256"]}"#,
    )
    .unwrap();
    let mut own = edge_config::reference_defaults().clone();
    own.overlay(&settings);
    own
}

fn with_dowels() -> Options {
    let mut out = Options::default();
    out.dowels.enabled = true;
    out
}

fn copy_of(model: &Model) -> u64 {
    model.objects()[0].copies()[0].id()
}

fn planned(model: &Model, room: &Usable, options: &Options) -> Plan {
    let mesh = model.split_mesh(Some(&BED), copy_of(model)).unwrap();
    split_plan(&mesh, room, options, &|| false).unwrap()
}

fn split(model: &mut Model, plan: &Plan, options: &Options, lay_flat: bool) -> SplitDone {
    let watch = SplitWatch {
        progress: &|_, _| {},
        stopped: &|| false,
    };
    let copy = copy_of(model);
    model
        .split_to_fit(Some(&BED), copy, plan, options, lay_flat, &watch)
        .unwrap()
        .unwrap()
}

fn object(model: &Model, id: u64) -> &ModelObject {
    model.objects().iter().find(|one| one.id() == id).unwrap()
}

/// The printed parts of an object, or what is taken out of it.
fn meshes(object: &ModelObject, kind: PartKind) -> Vec<Mesh> {
    (object.shape().parts().iter())
        .filter(|part| part.kind == kind)
        .map(|part| {
            let mut mesh = Mesh::default();
            let to = part.transform.then(&object.copies()[0].transform());
            mesh.append(&part.mesh, &to);
            mesh
        })
        .collect()
}

fn volume(object: &ModelObject) -> f64 {
    let own = meshes(object, PartKind::Normal);
    own.iter().map(Mesh::signed_volume).sum()
}

#[track_caller]
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}

#[test]
fn a_block_in_even_parts() {
    let dir = tempfile::tempdir().unwrap();
    for (room, count) in [(room(60.0, 60.0, 200.0), 4), (room(60.0, 60.0, 60.0), 8)] {
        let mut model = opened(dir.path(), "Block", &cuboid([0.0; 3], [100.0; 3]));
        let options = Options::default();
        let plan = planned(&model, &room, &options);
        assert_eq!(plan.pieces.len(), count);
        let told = Cell::new((0, 0));
        let watch = SplitWatch {
            progress: &|done, all| told.set((done, all)),
            stopped: &|| false,
        };
        let copy = copy_of(&model);
        let done = model
            .split_to_fit(Some(&BED), copy, &plan, &options, false, &watch)
            .unwrap()
            .unwrap();
        assert_eq!(told.get(), (count - 1, count - 1));
        assert_eq!(done.parts.len(), count);
        assert_eq!(done.warnings, []);
        assert_eq!(model.objects().len(), count);
        let mut sum = 0.0;
        for part in &done.parts {
            let made = object(&model, part.object);
            assert!(!made.is_cut(), "a plain split is no linked cut");
            let piece = &plan.pieces[part.piece.unwrap()];
            assert_eq!(made.name(), format!("Block {}", piece.name));
            let [mesh] = &meshes(made, PartKind::Normal)[..] else {
                panic!("one part");
            };
            assert!(cut::is_closed(mesh));
            let (lo, hi) = mesh.bounds().unwrap();
            near(f64::from(lo[2]), 0.0, 1e-4);
            for a in 0..3 {
                near(f64::from(hi[a] - lo[a]), piece.bounds.size()[a], 0.1);
            }
            sum += mesh.signed_volume();
        }
        near(sum, 1e6, 10.0);
    }
}

#[test]
fn what_falls_apart_is_a_part_each_with_its_paint() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "U", &u_shape());
    let id = model.objects()[0].id();
    let shape = model.objects()[0].shape().clone();
    let mesh = &shape.parts()[0].mesh;
    let (low, _) = mesh.bounds().unwrap();
    // The outer side of the left pillar in filament 2, of the right in 3.
    let codes: Vec<(u32, String)> = (0..mesh.triangles.len())
        .filter_map(|t| {
            let at = |x: f32| (mesh.triangle(t).iter()).all(|p| (p[0] - low[0] - x).abs() < 1e-3);
            let code = if at(0.0) { "8" } else { "0C" };
            (at(0.0) || at(300.0)).then(|| (t as u32, code.to_owned()))
        })
        .collect();
    assert_eq!(codes.len(), 4);
    model
        .set_paint(
            Some(&BED),
            id,
            PaintKind::Color,
            &[(shape.part_ids()[0], codes)],
        )
        .unwrap();
    let options = Options::default();
    let plan = planned(&model, &room(400.0, 400.0, 205.0), &options);
    let done = split(&mut model, &plan, &options, false);
    let names: Vec<&str> = model.objects().iter().map(ModelObject::name).collect();
    assert_eq!(names, ["U Z1", "U Z2_a", "U Z2_b"]);
    assert_eq!(done.warnings, []);
    let loose: Vec<bool> = done.parts.iter().map(|part| part.loose).collect();
    assert_eq!(loose, [false, false, true]);
    for part in &done.parts {
        let made = object(&model, part.object);
        let piece = &plan.pieces[part.piece.unwrap()];
        near(volume(made), piece.volume, 50.0);
        let own = &made.shape().parts()[0];
        assert!(cut::is_closed(&own.mesh));
        // What is painted on it, by where it is: the outer sides alone.
        let codes = own.paint_codes(PaintKind::Color);
        let (lo, hi) = own.mesh.bounds().unwrap();
        for (code, x) in [("8", lo[0]), ("0C", hi[0])] {
            let area: f64 = (codes.iter())
                .filter(|(_, own)| own == code)
                .map(|(t, _)| {
                    let tri = own.mesh.triangle(*t as usize);
                    assert!(tri.iter().all(|p| (p[0] - x).abs() < 1e-3));
                    let [a, b, c] = tri.map(|p| [f64::from(p[1]), f64::from(p[2])]);
                    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
                })
                .sum();
            let left = piece.bounds.min[0] < plan.bounds.min[0] + 1.0;
            let right = piece.bounds.max[0] > plan.bounds.max[0] - 1.0;
            let there = if code == "8" { left } else { right };
            near(area, if there { 7500.0 } else { 0.0 }, 5.0);
        }
    }
}

#[test]
fn an_open_side_makes_no_parts() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "U", &u_shape());
    let options = Options::default();
    let plan = planned(&model, &room(100.0, 100.0, 205.0), &options);
    let done = split(&mut model, &plan, &options, false);
    assert_eq!(done.parts.len(), 5);
    let sum: f64 = model.objects().iter().map(volume).sum();
    near(sum, 2e6, 2000.0);
}

#[test]
fn small_pieces_are_left_out_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "U", &u_shape());
    let options = Options {
        pinned: vec![split::PinnedPlane {
            axis: 2,
            index: 0,
            at: 299.8,
        }],
        discard_small: true,
        ..Options::default()
    };
    let plan = planned(&model, &room(400.0, 400.0, 299.9), &options);
    let done = split(&mut model, &plan, &options, false);
    assert_eq!(done.parts.len(), 1);
    let [Warning::DiscardedPieces { count: 2, volume }] = done.warnings[..] else {
        panic!("{:?}", done.warnings);
    };
    near(volume, 1000.0, 1.0);
}

#[test]
fn a_turned_and_scaled_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "Turned", &cuboid([0.0; 3], [100.0, 50.0, 50.0]));
    let copy = copy_of(&model);
    let turn = Transform {
        rows: [
            [0.0, 2.0, 0.0],
            [-2.0, 0.0, 0.0],
            [0.0, 0.0, 2.0],
            [128.0, 128.0, 0.0],
        ],
    };
    model.set_transforms(Some(&BED), &[(copy, turn)]).unwrap();
    let options = Options::default();
    let plan = planned(&model, &room(150.0, 150.0, 150.0), &options);
    assert_eq!(plan.counts, [1, 2, 1]);
    split(&mut model, &plan, &options, false);
    assert_eq!(model.objects().len(), 2);
    for made in model.objects() {
        let (lo, hi) = meshes(made, PartKind::Normal)[0].bounds().unwrap();
        near(f64::from(hi[0] - lo[0]), 100.0, 0.1);
        near(f64::from(hi[1] - lo[1]), 100.0, 0.1);
    }
    let sum: f64 = model.objects().iter().map(volume).sum();
    near(sum, 2e6, 2000.0);
}

#[test]
fn stopped_or_refused_it_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "Block", &cuboid([0.0; 3], [100.0; 3]));
    let options = Options::default();
    let plan = planned(&model, &room(60.0, 60.0, 60.0), &options);
    let copy = copy_of(&model);
    let asked = Cell::new(0);
    let watch = SplitWatch {
        progress: &|_, _| {},
        stopped: &|| {
            asked.set(asked.get() + 1);
            asked.get() > 2
        },
    };
    let before = model.objects()[0].id();
    let out = model.split_to_fit(Some(&BED), copy, &plan, &options, true, &watch);
    assert_eq!(out.unwrap(), None);
    assert_eq!(model.objects().len(), 1);
    assert_eq!(model.objects()[0].id(), before);
    let watch = SplitWatch {
        progress: &|_, _| {},
        stopped: &|| false,
    };
    let whole = planned(&model, &room(200.0, 200.0, 200.0), &options);
    let out = model.split_to_fit(Some(&BED), copy, &whole, &options, true, &watch);
    let why = out.unwrap_err().to_string();
    assert!(why.contains("already fits the printer"));
}

#[test]
fn dowels_have_a_hole_in_each_part_and_are_saved_as_one_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "Block", &cuboid([0.0; 3], [100.0, 100.0, 40.0]));
    let options = with_dowels();
    let plan = planned(&model, &room(60.0, 60.0, 60.0), &options);
    assert!(plan.sites.len() >= 4);
    let done = split(&mut model, &plan, &options, false);
    assert_eq!(done.dowels.len(), plan.sites.len());
    // Four parts, and the dowels, all alike, copies of one object.
    assert_eq!(model.objects().len(), 5);
    let dowel = model.objects().last().unwrap();
    assert_eq!(dowel.name(), "Block-Dowel 6x20");
    assert_eq!(dowel.copies().len(), plan.sites.len());
    let holes: usize = (model.objects().iter())
        .map(|made| meshes(made, PartKind::Negative).len())
        .sum();
    assert_eq!(holes, 2 * plan.sites.len());
    // Each hole where the plan has it: its middle half of its depth off
    // the plane, 10.05 mm deep, 0.1 mm wider all round, open to the face.
    let offset: [f64; 3] = {
        let (lo, _) = meshes(object(&model, done.parts[0].object), PartKind::Normal)[0]
            .bounds()
            .unwrap();
        std::array::from_fn(|a| f64::from(lo[a]) - plan.bounds.min[a])
    };
    for part in &done.parts {
        let made = object(&model, part.object);
        for hole in made
            .shape()
            .parts()
            .iter()
            .filter(|p| p.kind == PartKind::Negative)
        {
            let name = hole.name.as_deref().unwrap();
            let (site, mark) = name.rsplit_once('_').unwrap();
            let site = plan.sites.iter().find(|one| one.name == site).unwrap();
            let axis = plan.planes[site.plane].axis;
            let mut mesh = Mesh::default();
            mesh.append(
                &hole.mesh,
                &hole.transform.then(&made.copies()[0].transform()),
            );
            assert!(cut::is_closed(&mesh));
            let (lo, hi) = mesh.bounds().unwrap();
            for a in 0..3 {
                let (lo, hi) = (f64::from(lo[a]) - offset[a], f64::from(hi[a]) - offset[a]);
                if a != axis {
                    near(hi - lo, 6.2, 0.02);
                    near(0.5 * (lo + hi), site.at[a], 0.01);
                } else if mark == "A" {
                    near(hi - site.at[a], 10.05, 0.06);
                    assert!(lo < site.at[a]);
                } else {
                    near(site.at[a] - lo, 10.05, 0.06);
                    assert!(hi > site.at[a]);
                }
            }
        }
    }
    // What has several copies is not split: the others would be gone.
    let watch = SplitWatch {
        progress: &|_, _| {},
        stopped: &|| false,
    };
    let again = model.split_to_fit(Some(&BED), done.dowels[0], &plan, &options, true, &watch);
    let copies = format!("has {} copies", plan.sites.len());
    assert!(again.unwrap_err().to_string().contains(&copies));
    // One linked cut of five objects, read back so.
    let path = dir.path().join("split.3mf");
    model
        .save(&path, &edge_engine::Saving::None, Some(&BED))
        .unwrap();
    let again = Model::open(&path).unwrap();
    assert_eq!(again.objects().len(), 5);
    assert!(again.objects().iter().all(ModelObject::is_cut));
    let holes: usize = (again.objects().iter())
        .map(|made| meshes(made, PartKind::Negative).len())
        .sum();
    assert_eq!(holes, 2 * plan.sites.len());
    let text = std::fs::read(&path).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(text)).unwrap();
    let mut cuts = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("Metadata/cut_information.xml").unwrap(),
        &mut cuts,
    )
    .unwrap();
    assert_eq!(cuts.matches("check_sum=\"5\"").count(), 5, "{cuts}");
}

#[test]
fn pins_in_place_of_dowels() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "Bar", &cuboid([0.0; 3], [300.0, 60.0, 60.0]));
    let mut options = with_dowels();
    options.dowels.kind = split::DowelKind::Pin;
    let plan = planned(&model, &room(200.0, 200.0, 200.0), &options);
    let done = split(&mut model, &plan, &options, false);
    assert!(!done.dowels.is_empty());
    let pin = model.objects().last().unwrap();
    assert!(pin.name().starts_with("Bar-Pin "), "{}", pin.name());
    assert!(cut::is_closed(&meshes(pin, PartKind::Normal)[0]));
    for part in &done.parts {
        let made = object(&model, part.object);
        assert_eq!(meshes(made, PartKind::Negative).len(), done.dowels.len());
    }
}

#[test]
fn parts_are_laid_on_their_cut_faces() {
    let dir = tempfile::tempdir().unwrap();
    let whole = opened(dir.path(), "Edge", &diamond());
    let mut options = Options::default();
    options.labels.enabled = true;
    let mut laid = whole.clone();
    let plan = planned(&laid, &room(200.0, 200.0, 200.0), &options);
    let done = split(&mut laid, &plan, &options, true);
    assert_eq!(done.parts.len(), 2);
    assert_eq!((done.labels, done.labels_on_bed), (2, 2));
    assert_eq!(done.warnings, []);
    for part in &done.parts {
        assert!(part.laid);
        let made = object(&laid, part.object);
        let own = &meshes(made, PartKind::Normal)[0];
        assert!(cut::is_closed(own));
        let (lo, hi) = own.bounds().unwrap();
        near(f64::from(lo[2]), 0.0, 1e-3);
        near(f64::from(hi[2]), 150.0, 0.2);
        near(f64::from(hi[0] - lo[0]), 40.0 * 2f64.sqrt(), 0.2);
        // Its label is a dent in the bottom.
        let [label] = &meshes(made, PartKind::Negative)[..] else {
            panic!("one label");
        };
        let (lo, hi) = label.bounds().unwrap();
        near(f64::from(lo[2]), -0.2, 0.06);
        near(f64::from(hi[2]), 0.6, 0.06);
    }
    // Left as they are.
    let mut same = whole.clone();
    let done = split(&mut same, &plan, &options, false);
    assert!(done.parts.iter().all(|part| !part.laid));
    assert_eq!(done.labels_on_bed, 0);
    // A bed too low to stand them up on.
    let mut low = whole;
    let plan = planned(&low, &room(200.0, 200.0, 60.0), &options);
    let done = split(&mut low, &plan, &options, true);
    assert!(done.parts.iter().all(|part| !part.laid));
    let flat = |w: &&Warning| matches!(w, Warning::NoFlatFace { .. });
    assert_eq!(done.warnings.iter().filter(flat).count(), 2);
}

#[test]
fn settings_and_modifiers_go_with_the_parts() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = opened(dir.path(), "Bar", &cuboid([0.0; 3], [300.0, 60.0, 60.0]));
    let id = model.objects()[0].id();
    let setting = [("wall_loops".to_owned(), Some("5".to_owned()))];
    model.set_object_settings(Some(&BED), id, &setting).unwrap();
    // The object's coordinates have its middle at their origin or its
    // corner: a modifier is put by the mesh itself.
    let (low, _) = model.objects()[0].shape().parts()[0].mesh.bounds().unwrap();
    let mut add = |name: &str, kind: PartKind, from: [f32; 3], to: [f32; 3]| {
        let at = |p: [f32; 3]| std::array::from_fn(|a| p[a] + low[a]);
        let part = NewPart {
            name: name.into(),
            kind,
            mesh: cuboid(at(from), at(to)),
            transform: Transform::IDENTITY,
        };
        model.add_part(Some(&BED), id, part).unwrap();
    };
    add("left", PartKind::Modifier, [10.0; 3], [40.0; 3]);
    add(
        "across",
        PartKind::Modifier,
        [140.0, 10.0, 10.0],
        [160.0, 50.0, 50.0],
    );
    add(
        "right",
        PartKind::SupportBlocker,
        [250.0, 10.0, 10.0],
        [260.0, 50.0, 50.0],
    );
    let options = with_dowels();
    let plan = planned(&model, &room(200.0, 200.0, 200.0), &options);
    let done = split(&mut model, &plan, &options, false);
    let others = |part: usize| -> Vec<String> {
        (object(&model, done.parts[part].object)
            .shape()
            .parts()
            .iter())
        .filter(|part| !matches!(part.kind, PartKind::Normal | PartKind::Negative))
        .map(|part| part.name.clone().unwrap())
        .collect()
    };
    assert_eq!(others(0), ["left", "across"]);
    assert_eq!(others(1), ["across", "right"]);
    for made in model.objects() {
        assert_eq!(made.settings(), [("wall_loops".into(), "5".into())]);
    }
}

#[test]
fn each_group_is_laid_out_on_plates_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let own = printer();
    let volume = printer_volume(&own).unwrap();
    assert_eq!(volume.bed.len(), 4);
    let usable = split::usable(&volume, 5.0, 5.0, false);
    assert_eq!(usable.size, [246.0, 246.0, 251.0]);

    let mut model = opened(dir.path(), "U", &u_shape());
    let options = with_dowels();
    let plan = planned(&model, &usable, &options);
    let done = split(&mut model, &plan, &options, false);
    let count = done.parts.len();
    let arranged = model
        .arrange_split(&BED, Some(&own), &ArrangeOptions::default(), &done, true)
        .unwrap();
    assert_eq!(arranged.unplaced, Vec::<String>::new());
    assert_eq!(arranged.shares, [false; 3]);
    let [main, _, dowels] = &arranged.plates;
    assert!(!main.is_empty() && dowels.len() == 1);
    let mut held = 0;
    for plate in model.plates() {
        assert!(!plate.locked());
        held += plate.copies().len();
    }
    assert_eq!(held, count + done.dowels.len());
    // Every one within its plate's bed.
    for copy in model.objects().iter().flat_map(ModelObject::copies) {
        let [low, high] = copy.reach().unwrap();
        assert!((0..2).all(|a| low[a] >= -1e-6 && high[a] <= 256.0 + 1e-6));
        near(low[2], 0.0, 1e-6);
    }
}

/// A part no plate has room for stays off them all, also when plates are
/// added after it was tried.
#[test]
fn what_does_not_fit_stands_beside_the_plates() {
    let dir = tempfile::tempdir().unwrap();
    // 300 x 50 x 300 mm, whole along X: the lower part stays 300 mm long.
    let mut model = opened(dir.path(), "U", &u_shape());
    let mut options = with_dowels();
    options.axes = [false, true, true];
    let plan = planned(&model, &room(246.0, 246.0, 246.0), &options);
    let done = split(&mut model, &plan, &options, false);
    let arranged = model
        .arrange_split(
            &BED,
            Some(&printer()),
            &ArrangeOptions::default(),
            &done,
            true,
        )
        .unwrap();
    assert_eq!(arranged.unplaced, ["U Z1"]);
    assert!(arranged.plates.iter().all(|plates| !plates.is_empty()));
    let apart = &done.parts[0];
    assert!(
        model
            .plates()
            .iter()
            .all(|plate| !plate.copies().contains(&apart.copy))
    );
    let copy = &object(&model, apart.object).copies()[0];
    let [_, high] = copy.reach().unwrap();
    near(high[0], -20.0, 1e-6);
}
