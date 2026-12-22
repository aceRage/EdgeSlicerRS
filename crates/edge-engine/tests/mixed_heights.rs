//! Objects of different layer heights over one prime tower: its layers
//! follow the finest object, and a layer that comes too soon above the
//! tower's last is purged down there (MixedLayeringTower.cpp
//! `mixed_layering_tower_ladder`).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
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

fn u1() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle");
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament.clone(), filament],
    }
}

/// Two blocks 20 mm apart, the second in filament 2 and in layers of
/// `height`.
fn blocks(height: &str) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let mut soup = cuboid([120.0, 120.0, 0.0], [132.0, 135.0, 1.4]).to_vec();
    soup.extend(cuboid([152.0, 120.0, 0.0], [164.0, 135.0, 1.4]));
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&U1), object).unwrap();
    let second = model.objects()[1].id();
    model.set_filament(Some(&U1), second, 2).unwrap();
    model
        .set_object_settings(
            Some(&U1),
            second,
            &[("layer_height".into(), Some(height.into()))],
        )
        .unwrap();
    model
}

/// The heights the file lays the tower at, and all its layers' tops, in
/// µm; and what is said of the plate.
fn heights(model: &Model) -> (BTreeSet<i64>, BTreeSet<i64>, Vec<String>) {
    let overrides = Overrides {
        settings: Settings::from_json(r#"{"initial_layer_print_height": "0.2"}"#).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = sliced.notes().cloned().collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    let um = |text: &str| (text.trim().parse::<f64>().unwrap() * 1000.0).round() as i64;
    let (mut tower, mut layers) = (BTreeSet::new(), BTreeSet::new());
    let (mut on_tower, mut z, mut relative) = (false, 0, false);
    for line in text.lines() {
        if let Some(top) = line.strip_prefix(";Z:") {
            layers.insert(um(top));
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            on_tower = name == "Prime tower";
        } else if line.starts_with("G91") {
            relative = true;
        } else if line.starts_with("G90") {
            relative = false;
        } else if line.starts_with("G1 ") && !relative {
            let word = |letter: char| {
                (line.split(';').next().unwrap().split_whitespace())
                    .find_map(|word| word.strip_prefix(letter))
            };
            if let Some(to) = word('Z') {
                z = um(to);
            }
            if on_tower && word('X').is_some() && word('E').is_some_and(|e| !e.starts_with('-')) {
                tower.insert(z);
            }
        }
    }
    (tower, layers, notes)
}

#[test]
fn the_tower_follows_the_finest_object_and_takes_in_what_comes_between() {
    let (tower, layers, notes) = heights(&blocks("0.12"));
    let of = |tops: &[i64]| tops.iter().copied().collect::<BTreeSet<i64>>();
    // 0.2 and every 0.2, with 0.2 and every 0.12.
    assert_eq!(
        layers,
        of(&[
            200, 320, 400, 440, 560, 600, 680, 800, 920, 1000, 1040, 1160, 1200, 1280, 1400
        ])
    );
    // The reference's test of its ladder has the first seven; from 0.80 it
    // repeats: 1.00 is 0.08 above 0.92, 1.20 0.04 above 1.16.
    assert_eq!(
        tower,
        of(&[200, 320, 440, 560, 680, 800, 920, 1040, 1160, 1280, 1400])
    );
    // One change each at 0.40, 0.60, 1.00 and 1.20.
    assert!(
        (notes.iter()).any(|note| note.contains("needs 4 extra tool changes")),
        "{notes:#?}"
    );
}

#[test]
fn objects_of_one_height_have_a_tower_layer_each() {
    let (tower, layers, notes) = heights(&blocks("0.2"));
    assert!(!(notes.iter()).any(|note| note.contains("extra tool changes")));
    assert_eq!(layers.len(), 7);
    assert_eq!(tower, layers);
}
