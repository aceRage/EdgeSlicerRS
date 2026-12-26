//! A choice by a name neither program knows: the setting's default is used
//! in its place, as in the reference, and it is said, whatever set it.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Value, Vendor};
use edge_engine::{Bed, Chosen, Job, Model, NozzleEdits, Overrides};
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn block() -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([130.0, 130.0, 0.0], [142.0, 142.0, 2.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    Model::open(&path).unwrap()
}

/// The U1 with two PLAs.
fn presets() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    }
}

fn prepared(model: &Model, chosen: &Chosen, overrides: &Overrides) -> Job {
    edge_engine::prepare(model.place(None).unwrap(), chosen, overrides).unwrap()
}

/// What is said of names that are not known.
fn said(job: &Job) -> Vec<&str> {
    (job.remarks.iter().map(String::as_str))
        .filter(|note| note.contains("was not recognized"))
        .collect()
}

fn one(text: &str) -> Value {
    Value::One(text.to_owned())
}

#[test]
fn presets_and_what_is_set_by_hand_get_the_default() {
    let model = block();
    let plain = prepared(&model, &presets(), &Overrides::default());
    assert!(said(&plain).is_empty(), "{:?}", plain.remarks);

    let mut chosen = presets();
    let (process, settings) = chosen.process.as_mut().unwrap();
    settings.insert("support_type", one("organic(auto)"));
    let process = process.clone();
    let overrides = Overrides {
        settings: Settings::from_json(r#"{"draft_shield": "tall", "seam_position": "back"}"#)
            .unwrap(),
        ..Overrides::default()
    };
    let job = prepared(&model, &chosen, &overrides);
    assert_eq!(
        said(&job),
        [
            format!(
                "support_type of process \"{process}\": the value \"organic(auto)\" was not recognized, \"normal(auto)\" is used instead"
            ),
            "draft_shield: the value \"tall\" was not recognized, \"disabled\" is used instead"
                .to_owned(),
        ]
    );
    assert_eq!(job.settings.text("support_type"), Some("normal(auto)"));
    assert_eq!(job.settings.text("draft_shield"), Some("disabled"));
    assert_eq!(job.settings.text("seam_position"), Some("back"));

    // Where they are wanted to save or to show, they are as they are.
    let as_set = Overrides {
        as_set: true,
        ..overrides
    };
    let job = prepared(&model, &chosen, &as_set);
    assert!(said(&job).is_empty());
    assert_eq!(job.settings.text("draft_shield"), Some("tall"));
}

#[test]
fn a_filaments_own_preset_loses_its_own_entry_alone() {
    let mut chosen = presets();
    let list = |text: &str| Value::Many(vec![text.to_owned()]);
    chosen.filaments[0]
        .1
        .insert("filament_z_hop_types", list("Round Lift"));
    chosen.filaments[1]
        .1
        .insert("filament_z_hop_types", list("Spiral Lift"));
    chosen.filaments[1].0 = "Another".to_owned();
    let job = prepared(&block(), &chosen, &Overrides::default());
    assert_eq!(
        said(&job),
        [
            "filament_z_hop_types of filament \"Generic PLA @U1 0.4 nozzle\": the value \"Round Lift\" was not recognized, the printer's own is used instead"
        ]
    );
    let lifts = job.settings.texts("filament_z_hop_types").unwrap();
    assert_eq!(lifts, ["nil", "Spiral Lift"]);
}

#[test]
fn what_an_object_a_part_or_a_nozzle_sets_is_looked_at_too() {
    let mut model = block();
    let object = model.objects()[0].id();
    let part = model.objects()[0].shape().part_ids()[0];
    let set = |key: &str, name: &str| [(key.to_owned(), Some(name.to_owned()))];
    (model.set_object_settings(Some(&U1), object, &set("seam_position", "front"))).unwrap();
    (model.set_part_settings(Some(&U1), object, part, &set("ironing_type", "all"))).unwrap();
    let overrides = Overrides {
        nozzle_edits: NozzleEdits::read(&["T2\nwall_sequence = outside in".to_owned()]),
        ..Overrides::default()
    };
    let job = prepared(&model, &presets(), &overrides);
    let said = said(&job).join("\n");
    for note in [
        "seam_position of object \"block.stl\": the value \"front\" was not recognized, \"aligned\" is used instead",
        "ironing_type of a part of object \"block.stl\": the value \"all\" was not recognized, \"no ironing\" is used instead",
        "wall_sequence of nozzle T2's own changes: the value \"outside in\" was not recognized, \"inner wall/outer wall\" is used instead",
    ] {
        assert!(said.contains(note), "{said}");
    }
    let own = &job.loaded.own[0];
    let aligned = ("seam_position".to_owned(), "aligned".to_owned());
    assert!(own.settings.contains(&aligned), "{:?}", own.settings);
    let flat = ("ironing_type".to_owned(), "no ironing".to_owned());
    assert!(own.volumes[0].settings.contains(&flat));
}

fn projects_under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            projects_under(&path, found);
        } else if (path.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("3mf")) {
            found.push(path);
        }
    }
}

/// Nothing in the reference's own projects, on any of their plates, is by a
/// name that is not known.
#[test]
fn the_references_projects_choose_by_names_that_are_known() {
    let mut paths = Vec::new();
    for dir in ["tests", "resources"] {
        projects_under(&reference(dir), &mut paths);
    }
    paths.sort();
    let (mut plates, mut found) = (0, Vec::new());
    for path in &paths {
        let Ok(opened) = edge_engine::open(path, None) else {
            continue;
        };
        let ids = opened.plates();
        let ids = match ids.is_empty() {
            true => vec![None],
            false => ids.into_iter().map(Some).collect(),
        };
        for plate in ids {
            // A plate with nothing on it is none to prepare.
            let Ok(loaded) = edge_engine::open(path, plate).and_then(|it| it.place()) else {
                continue;
            };
            let job = edge_engine::prepare(loaded, &Chosen::default(), &Overrides::default());
            let Ok(job) = job else { continue };
            plates += 1;
            let name = path.file_name().unwrap().to_string_lossy();
            found.extend((said(&job).iter()).map(|note| format!("{name} {plate:?}: {note}")));
        }
    }
    println!("{plates} plates of {} projects", paths.len());
    assert!(
        plates >= 30,
        "only {plates} plates of {} projects",
        paths.len()
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}
