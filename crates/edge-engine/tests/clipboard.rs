//! Copying objects and parts to paste them, in the project they are of and
//! in another.

use std::path::{Path, PathBuf};

use edge_3mf::PartKind;
use edge_engine::{Bed, Model, NewPart, Transform};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

fn cube(size: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(cuboid([0.0; 3], size))
}

fn block(dir: &Path, name: &str, size: [f32; 3]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, edge_mesh::stl::to_binary(&cube(size))).unwrap();
    path
}

/// A project with a block on its plate, and the block's copy.
fn project(size: [f32; 3]) -> (Model, u64) {
    let dir = tempfile::tempdir().unwrap();
    let file = Model::open(&block(dir.path(), "block.stl", size)).unwrap();
    let mut model = Model::default();
    let copy = model.import(Some(&BED), &file, None).unwrap()[0];
    (model, copy)
}

fn moved(model: &mut Model, copy: u64, by: [f64; 3]) {
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    let to = scene.then(&Transform::translation(by));
    model.set_transforms(Some(&BED), &[(copy, to)]).unwrap();
}

fn reach(model: &Model, copy: u64) -> [[f64; 3]; 2] {
    model.in_scene(Some(&BED), copy).unwrap().1.unwrap()
}

/// The box round a part as it stands in a copy.
fn part_reach(model: &Model, copy: u64, part: u64) -> [[f64; 3]; 2] {
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    let holds =
        |object: &&edge_engine::ModelObject| object.copies().iter().any(|held| held.id() == copy);
    let shape = model.objects().iter().find(holds).unwrap().shape();
    let at = shape.part_ids().iter().position(|id| *id == part).unwrap();
    let part = &shape.parts()[at];
    let placed = part.transform.then(&scene);
    let mut reach = [[f64::MAX; 3], [f64::MIN; 3]];
    for vertex in &part.mesh.vertices {
        let point = placed.apply(vertex.map(f64::from));
        for axis in 0..3 {
            reach[0][axis] = reach[0][axis].min(point[axis]);
            reach[1][axis] = reach[1][axis].max(point[axis]);
        }
    }
    reach
}

fn near(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> bool {
    let (a, b) = (a.as_flattened(), b.as_flattened());
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn what_was_cut_is_pasted_where_it_stood() {
    let (mut model, copy) = project([20.0, 10.0, 5.0]);
    moved(&mut model, copy, [40.0, -30.0, 0.0]);
    let stood = reach(&model, copy);
    let copied = model.copy_out(Some(&BED), &[copy]).unwrap();
    model.remove(Some(&BED), &[copy]).unwrap();
    assert!(model.objects().is_empty());
    let made = model.paste(Some(&BED), &copied, None).unwrap();
    assert!(near(reach(&model, made[0]), stood));
    assert_eq!(model.objects()[0].name(), "block.stl");
    // Again: beside it, for the place is taken.
    let made = model.paste(Some(&BED), &copied, None).unwrap();
    let [low, high] = reach(&model, made[0]);
    let clear = |axis: usize| high[axis] < stood[0][axis] || low[axis] > stood[1][axis];
    assert!(clear(0) || clear(1));
}

#[test]
fn a_height_is_pasted_and_cloned_with_the_object() {
    let (mut model, copy) = project([20.0, 10.0, 5.0]);
    let object = model.objects()[0].id();
    // Sunk with "Auto-Drop" on, in the air with it off.
    moved(&mut model, copy, [0.0, 0.0, -2.0]);
    for height in [-2.0, 7.0] {
        if height > 0.0 {
            model.set_auto_drop(Some(&BED), &[object], false).unwrap();
            moved(&mut model, copy, [0.0, 0.0, 9.0]);
        }
        let copied = model.copy_out(Some(&BED), &[copy]).unwrap();
        let mut made = model.paste(Some(&BED), &copied, None).unwrap();
        made.extend(model.clone_copies(Some(&BED), &[copy], None).unwrap());
        for copy in made {
            let low = reach(&model, copy)[0][2];
            assert!((low - height).abs() < 1e-6, "{low} for {height}");
        }
    }
}

#[test]
fn objects_go_to_another_project_with_the_filaments_there_are() {
    let (mut model, copy) = project([20.0, 10.0, 5.0]);
    let object = model.objects()[0].id();
    model.set_filament(Some(&BED), object, 3).unwrap();
    let mut copied = model.copy_out(Some(&BED), &[copy]).unwrap();
    assert_eq!(copied.names(), ["block.stl"]);
    let mut other = Model::default();
    assert_eq!(copied.clone().fit_filaments(3), None);
    let short = Some((3, vec!["block.stl".to_owned()]));
    assert_eq!(copied.fit_filaments(2), short);
    other.paste(Some(&BED), &copied, None).unwrap();
    assert_eq!(other.objects()[0].shape().parts()[0].filament, 1);
    // What it was copied from is as it was.
    assert_eq!(model.objects()[0].shape().parts()[0].filament, 3);
}

#[test]
fn parts_stay_in_place_in_an_object_alike_and_go_beside_another() {
    let (mut model, copy) = project([20.0, 10.0, 5.0]);
    let object = model.objects()[0].id();
    let hole = NewPart {
        name: "hole".into(),
        kind: PartKind::Negative,
        mesh: cube([4.0, 4.0, 5.0]),
        transform: Transform::translation([2.0, 3.0, 0.0]),
    };
    let part = model.add_part(Some(&BED), object, hole).unwrap();
    let copied = model.copy_parts_out(Some(&BED), copy, &[part]).unwrap();
    assert!(copied.is_parts());
    assert_eq!(copied.names(), ["hole"]);
    assert!(model.paste(Some(&BED), &copied, None).is_err());

    // Into the object itself, and into a clone of it: where it is.
    let stood = part_reach(&model, copy, part);
    let again = model.paste_parts(Some(&BED), &copied, copy).unwrap();
    assert!(near(part_reach(&model, copy, again[0]), stood));
    let clone = model.clone_copies(Some(&BED), &[copy], None).unwrap()[0];
    let there = model.paste_parts(Some(&BED), &copied, clone).unwrap();
    let (from, to) = (reach(&model, copy), reach(&model, clone));
    let along = |axis: usize| to[0][axis] - from[0][axis];
    let shifted = stood.map(|end| std::array::from_fn(|axis| end[axis] + along(axis)));
    assert!(near(part_reach(&model, clone, there[0]), shifted));

    // Into another object, turned a quarter and twice as large: beside its
    // right front corner, its own size.
    let (mut other, copy) = project([30.0, 30.0, 30.0]);
    let (scene, _) = other.in_scene(Some(&BED), copy).unwrap();
    let quarter = Transform {
        rows: [[0.0, 2.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 2.0], [0.0; 3]],
    };
    let to = quarter.then(&scene);
    other.set_transforms(Some(&BED), &[(copy, to)]).unwrap();
    let made = other.paste_parts(Some(&BED), &copied, copy).unwrap();
    let [low, high] = reach(&other, copy);
    let beside = [
        [high[0], low[1], low[2]],
        [high[0] + 4.0, low[1] + 4.0, low[2] + 5.0],
    ];
    assert!(near(part_reach(&other, copy, made[0]), beside));
}
