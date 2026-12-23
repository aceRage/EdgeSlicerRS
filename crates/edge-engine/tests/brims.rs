//! What holds a part down and keeps draughts off it, sliced from a model:
//! brim ears a project has put by hand, a brim beside another object's
//! raft, and a skirt that goes on to the top as a shield.

use std::{
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Saving, Sliced, Unwatched};
use edge_extrusion::{ExtrusionLoop, Role};
use edge_geom::unscaled;
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Blocks 12 mm wide and 4 mm tall at these x, each an object of its own.
fn blocks(dir: &Path, at: &[f32]) -> Model {
    let soup = (at.iter()).flat_map(|x| cuboid([*x, 130.0, 0.0], [x + 12.0, 142.0, 4.0]));
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if at.len() > 1 {
        let object = model.objects()[0].id();
        model.split_to_objects(Some(&U1), object).unwrap();
    }
    assert_eq!(model.objects().len(), at.len());
    model
}

/// Sliced for a Snapmaker U1 with PLA, its presets as shipped but for
/// `set`; or why it was refused.
fn slice(model: &Model, set: &str) -> Result<Sliced, String> {
    let profiles: PathBuf =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle")],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .and_then(|job| edge_engine::slice(job, &Unwatched))
        .map_err(|error| error.to_string())
}

/// The model's file with brim ears put on its first object: x, y, z in the
/// object and a radius, each.
fn with_ears(dir: &Path, model: &Model, ears: &str) -> Model {
    let plain = dir.join("plain.3mf");
    model.save(&plain, &Saving::None, Some(&U1)).unwrap();
    let mut from = zip::ZipArchive::new(Cursor::new(std::fs::read(&plain).unwrap())).unwrap();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..from.len() {
        let mut entry = from.by_index(index).unwrap();
        let mut held = Vec::new();
        entry.read_to_end(&mut held).unwrap();
        let name = entry.name().unwrap().into_owned();
        to.start_file(name, options).unwrap();
        to.write_all(&held).unwrap();
    }
    to.start_file("Metadata/brim_ear_points.txt", options)
        .unwrap();
    write!(to, "brim_points_format_version=0\nobject_id=1|{ears}\n").unwrap();
    let path = dir.join("ears.3mf");
    std::fs::write(&path, to.finish().unwrap().into_inner()).unwrap();
    Model::open(&path).unwrap()
}

fn of(sliced: &Sliced, layer: usize, role: Role) -> Vec<&ExtrusionLoop> {
    (sliced.around[layer].iter())
        .filter(|line| line.role == role)
        .collect()
}

/// The points of some loops, in mm.
fn points(loops: &[&ExtrusionLoop]) -> Vec<(f64, f64)> {
    (loops.iter())
        .flat_map(|line| &line.polygon.points)
        .map(|point| (unscaled(point.x), unscaled(point.y)))
        .collect()
}

#[test]
fn ears_put_by_hand_are_laid_at_their_places_on_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let block = blocks(dir.path(), &[100.0]);
    // An object's own places are the model's: one ear at its left front
    // corner, one at the middle of its top, which is not on the bed.
    let model = with_ears(dir.path(), &block, "100 130 0 5 106 136 4 5");
    let set = r#"{"brim_type": "painted", "brim_width": "0"}"#;
    let sliced = slice(&model, set).unwrap();
    let low = (sliced.layers[0].regions.iter())
        .flat_map(|island| &island.contour.points)
        .fold((f64::MAX, f64::MAX), |(x, y), point| {
            (x.min(unscaled(point.x)), y.min(unscaled(point.y)))
        });
    let brim = points(&of(&sliced, 0, Role::Brim));
    assert!(!brim.is_empty());
    for (x, y) in brim {
        let far = (x - low.0).hypot(y - low.1);
        assert!(far < 5.2, "{far} mm from the corner");
        assert!(x < low.0 || y < low.1, "in the part at {x} {y}");
    }
    // They are only laid where they are asked for.
    let none = slice(&model, r#"{"brim_type": "no_brim"}"#).unwrap();
    assert!(of(&none, 0, Role::Brim).is_empty());
}

#[test]
fn a_brim_stops_at_the_raft_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = blocks(dir.path(), &[100.0, 120.0]);
    let right = (model.objects().iter())
        .find(|object| {
            let copy = object.copies()[0].id();
            model.in_scene(Some(&U1), copy).unwrap().1.unwrap()[0][0] > 110.0
        })
        .unwrap()
        .id();
    let raft = [("raft_layers".to_owned(), Some("2".to_owned()))];
    model.set_object_settings(Some(&U1), right, &raft).unwrap();
    let set =
        r#"{"brim_type": "outer_only", "brim_width": "8", "raft_first_layer_expansion": "3"}"#;
    let sliced = slice(&model, set).unwrap();
    let raft: Vec<_> = (sliced.supports[0].iter())
        .map(|line| line.points.clone())
        .collect();
    assert!(!raft.is_empty());
    let ground = edge_clip::thicken(raft.iter().map(Vec::as_slice), edge_geom::scaled(0.2));
    let ground = ground.unwrap();
    let brim: Vec<_> = (of(&sliced, 0, Role::Brim).into_iter())
        .map(|line| {
            let mut closed = line.polygon.points.clone();
            closed.extend(line.polygon.points.first().copied());
            closed
        })
        .collect();
    assert!(!brim.is_empty());
    let over = edge_clip::clip_lines(&brim, &ground).unwrap();
    assert!(over.is_empty(), "{over:?}");
}

#[test]
fn a_shield_goes_up_to_the_top_round_everything() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), &[40.0, 200.0]);
    let set = |more: &str| {
        format!(
            r#"{{"skirt_loops": "2", "skirt_height": "1", "draft_shield": "enabled",
                "brim_type": "no_brim"{more}}}"#
        )
    };
    let sliced = slice(&model, &set("")).unwrap();
    assert!(sliced.layers.len() > 15);
    for layer in 0..sliced.layers.len() {
        let skirt = of(&sliced, layer, Role::Skirt);
        assert_eq!(skirt.len(), 2, "layer {layer}");
        assert_eq!(skirt[0].polygon, sliced.around[0][0].polygon);
        assert_eq!(skirt[0].flow.height, sliced.height_of(layer));
    }
    assert!(!sliced.gaps().iter().any(|gap| gap.contains("draft_shield")));
    let single = slice(&model, &set(r#", "single_loop_draft_shield": "1""#)).unwrap();
    assert_eq!(of(&single, 0, Role::Skirt).len(), 2);
    assert_eq!(of(&single, 5, Role::Skirt).len(), 1);
    // Object by object the head would have to pass over it.
    let refused = slice(&model, &set(r#", "print_sequence": "by object""#));
    let refused = refused.err().unwrap();
    assert!(refused.starts_with("draft_shield"), "{refused}");
}
