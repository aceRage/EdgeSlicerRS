//! STEP files opened as the reference opens them: one object named after
//! the file, a part for each body (Format/STEP.cpp `load_step`).

use std::path::{Path, PathBuf};

use edge_config::Settings;
use edge_engine::{Arrange, Chosen, Fineness, Model, Overrides, open, open_step, open_to_slice};

fn file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("edge-step")
        .join("tests")
        .join("files")
        .join(name)
}

/// The names and volumes of the parts of the one object in a file.
fn parts(model: &Model) -> Vec<(String, f64)> {
    let [object] = model.objects() else {
        panic!("{} objects", model.objects().len());
    };
    (object.shape().parts().iter())
        .map(|part| {
            let name = part.name.clone().unwrap_or_default();
            (name, part.mesh.signed_volume())
        })
        .collect()
}

#[test]
fn an_assembly_is_one_object_with_a_part_for_each_body() {
    let model = Model::open(&file("assembly.step")).unwrap();
    assert_eq!(model.objects()[0].name(), "assembly.step");
    let parts = parts(&model);
    let names: Vec<&str> = parts.iter().map(|(name, _)| &**name).collect();
    assert_eq!(names, ["plate", "Zapfen ä阿", "Zapfen ä阿"]);
    let volume: f64 = parts.iter().map(|(_, volume)| volume).sum();
    assert!((volume - 1426.2).abs() < 0.5, "{volume}");
}

#[test]
fn solids_of_one_product_are_split_when_asked() {
    let path = file("two_solids.step");
    let whole = Model::open(&path).unwrap();
    assert_eq!(parts(&whole).len(), 1);
    let split = Model::from(open_step(&path, Fineness::default(), true).unwrap());
    let names: Vec<String> = parts(&split).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names.len(), 2);
    assert!(names[0].ends_with("-SOLID-1") && names[1].ends_with("-SOLID-2"));
}

#[test]
fn it_stands_on_the_bed_and_is_sliced() {
    // The ending of the name in capitals, as some systems write it.
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("BLOCK.STP");
    std::fs::copy(file("block.step"), &path).unwrap();
    let settings = Settings::from_json(
        r#"{"machine_start_gcode": "G28", "printable_area": ["0x0", "200x0", "200x200", "0x200"],
            "nozzle_diameter": ["0.4"], "printable_height": "200", "skirt_loops": "0",
            "brim_type": "no_brim"}"#,
    )
    .unwrap();
    let chosen = Chosen {
        machine: Some(("a printer".into(), settings)),
        ..Chosen::default()
    };
    let opened = open_to_slice(&path, None, Arrange::Auto, &chosen, &Overrides::default()).unwrap();
    assert!(opened.notes.is_empty(), "{:?}", opened.notes);
    let (low, high) = opened.loaded.bounds;
    let size = [0, 1, 2].map(|k| high[k] - low[k]);
    assert!(low[2].abs() < 1e-4, "{low:?}");
    let mut sorted = size;
    sorted.sort_by(f32::total_cmp);
    assert!(
        (sorted[0] - 10.0).abs() < 1e-3 && (sorted[2] - 30.0).abs() < 1e-3,
        "{size:?}"
    );
    // In the middle of the bed.
    for k in 0..2 {
        let middle = 0.5 * (high[k] + low[k]);
        assert!((middle - 100.0).abs() < 1.0, "{low:?} {high:?}");
    }
}

#[test]
fn what_is_wrong_with_a_file_is_said() {
    let folder = tempfile::tempdir().unwrap();
    let whole = std::fs::read_to_string(file("block.step")).unwrap();
    let write = |name: &str, text: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    // One of its six faces left out: opened, and noted.
    let open_box = write("open.step", &whole.replace("(#71,#80,", "(#80,"));
    let opened = open(&open_box, None).unwrap();
    assert!(
        opened.notes().len() == 1 && opened.notes()[0].contains("is not closed"),
        "{:?}",
        opened.notes()
    );
    // A face that links to nothing: an error with the file and the entity.
    let broken = write("broken.step", &whole.replace("(#71,#80,", "(#71,#99999,"));
    let error = open(&broken, None).err().unwrap().to_string();
    assert!(
        error.contains("broken.step") && error.contains('#'),
        "{error}"
    );
    assert!(open(&write("no.stp", "solid x"), None).is_err());
    assert!(open(&file("block.step"), Some(2)).is_err());
}
