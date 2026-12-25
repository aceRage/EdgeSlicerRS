//! Parts read from their files again, given another file's mesh, and made
//! an object of their own.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use edge_3mf::PaintKind;
use edge_engine::{Bed, Model, Reloaded, Saving, SourceUnit, Transform, open};
use edge_mesh::{Mesh, primitives::cuboid, stl::to_binary};

fn bed() -> Bed {
    Bed::of([0.0, 0.0, 200.0, 200.0])
}

fn block(dir: &Path, name: &str, low: [f32; 3], high: [f32; 3]) -> PathBuf {
    let path = dir.join(name);
    let mesh = Mesh::from_triangle_soup(cuboid(low, high));
    std::fs::write(&path, to_binary(&mesh)).unwrap();
    path
}

/// A file as it is brought in.
fn read(path: &Path) -> Model {
    let mut model = Model::as_read(open(path, None).unwrap());
    model.note_sources();
    model
}

fn project(files: &[Model]) -> Model {
    let mut whole = Model::new();
    for file in files {
        whole.import(Some(&bed()), file, None).unwrap();
    }
    whole
}

/// A base with a pin on it, of two files, as one object.
fn pinned(dir: &Path) -> Model {
    let files = [
        read(&block(dir, "base.stl", [0.0; 3], [40.0, 40.0, 5.0])),
        read(&block(dir, "pin.stl", [10.0, 10.0, 5.0], [14.0, 14.0, 9.0])),
    ];
    project(&[Model::as_one(&files).unwrap()])
}

/// A 3MF of one object standing twice, of a block and one called "pin.stl"
/// on it.
fn twice(dir: &Path) -> PathBuf {
    let mut objects = String::new();
    for (id, name, low, high) in [
        (1, "base.stl", [0.0; 3], [40.0, 40.0, 5.0]),
        (2, "pin.stl", [10.0, 10.0, 5.0], [14.0, 14.0, 9.0]),
    ] {
        let mesh = Mesh::from_triangle_soup(cuboid(low, high));
        let _ = write!(
            objects,
            r#"<object id="{id}" name="{name}" type="model"><mesh><vertices>"#
        );
        for [x, y, z] in &mesh.vertices {
            let _ = write!(objects, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        objects.push_str("</vertices><triangles>");
        for [a, b, c] in &mesh.triangles {
            let _ = write!(objects, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
        }
        objects.push_str("</triangles></mesh></object>");
    }
    let item = |x: f64| format!(r#"<item objectid="3" transform="1 0 0 0 1 0 0 0 1 {x} 20 0"/>"#);
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>{objects}<object id="3" name="pinned" type="model"><components><component objectid="1"/><component objectid="2"/></components></object></resources><build>{}{}</build></model>"#,
        item(10.0),
        item(70.0),
    );
    let path = dir.join("twice.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(model.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

/// The box round a part of the first object, as a copy of it stands.
fn part_box(model: &Model, object: usize, part: usize, copy: usize) -> [[f64; 3]; 2] {
    let held = &model.objects()[object];
    let id = held.copies()[copy].id();
    let (scene, _) = model.in_scene(Some(&bed()), id).unwrap();
    let part = &held.shape().parts()[part];
    let stands = part.transform.then(&scene);
    let mut found = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for corner in &part.mesh.vertices {
        let at = stands.apply(corner.map(f64::from));
        for k in 0..3 {
            found[0][k] = found[0][k].min(at[k]);
            found[1][k] = found[1][k].max(at[k]);
        }
    }
    found
}

#[track_caller]
fn near(got: [[f64; 3]; 2], wanted: [[f64; 3]; 2]) {
    for (got, wanted) in got.iter().flatten().zip(wanted.iter().flatten()) {
        assert!((got - wanted).abs() < 1e-3, "{got} is not {wanted}");
    }
}

/// Reads every part of the first object again.
fn reload(model: &mut Model) -> Vec<Option<Reloaded>> {
    let id = model.objects()[0].id();
    (model.sources(&[id], None).unwrap().into_iter())
        .map(|(object, part, source)| {
            let file = read(&source.file);
            (model.reload_part(Some(&bed()), object, part, &file, &source.file)).unwrap()
        })
        .collect()
}

#[test]
fn a_part_alone_is_read_again_where_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let path = block(dir.path(), "one.stl", [0.0; 3], [20.0, 20.0, 10.0]);
    let mut model = project(&[read(&path)]);
    let copy = model.objects()[0].copies()[0].id();
    let (scene, _) = model.in_scene(Some(&bed()), copy).unwrap();
    let away = scene.then(&Transform::translation([30.0, 0.0, 0.0]));
    model.set_transforms(Some(&bed()), &[(copy, away)]).unwrap();
    near(
        part_box(&model, 0, 0, 0),
        [[120.0, 90.0, 0.0], [140.0, 110.0, 10.0]],
    );
    // It has grown on one side, and moved from its origin.
    block(dir.path(), "one.stl", [5.0, 0.0, 3.0], [35.0, 20.0, 18.0]);
    assert_eq!(reload(&mut model), [Some(Reloaded::default())]);
    near(
        part_box(&model, 0, 0, 0),
        [[115.0, 90.0, 0.0], [145.0, 110.0, 15.0]],
    );
}

#[test]
fn a_part_among_others_stays_where_its_file_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = pinned(dir.path());
    near(
        part_box(&model, 0, 1, 0),
        [[90.0, 90.0, 5.0], [94.0, 94.0, 9.0]],
    );
    // Its top is painted, as triangles of it are numbered now.
    let id = model.objects()[0].id();
    let pin = model.objects()[0].shape().part_ids()[1];
    let tops: Vec<(u32, String)> = {
        let mesh = &model.objects()[0].shape().parts()[1].mesh;
        (0..mesh.triangles.len())
            .filter(|t| mesh.triangle(*t).iter().all(|corner| corner[2] == 9.0))
            .map(|t| (t as u32, "8".to_owned()))
            .collect()
    };
    assert_eq!(tops.len(), 2);
    model
        .set_paint(Some(&bed()), id, PaintKind::Color, &[(pin, tops)])
        .unwrap();
    block(dir.path(), "pin.stl", [10.0, 10.0, 5.0], [24.0, 14.0, 9.0]);
    assert_eq!(reload(&mut model), [Some(Reloaded::default()); 2]);
    near(
        part_box(&model, 0, 1, 0),
        [[90.0, 90.0, 5.0], [104.0, 94.0, 9.0]],
    );
    let part = &model.objects()[0].shape().parts()[1];
    let painted = part.paint_codes(PaintKind::Color);
    let up: Vec<u32> = (0..part.mesh.triangles.len() as u32)
        .filter(|t| (part.mesh.triangle(*t as usize).iter()).all(|corner| corner[2] == 9.0))
        .collect();
    for t in up {
        assert!(painted.iter().any(|(at, _)| *at == t), "{t} in {painted:?}");
    }
    assert_eq!(part.name.as_deref(), Some("pin.stl"));
}

#[test]
fn a_converted_part_is_read_again_in_its_unit() {
    let dir = tempfile::tempdir().unwrap();
    let path = block(dir.path(), "inch.stl", [0.0; 3], [1.0, 2.0, 3.0]);
    let mut model = project(&[read(&path)]);
    let id = model.objects()[0].id();
    let inches = SourceUnit::Inches;
    model
        .convert_units(Some(&bed()), &[id], None, inches, false)
        .unwrap();
    block(dir.path(), "inch.stl", [0.0; 3], [2.0, 2.0, 1.0]);
    // Also from the project it is saved to.
    let saved = dir.path().join("inch.3mf");
    model.save(&saved, &Saving::None, Some(&bed())).unwrap();
    for mut model in [model, Model::open(&saved).unwrap()] {
        assert_eq!(reload(&mut model), [Some(Reloaded::default())]);
        let [low, high] = part_box(&model, 0, 0, 0);
        near(
            [[0.0; 3], [0, 1, 2].map(|k| high[k] - low[k])],
            [[0.0; 3], [50.8, 50.8, 25.4]],
        );
    }
}

#[test]
fn a_part_is_found_by_its_name_when_the_file_is_in_another_order() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        read(&block(dir.path(), "a.stl", [0.0; 3], [10.0; 3])),
        read(&block(dir.path(), "b.stl", [0.0; 3], [20.0; 3])),
    ];
    let both = dir.path().join("both.3mf");
    let write = |files: &[Model]| {
        // Sources of their own would be gone by, not this file.
        let bare: Vec<Model> = (files.iter())
            .map(|file| Model::as_read(open(file.path().unwrap(), None).unwrap()))
            .collect();
        (project(&bare).save(&both, &Saving::None, Some(&bed()))).unwrap();
    };
    write(&files);
    let mut model = project(&[read(&both)]);
    let second = model.objects()[1].id();
    let (_, part, source) = model.sources(&[second], None).unwrap().remove(0);
    assert_eq!(
        (source.of, source.file.as_path()),
        (Some((1, 0)), both.as_path())
    );
    block(dir.path(), "b.stl", [0.0; 3], [30.0; 3]);
    write(&[files[1].clone(), files[0].clone()]);
    let file = read(&both);
    (model.reload_part(Some(&bed()), second, part, &file, &both)).unwrap();
    let [low, high] = part_box(&model, 1, 0, 0);
    assert!((high[0] - low[0] - 30.0).abs() < 1e-3);
    // Taken out of the file, there is nothing to read again.
    write(&files[..1]);
    let file = read(&both);
    let none = model.reload_part(Some(&bed()), second, part, &file, &both);
    assert_eq!(none.unwrap(), None);
}

#[test]
fn a_piece_of_a_part_has_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.stl");
    let mut mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [9.0; 3]));
    let other = Mesh::from_triangle_soup(cuboid([20.0, 0.0, 0.0], [29.0, 9.0, 9.0]));
    mesh.append(&other, &Transform::IDENTITY);
    std::fs::write(&path, to_binary(&mesh)).unwrap();
    let mut model = project(&[read(&path)]);
    let id = model.objects()[0].id();
    assert_eq!(model.sources(&[id], None).unwrap().len(), 1);
    model.split_to_objects(Some(&bed()), id).unwrap();
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    assert_eq!(ids.len(), 2);
    assert!(model.sources(&ids, None).unwrap().is_empty());
}

#[test]
fn a_part_takes_another_files_mesh_and_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = pinned(dir.path());
    let id = model.objects()[0].id();
    let pin = model.objects()[0].shape().part_ids()[1];
    let path = block(dir.path(), "peg.stl", [10.0, 10.0, 5.0], [18.0, 18.0, 25.0]);
    (model.replace_part(Some(&bed()), id, Some(pin), &read(&path), &path)).unwrap();
    near(
        part_box(&model, 0, 1, 0),
        [[90.0, 90.0, 5.0], [98.0, 98.0, 25.0]],
    );
    let object = &model.objects()[0];
    assert_eq!(object.shape().parts()[1].name.as_deref(), Some("peg.stl"));
    assert_eq!(object.name(), "base");
    let from = &model.sources(&[id], Some(&[pin])).unwrap()[0].2;
    assert_eq!(from.file, path);
    // Alone in its object, it names that.
    let mut one = project(&[read(&dir.path().join("base.stl"))]);
    let id = one.objects()[0].id();
    (one.replace_part(Some(&bed()), id, None, &read(&path), &path)).unwrap();
    assert_eq!(one.objects()[0].name(), "peg.stl");
    near(
        part_box(&one, 0, 0, 0),
        [[96.0, 96.0, 0.0], [104.0, 104.0, 20.0]],
    );
    // Not with a file of several.
    let several = dir.path().join("several.3mf");
    model.save(&several, &Saving::None, Some(&bed())).unwrap();
    let refused = one.replace_part(Some(&bed()), id, None, &read(&several), &several);
    let said = refused.unwrap_err().to_string();
    assert!(
        said.contains("Unable to replace with more than one volume"),
        "{said}"
    );
}

#[test]
fn a_part_becomes_an_object_where_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = project(&[read(&twice(dir.path()))]);
    let id = model.objects()[0].id();
    let [base, pin] = model.objects()[0].shape().part_ids()[..] else {
        panic!("two parts");
    };
    model
        .set_part_filament(Some(&bed()), id, &[pin], Some(3))
        .unwrap();
    let copies = model.objects()[0].copies().len();
    assert_eq!(copies, 2);
    let was: Vec<_> = (0..copies).map(|at| part_box(&model, 0, 1, at)).collect();
    // All of its parts is no choice.
    assert!(!model.separates(id, &[base, pin]).unwrap());
    let (made, lifted) = model.separate(Some(&bed()), id, &[pin]).unwrap();
    assert!(lifted);
    assert_eq!(made.len(), copies);
    let [old, new] = [0, 1].map(|at| &model.objects()[at]);
    assert_eq!(
        (old.shape().parts().len(), new.shape().parts().len()),
        (1, 1)
    );
    assert_eq!(
        (new.name(), new.shape().parts()[0].filament),
        ("pin.stl", 3)
    );
    assert!(old.auto_drop() && !new.auto_drop());
    for (at, was) in was.into_iter().enumerate() {
        near(part_box(&model, 1, 0, at), was);
    }
    for copy in made {
        assert_eq!(
            model.plate_of(copy),
            model.plate_of(model.objects()[0].copies()[0].id())
        );
    }
}
