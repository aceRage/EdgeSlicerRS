//! Parts that came from STEP files, exported again: with the surfaces of
//! their files as long as they are still theirs, and as flat faces with a
//! word of why when they are not.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use edge_engine::{CutOptions, Model, Saving, StepOf, export_step, open};
use edge_mesh::Transform;
use edge_step::{Fineness, StepFile, Written};

/// The round of the fixture is 10 wide and 12 high.
const ROUND: f64 = std::f64::consts::PI * 25.0 * 12.0;
const CHANGED: &str = "the part or its source STEP file was changed since";

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../edge-step/tests/files")
        .join(format!("{name}.step"));
    std::fs::read_to_string(path).unwrap()
}

/// A fixture in a folder of its own, and the model the app makes of it.
fn imported(dir: &Path, name: &str) -> (PathBuf, Model) {
    let path = dir.join(format!("{name}.step"));
    std::fs::write(&path, fixture(name)).unwrap();
    let model = read(&path);
    (path, model)
}

fn read(path: &Path) -> Model {
    let mut file = Model::as_read(open(path, None).unwrap());
    file.note_sources();
    let mut model = Model::new();
    model.import(None, &file, None).unwrap();
    model
}

fn first(model: &Model) -> u64 {
    model.objects()[0].copies()[0].id()
}

struct Out {
    written: Written,
    text: String,
    /// Each part's name, volume and box.
    parts: Vec<(String, f64, [[f32; 3]; 2])>,
}

fn out(model: &Model, dir: &Path) -> Out {
    let path = dir.join("out.step");
    let stop = AtomicBool::new(false);
    let written = export_step(model, StepOf::All, &[], &path, &stop).unwrap();
    let fine = Fineness {
        linear: 0.0002,
        angular: 0.05,
    };
    let parts = StepFile::open(&path).unwrap().parts(fine, false).unwrap();
    Out {
        written,
        text: std::fs::read_to_string(&path).unwrap(),
        parts: (parts.into_iter())
            .map(|part| {
                let (low, high) = part.mesh.bounds().unwrap();
                (part.name, part.mesh.signed_volume(), [low, high])
            })
            .collect(),
    }
}

/// The model's one part came out as flat faces, for this reason.
fn flat(model: &Model, dir: &Path, why: &str, volume: f64) {
    let out = out(model, dir);
    assert_eq!(out.written.exact, 0, "{why}");
    let name = model.objects()[0].name();
    let said = format!("{name}: exported from its mesh ({why})");
    assert_eq!(out.written.warnings[0], said);
    assert!(!out.text.contains("CYLINDRICAL_SURFACE"), "{why}");
    let volumes: f64 = out.parts.iter().map(|part| part.1).sum();
    assert!((volumes / volume - 1.0).abs() < 2e-3, "{why}: {volumes}");
}

#[test]
fn an_imported_part_keeps_its_surfaces_however_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut model) = imported(dir.path(), "cylinder_seam");
    let copy = first(&model);
    let (s, c) = 0.6f64.sin_cos();
    let turned = Transform {
        rows: [
            [1.0, 0.0, 0.0],
            [0.0, c, s],
            [0.0, -s, c],
            [70.0, 41.0, 30.0],
        ],
    };
    model.set_transforms(None, &[(copy, turned)]).unwrap();
    model.clone_copies(None, &[copy], None).unwrap();
    let check = |model: &Model| {
        let out = out(model, dir.path());
        assert_eq!((out.written.parts, out.written.exact), (2, 2));
        assert_eq!(out.written.faces, 6);
        assert!(
            out.written.warnings.is_empty(),
            "{:?}",
            out.written.warnings
        );
        assert_eq!(out.text.matches("=CYLINDRICAL_SURFACE(").count(), 2);
        for (_, volume, _) in &out.parts {
            assert!((volume / ROUND - 1.0).abs() < 1e-4, "{volume}");
        }
        // Where the meshes are.
        for (object, part) in model.objects().iter().zip(&out.parts) {
            let mut there = edge_mesh::Mesh::default();
            let (own, copy) = (&object.shape().parts()[0], &object.copies()[0]);
            there.append(&own.mesh, &own.transform.then(&copy.world()));
            let (low, high) = there.bounds().unwrap();
            for k in 0..3 {
                assert!((low[k] - part.2[0][k]).abs() < 0.01, "{low:?} {:?}", part.2);
                assert!(
                    (high[k] - part.2[1][k]).abs() < 0.01,
                    "{high:?} {:?}",
                    part.2
                );
            }
        }
        out.text
    };
    let text = check(&model);
    // Saved, closed and opened again.
    let project = dir.path().join("project.3mf");
    model.save(&project, &Saving::None, None).unwrap();
    let again = Model::open(&project).unwrap();
    assert_eq!(check(&again).len(), text.len());
}

#[test]
fn two_of_one_name_are_each_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let (_, model) = imported(dir.path(), "assembly");
    let exact = out(&model, dir.path());
    assert_eq!((exact.written.parts, exact.written.exact), (3, 3));
    assert_eq!(exact.parts[1].0, exact.parts[2].0);
    // The same by their meshes alone: a model that knows no file.
    let mut file = Model::as_read(open(&dir.path().join("assembly.step"), None).unwrap());
    let mut model = Model::new();
    file.drop_empty();
    model.import(None, &file, None).unwrap();
    let flat = out(&model, dir.path());
    assert_eq!(flat.written.exact, 0);
    assert!(flat.written.warnings.is_empty());
    for (a, b) in exact.parts.iter().zip(&flat.parts) {
        for (a, b) in a.2.as_flattened().iter().zip(b.2.as_flattened()) {
            assert!((a - b).abs() < 0.01, "{:?} {:?}", exact.parts, flat.parts);
        }
    }
    assert_ne!(exact.parts[1].2, exact.parts[2].2);
}

#[test]
fn what_is_not_the_files_any_more_is_flat_faces() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let (path, model) = imported(dir, "cylinder_seam");
    let copy = first(&model);
    let mirrored_or_scaled = "it was mirrored, scaled or skewed";
    let mut changed = model.clone();
    changed.mirror(None, &[copy], 0).unwrap();
    flat(&changed, dir, mirrored_or_scaled, ROUND);
    let mut changed = model.clone();
    let own = model.objects()[0].copies()[0].transform();
    changed
        .set_transforms(None, &[(copy, Transform::scaling(1.5).then(&own))])
        .unwrap();
    flat(&changed, dir, mirrored_or_scaled, ROUND * 1.5f64.powi(3));

    // The file is another one now, is no file any more, and is gone.
    let text = fixture("cylinder_seam");
    std::fs::write(&path, text.replace("12.)", "12.1)")).unwrap();
    flat(&model, dir, CHANGED, ROUND);
    std::fs::write(&path, &text[..text.len() / 2]).unwrap();
    let said = &out(&model, dir).written.warnings[0];
    assert!(
        said.contains("its source STEP file cannot be read: "),
        "{said}"
    );
    std::fs::remove_file(&path).unwrap();
    let gone = format!("its source STEP file is gone: {}", path.display());
    flat(&model, dir, &gone, ROUND);
}

/// What is made for others names the file without its folder: it is not
/// looked for, wherever the program runs.
#[test]
fn a_file_without_its_folder_is_not_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    let (_, model) = imported(dir.path(), "cylinder_seam");
    let project = dir.path().join("project.3mf");
    let layout = edge_3mf::Layout::Core;
    (model.save_as(&project, &Saving::None, None, layout)).unwrap();
    let model = Model::open(&project).unwrap();
    let why = "the project does not say the folder of its source STEP file";
    flat(&model, dir.path(), why, std::f64::consts::PI * 300.0);
}

#[test]
fn a_cut_part_is_flat_faces() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut model) = imported(dir.path(), "cylinder_seam");
    let copy = first(&model);
    let (_, reach) = model.in_scene(None, copy).unwrap();
    let [low, high] = reach.unwrap();
    let mut plane = Transform::IDENTITY;
    plane.rows[3] = [0, 1, 2].map(|k| 0.5 * (low[k] + high[k]));
    let options = CutOptions {
        keep_upper: false,
        keep_lower: true,
        ..CutOptions::default()
    };
    model.cut(None, copy, &plane, &options).unwrap();
    let out = out(&model, dir.path());
    assert_eq!((out.written.parts, out.written.exact), (1, 0));
    assert!((out.parts[0].1 / (0.5 * ROUND) - 1.0).abs() < 2e-3);
    // A piece knows no file any more, so there is nothing to say of one.
    assert!(out.written.warnings.is_empty());
}
