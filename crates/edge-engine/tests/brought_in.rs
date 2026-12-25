//! What is made of files on a person's word before they are in a project:
//! the units, one object of several, the size, and the heights kept.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use edge_engine::{Bed, Model, NewPart, PartKind, Saving, SourceUnit, Transform, open};
use edge_mesh::{Mesh, primitives::cuboid, stl::to_binary};

const BED: [f64; 4] = [0.0, 0.0, 200.0, 200.0];

fn bed() -> Bed {
    Bed::of(BED)
}

/// An STL file of one block.
fn block(dir: &Path, name: &str, low: [f32; 3], high: [f32; 3]) -> PathBuf {
    let path = dir.join(name);
    let mesh = Mesh::from_triangle_soup(cuboid(low, high));
    std::fs::write(&path, to_binary(&mesh)).unwrap();
    path
}

fn read(path: &Path) -> Model {
    Model::as_read(open(path, None).unwrap())
}

/// The size and the lower left foot of the box round an object's copy.
fn stands(model: &Model, object: usize) -> ([f64; 3], [f64; 3]) {
    let copy = model.objects()[object].copies()[0].id();
    let (_, reach) = model.in_scene(Some(&bed()), copy).unwrap();
    let [low, high] = reach.unwrap();
    (low, [0, 1, 2].map(|k| high[k] - low[k]))
}

fn near(got: [f64; 3], wanted: [f64; 3]) {
    for (got, wanted) in got.into_iter().zip(wanted) {
        assert!((got - wanted).abs() < 1e-3, "{got} is not {wanted}");
    }
}

#[test]
fn a_file_in_metres_or_inches_is_made_millimetres() {
    let dir = tempfile::tempdir().unwrap();
    for (high, unit, wanted) in [
        ([0.02, 0.03, 0.01], SourceUnit::Metres, [20.0, 30.0, 10.0]),
        ([1.0, 2.0, 0.5], SourceUnit::Inches, [25.4, 50.8, 12.7]),
    ] {
        let mut model = read(&block(dir.path(), "small.stl", [0.0; 3], high));
        assert_eq!(model.small_unit(), Some(unit));
        model.take_in(unit);
        assert_eq!(model.small_unit(), None);
        let mut whole = Model::new();
        whole.import(Some(&bed()), &model, None).unwrap();
        near(stands(&whole, 0).1, wanted);
    }
    // One of 2 by 2 by 2 mm is taken for what it is.
    let model = read(&block(dir.path(), "plain.stl", [0.0; 3], [2.0; 3]));
    assert_eq!(model.small_unit(), None);
}

#[test]
fn an_object_with_nothing_in_it_is_taken_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut flat = read(&block(dir.path(), "flat.stl", [0.0; 3], [9.0, 9.0, 0.0]));
    assert_eq!(flat.drop_empty(), 1);
    assert!(flat.objects().is_empty());
    let mut solid = read(&block(dir.path(), "solid.stl", [0.0; 3], [9.0; 3]));
    assert_eq!(solid.drop_empty(), 0);
    assert_eq!(solid.objects().len(), 1);
}

#[test]
fn several_files_made_one_lie_as_their_coordinates_have_them() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        read(&block(
            dir.path(),
            "base.stl",
            [50.0, 0.0, 5.0],
            [70.0, 20.0, 9.0],
        )),
        read(&block(
            dir.path(),
            "letter.stl",
            [55.0, 5.0, 9.0],
            [60.0, 15.0, 10.0],
        )),
    ];
    let one = Model::as_one(&files).unwrap();
    let mut whole = Model::new();
    whole.import(Some(&bed()), &one, None).unwrap();
    let [object] = whole.objects() else {
        panic!("it is one object");
    };
    assert_eq!(object.name(), "base");
    let names: Vec<_> = (object.shape().parts().iter())
        .map(|part| part.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["base.stl", "letter.stl"]);
    // In the middle of the bed and on it, the letter on the base still.
    let (low, size) = stands(&whole, 0);
    near(low, [90.0, 90.0, 0.0]);
    near(size, [20.0, 20.0, 5.0]);
    let copy = object.copies()[0].id();
    let (scene, _) = whole.in_scene(Some(&bed()), copy).unwrap();
    let letter = &object.shape().parts()[1];
    let foot = (letter.transform.then(&scene)).apply([55.0, 5.0, 9.0]);
    near(foot, [95.0, 95.0, 4.0]);
}

/// A 3MF no slicer's project of two blocks, the second `up` over the first's
/// foot.
fn two(dir: &Path, up: f64) -> PathBuf {
    let mut objects = String::new();
    for id in [1, 2] {
        let _ = write!(
            objects,
            r#"<object id="{id}" type="model"><mesh><vertices>"#
        );
        for corner in 0..8 {
            let [x, y, z] = [0, 1, 2].map(|axis| (corner >> axis & 1) * 10);
            let _ = write!(objects, r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        objects.push_str("</vertices><triangles>");
        for [a, b, c, d] in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            for [a, b, c] in [[a, b, c], [a, c, d]] {
                let _ = write!(objects, r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#);
            }
        }
        objects.push_str("</triangles></mesh></object>");
    }
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>{objects}</resources><build><item objectid="1" transform="1 0 0 0 1 0 0 0 1 0 0 3"/><item objectid="2" transform="1 0 0 0 1 0 0 0 1 0 0 {}"/></build></model>"#,
        3.0 + up
    );
    let path = dir.join("two.3mf");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(model.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

#[test]
fn objects_at_several_heights_of_one_file_are_made_one() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!read(&two(dir.path(), 0.0)).at_several_heights());
    let path = two(dir.path(), 10.0);
    // Opened they stand on the bed, both; as read they are where they were.
    let opened = Model::open(&path).unwrap();
    assert!(!opened.at_several_heights());
    let model = read(&path);
    assert!(model.at_several_heights());
    let mut whole = Model::new();
    whole.import(Some(&bed()), &model, None).unwrap();
    assert_eq!(whole.objects().len(), 2);
    let mut whole = Model::new();
    let one = Model::as_one(std::slice::from_ref(&model)).unwrap();
    whole.import(Some(&bed()), &one, None).unwrap();
    assert_eq!(whole.objects().len(), 1);
    let (low, size) = stands(&whole, 0);
    near([low[2]; 3], [0.0; 3]);
    near(size, [10.0, 10.0, 20.0]);
}

#[test]
fn what_is_ten_times_the_bed_is_made_to_fit_it() {
    let dir = tempfile::tempdir().unwrap();
    let size = |side: f32| {
        read(&block(
            dir.path(),
            "large.stl",
            [0.0; 3],
            [side, 10.0, 10.0],
        ))
    };
    assert_eq!(size(1900.0).too_large(&bed(), 0), None);
    assert!(!size(3960.0).too_large(&bed(), 0).unwrap().1);
    assert!(size(3.0e6).too_large(&bed(), 0).unwrap().1);
    let mut model = size(3960.0);
    let (times, _) = model.too_large(&bed(), 0).unwrap();
    model.shrink(0, times);
    let mut whole = Model::new();
    whole.import(Some(&bed()), &model, None).unwrap();
    near(stands(&whole, 0).1, [198.0, 0.5, 0.5]);
}

#[test]
fn heights_are_kept_with_auto_drop_off() {
    let dir = tempfile::tempdir().unwrap();
    for (foot, wanted) in [(7.0, 7.0), (-4.0, 0.0)] {
        let path = block(
            dir.path(),
            "up.stl",
            [0.0, 0.0, foot],
            [10.0, 10.0, foot + 10.0],
        );
        let mut model = read(&path);
        model.keep_heights();
        let mut whole = Model::new();
        whole.import(Some(&bed()), &model, None).unwrap();
        assert!(!whole.objects()[0].auto_drop());
        let low = stands(&whole, 0).0;
        assert!((low[2] - wanted).abs() < 1e-6, "{} is not {wanted}", low[2]);
    }
}

#[test]
fn a_printers_preferred_turn_is_taken_as_one_piece() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = read(&block(dir.path(), "long.stl", [0.0; 3], [30.0, 10.0, 5.0]));
    model.turn_all(90.0);
    let mut whole = Model::new();
    whole.import(Some(&bed()), &model, None).unwrap();
    near(stands(&whole, 0).1, [10.0, 30.0, 5.0]);
}

#[test]
fn objects_and_parts_are_converted_and_restored() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::new();
    let file = read(&block(dir.path(), "inch.stl", [0.0; 3], [1.0, 2.0, 3.0]));
    model.import(Some(&bed()), &file, None).unwrap();
    let id = model.objects()[0].id();
    let unit = |model: &Model, part: usize| {
        (model.objects()[0].shape().parts()[part].kept.as_deref())
            .and_then(|kept| kept.source_unit())
    };
    let inches = SourceUnit::Inches;
    model
        .convert_units(Some(&bed()), &[id], None, inches, false)
        .unwrap();
    assert_eq!(unit(&model, 0), Some(inches));
    let (low, size) = stands(&model, 0);
    near(size, [25.4, 50.8, 76.2]);
    near(low, [100.0 - 12.7, 100.0 - 25.4, 0.0]);
    // It is known again from the file it is saved to.
    let path = dir.path().join("inch.3mf");
    model.save(&path, &Saving::None, Some(&bed())).unwrap();
    let mut again = Model::open(&path).unwrap();
    assert_eq!(unit(&again, 0), Some(inches));
    let id = again.objects()[0].id();
    again
        .convert_units(Some(&bed()), &[id], None, inches, true)
        .unwrap();
    assert_eq!(unit(&again, 0), None);
    let (low, size) = stands(&again, 0);
    near(size, [1.0, 2.0, 3.0]);
    near(low, [99.5, 99.0, 0.0]);
}

#[test]
fn the_filament_set_for_objects_leaves_a_modifiers_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = Model::new();
    let file = read(&block(dir.path(), "block.stl", [0.0; 3], [9.0; 3]));
    model.import(Some(&bed()), &file, None).unwrap();
    let id = model.objects()[0].id();
    let mut add = |kind| {
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [3.0; 3]));
        let name = "one".to_owned();
        let transform = Transform::IDENTITY;
        let part = NewPart {
            name,
            kind,
            mesh,
            transform,
        };
        model.add_part(Some(&bed()), id, part).unwrap()
    };
    let (part, modifier) = (add(PartKind::Normal), add(PartKind::Modifier));
    for (of, filament) in [(part, 3), (modifier, 4)] {
        model
            .set_part_filament(Some(&bed()), id, &[of], Some(filament))
            .unwrap();
    }
    let prints = |model: &Model| -> Vec<usize> {
        (model.objects()[0].shape().parts().iter())
            .map(|part| part.filament)
            .collect()
    };
    assert_eq!(prints(&model), [1, 3, 4]);
    model.set_filaments(Some(&bed()), &[id], Some(2)).unwrap();
    assert_eq!(prints(&model), [2, 2, 4]);
    model.set_filaments(Some(&bed()), &[id], None).unwrap();
    assert_eq!(prints(&model), [1, 1, 4]);
}
