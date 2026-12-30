//! The objects of "Image to object..." on the plates, in a project, and
//! made again.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use edge_engine::{Bed, ImageObject, ImageObjectPart, ImageRecipe, Model, Saving};
use edge_mesh::{Mesh, Transform, primitives};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

fn cuboid(size: [f64; 3]) -> Mesh {
    Mesh::from_triangle_soup(primitives::cuboid([0.0; 3], size.map(|v| v as f32)))
}

fn block(size: [f64; 3], filament: Option<usize>, name: &str) -> ImageObjectPart {
    ImageObjectPart {
        name: name.to_owned(),
        mesh: cuboid(size),
        filament,
    }
}

fn recipe(group: &str, index: u32) -> Option<Arc<ImageRecipe>> {
    Some(Arc::new(ImageRecipe {
        group: group.to_owned(),
        index,
        name: "duck".to_owned(),
        settings: Default::default(),
        picture: Arc::new(b"a small picture".to_vec()),
    }))
}

const GROUP: &str = "0123456789abcdef";

/// A base, and a lid with a picture, `side` wide.
fn a_box(side: f64) -> Vec<ImageObject> {
    vec![
        ImageObject {
            name: "duck - Box".to_owned(),
            filament: Some(2),
            parts: vec![block([side, side, 25.0], None, "duck - Box")],
            recipe: recipe(GROUP, 0),
        },
        ImageObject {
            name: "duck - Lid".to_owned(),
            filament: Some(2),
            parts: vec![
                block([side, side, 6.0], None, "duck - Lid"),
                block([5.0, 5.0, 0.6], Some(3), "Colour 1"),
            ],
            recipe: recipe(GROUP, 1),
        },
    ]
}

fn box_of(model: &Model, copy: u64) -> [[f64; 3]; 2] {
    let reach = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    [reach[0], reach[1]]
}

fn middle([low, high]: [[f64; 3]; 2]) -> [f64; 2] {
    [0, 1].map(|k| (low[k] + high[k]) / 2.0)
}

#[track_caller]
fn near(a: [f64; 2], b: [f64; 2]) {
    assert!(
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01,
        "{a:?} is not {b:?}"
    );
}

#[test]
fn a_box_and_its_lid_stand_beside_each_other() {
    let mut model = Model::new();
    let copies = model
        .add_image_objects(Some(&BED), None, a_box(40.0))
        .unwrap();
    let [base, lid] = [0, 1].map(|i| box_of(&model, copies[i]));
    near(middle(base), [135.0, 135.0]);
    assert!(base[0][2].abs() < 1e-6 && lid[0][2].abs() < 1e-6);
    let gap = lid[0][0] - base[1][0];
    assert!((7.9..12.0).contains(&gap), "{gap}");
    let object = &model.objects()[1];
    assert_eq!(object.name(), "duck - Lid");
    assert_eq!(object.filament(), Some(2));
    assert_eq!(object.shape().filaments(), [2, 3]);
    assert!(
        model
            .add_image_objects(Some(&BED), None, Vec::new())
            .is_err()
    );
}

fn entry(path: &Path, name: &str) -> bool {
    let file = std::fs::File::open(path).unwrap();
    let archive = zip::ZipArchive::new(file).unwrap();
    archive.index_for_name(name).is_some()
}

#[test]
fn what_they_were_made_of_is_kept_in_the_project() {
    let mut model = Model::new();
    model.add_primitive(Some(&BED), None, "Cube", None).unwrap();
    model
        .add_image_objects(Some(&BED), None, a_box(40.0))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("box.3mf");
    model.save(&file, &Saving::None, Some(&BED)).unwrap();
    let again = Model::open(&file).unwrap();
    let recipes = |model: &Model| -> Vec<_> {
        (model.objects().iter())
            .map(|object| object.image_recipe().cloned())
            .collect()
    };
    assert_eq!(recipes(&again), recipes(&model));
    assert_eq!(recipes(&again), [None, recipe(GROUP, 0), recipe(GROUP, 1)]);
    // Not in a project without such objects.
    let name = "Metadata/edgeslicer_image_objects.json";
    assert!(entry(&file, name));
    let mut plain = again.clone();
    for object in 0..2 {
        let copy = plain.objects()[2 - object].copies()[0].id();
        plain.remove(Some(&BED), &[copy]).unwrap();
    }
    plain.save(&file, &Saving::None, Some(&BED)).unwrap();
    assert!(!entry(&file, name));
}

#[test]
fn a_project_opens_without_what_cannot_be_read_of_it() {
    let mut model = Model::new();
    model
        .add_image_objects(Some(&BED), None, a_box(40.0))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (good, bad) = (dir.path().join("good.3mf"), dir.path().join("bad.3mf"));
    model.save(&good, &Saving::None, Some(&BED)).unwrap();
    let mut from = zip::ZipArchive::new(std::fs::File::open(&good).unwrap()).unwrap();
    let mut to = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
    for at in 0..from.len() {
        let mut file = from.by_index(at).unwrap();
        let name = file.name().unwrap().into_owned();
        let options = zip::write::SimpleFileOptions::default();
        to.start_file(&name, options).unwrap();
        if name.ends_with("image_objects.json") {
            // Not even text.
            std::io::Write::write_all(&mut to, &[0xff, 0xfe, b'{', 0]).unwrap();
        } else {
            std::io::copy(&mut file, &mut to).unwrap();
        }
    }
    to.finish().unwrap();
    let opened = Model::open(&bad).unwrap();
    assert_eq!(opened.objects().len(), 2);
    assert!((opened.objects().iter()).all(|object| object.image_recipe().is_none()));
}

#[test]
fn a_box_is_made_again_where_it_is() {
    let bed = Some(&BED);
    let mut model = Model::new();
    let copies = model.add_image_objects(bed, None, a_box(40.0)).unwrap();
    // The base turned, with a setting of its own, the lid moved.
    let base = model.objects()[0].id();
    let (sin, cos) = 0.5f64.sin_cos();
    let mut turned = Transform::IDENTITY;
    turned.rows[0] = [cos, sin, 0.0];
    turned.rows[1] = [-sin, cos, 0.0];
    let to = |x: f64, y: f64| turned.then(&Transform::translation([x, y, 12.5]));
    model
        .set_transforms(bed, &[(copies[0], to(60.0, 70.0))])
        .unwrap();
    model
        .set_object_settings(bed, base, &[("wall_loops".into(), Some("5".into()))])
        .unwrap();
    let before = [0, 1].map(|i| middle(box_of(&model, copies[i])));
    near(before[0], [60.0, 70.0]);

    let now = model.replace_image_objects(bed, base, a_box(60.0)).unwrap();
    assert_eq!(now, copies);
    for (copy, before) in now.iter().zip(before) {
        let reach = box_of(&model, *copy);
        near(middle(reach), before);
        assert!(reach[0][2].abs() < 1e-6);
    }
    let settings = model.objects()[0].settings();
    assert!(settings.contains(&("wall_loops".to_owned(), "5".to_owned())));

    // A cutter now: the lid goes; and a box again: a lid is added.
    let mut cutter = a_box(50.0);
    cutter.truncate(1);
    model.replace_image_objects(bed, base, cutter).unwrap();
    assert_eq!(model.objects().len(), 1);
    near(middle(box_of(&model, copies[0])), before[0]);
    model.replace_image_objects(bed, base, a_box(40.0)).unwrap();
    assert_eq!(model.objects().len(), 2);
    assert!(model.replace_image_objects(bed, base, Vec::new()).is_err());

    // The lid alone, made a cutter: in the lid's place.
    let lid = model.objects()[1].id();
    let place = middle(box_of(&model, model.objects()[1].copies()[0].id()));
    model.remove(bed, &[copies[0]]).unwrap();
    let mut cutter = a_box(50.0);
    cutter.truncate(1);
    let now = model.replace_image_objects(bed, lid, cutter).unwrap();
    assert_eq!(model.objects().len(), 1);
    near(middle(box_of(&model, now[0])), place);
}

#[test]
fn copies_are_told_apart_by_their_order() {
    let bed = Some(&BED);
    let mut model = Model::new();
    let copies = model.add_image_objects(bed, None, a_box(20.0)).unwrap();
    model.clone_copies(bed, &copies, None).unwrap();
    model.clone_copies(bed, &copies[1..], None).unwrap();
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    let group = |at: usize| model.image_group(ids[at]).unwrap();
    assert_eq!(group(0), BTreeMap::from([(0, ids[0]), (1, ids[1])]));
    assert_eq!(group(3), BTreeMap::from([(0, ids[2]), (1, ids[3])]));
    assert_eq!(group(4), BTreeMap::from([(1, ids[4])]));

    model.add_primitive(bed, None, "Cube", None).unwrap();
    let cube = model.objects()[5].id();
    assert!(model.image_group(cube).unwrap().is_empty());
    assert!(model.replace_image_objects(bed, cube, a_box(20.0)).is_err());
}

#[test]
fn a_piece_of_one_is_not_made_of_the_picture() {
    let bed = Some(&BED);
    let mut model = Model::new();
    let mut two: Mesh = cuboid([10.0; 3]);
    two.append(
        &cuboid([10.0; 3]),
        &Transform::translation([30.0, 0.0, 0.0]),
    );
    let mut objects = a_box(20.0);
    objects.truncate(1);
    objects[0].parts[0].mesh = two;
    model.add_image_objects(bed, None, objects).unwrap();
    let object = model.objects()[0].id();
    assert!(model.objects()[0].image_recipe().is_some());
    model.split_to_objects(bed, object).unwrap();
    assert_eq!(model.objects().len(), 2);
    assert!((model.objects().iter()).all(|object| object.image_recipe().is_none()));
}
