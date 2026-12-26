//! What of each layer hangs over the one below, held up or not, as the Preview
//! shows it (SupportOverhangHighlight.cpp `support_overhang_overlay`), on the
//! plate's layers and where it lies on the bed.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Hanging, Model, Overrides, Sliced, Unwatched};
use edge_geom::{ExPolygon, unscaled};
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Two objects 50 mm apart: a stem 10 mm wide and 4 mm tall under a cap 26 mm
/// wide. The second one's settings are `own`.
fn two_caps(own: &[(&str, &str)]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let [mut model, second] = [100.0f32, 150.0].map(|x| {
        let stem = cuboid([x + 8.0, 108.0, 0.0], [x + 18.0, 118.0, 4.0]);
        let cap = cuboid([x, 100.0, 4.0], [x + 26.0, 126.0, 6.0]);
        let path = dir.path().join(format!("cap{x}.stl"));
        let mesh = Mesh::from_triangle_soup(stem.into_iter().chain(cap));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        Model::open(&path).unwrap()
    });
    model.import(Some(&U1), &second, None).unwrap();
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    assert_eq!(ids.len(), 2);
    let own: Vec<(String, Option<String>)> = (own.iter())
        .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
        .collect();
    model.set_object_settings(Some(&U1), ids[1], &own).unwrap();
    model
}

fn sliced(model: &Model, set: &str) -> Sliced {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle")],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).unwrap()
}

/// In mm².
fn area(of: &[ExPolygon]) -> f64 {
    (of.iter().flat_map(ExPolygon::rings))
        .map(|ring| {
            let next = ring.points.iter().cycle().skip(1);
            let twice: f64 = (ring.points.iter().zip(next))
                .map(|(a, b)| unscaled(a.x) * unscaled(b.y) - unscaled(b.x) * unscaled(a.y))
                .sum();
            twice / 2.0
        })
        .sum()
}

/// The layers something hangs over on: the height of their top, what is held up
/// and what is not, in mm².
fn hanging(sliced: &Sliced) -> Vec<(f64, f64, f64)> {
    assert_eq!(sliced.hanging.len(), sliced.supports.len());
    (sliced.hanging.iter().enumerate())
        .filter(|(_, own)| **own != Hanging::default())
        .map(|(index, own)| (sliced.top_of(index), area(&own.held), area(&own.loose)))
        .collect()
}

/// What hangs over of a cap 26 mm wide round a stem of 10 mm.
const RIM: f64 = 576.0;
/// Beside the stem a tree keeps its distance, and what lies there rests on the
/// stem.
const BESIDE: f64 = 12.0;

fn near(found: &[(f64, f64, f64)], own: &[(f64, f64, f64)]) -> bool {
    found.len() == own.len()
        && (found.iter().zip(own)).all(|(a, b)| {
            (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < BESIDE && (a.2 - b.2).abs() < 1.0
        })
}

#[test]
fn what_hangs_over_is_told_on_the_plates_layers() {
    // The first layer to begin over 4 mm, 0.25 mm and then 0.2 mm each.
    let found = hanging(&sliced(&two_caps(&[]), "{}"));
    assert!(near(&found, &[(4.25, 0.0, 2.0 * RIM)]), "{found:?}");
    // With thicker layers of its own the second one's comes on one of those,
    // and with supports of its own it is held up.
    let own = [("layer_height", "0.28"), ("enable_support", "1")];
    let plate = sliced(&two_caps(&own), r#"{"enable_prime_tower": "0"}"#);
    let found = hanging(&plate);
    assert!(
        near(&found, &[(4.17, RIM, 0.0), (4.25, 0.0, RIM)]),
        "{found:?}"
    );
    // Where it lies on the bed.
    let left = (plate.hanging.iter().flat_map(|own| &own.held))
        .flat_map(|own| &own.contour.points)
        .map(|at| unscaled(at.x))
        .fold(f64::INFINITY, f64::min);
    let part = (plate.layers.last().unwrap().regions.iter())
        .flat_map(|own| &own.contour.points)
        .map(|at| unscaled(at.x))
        .fold(f64::INFINITY, f64::min);
    assert!((left - part).abs() < 0.2, "{left} {part}");
}

/// The layers of a raft count, and nothing hangs over it.
#[test]
fn over_a_raft_what_hangs_over_lies_higher() {
    let set = r#"{"raft_layers": "2", "enable_support": "1"}"#;
    let plate = sliced(&two_caps(&[]), set);
    let found = hanging(&plate);
    assert_eq!(found.len(), 1, "{found:?}");
    let under = plate
        .hanging
        .iter()
        .position(|own| *own != Hanging::default());
    assert!(under.unwrap() > 21, "{under:?}");
    assert!(
        (found[0].1 - 2.0 * RIM).abs() < 2.0 * BESIDE && found[0].2 < 1.0,
        "{found:?}"
    );
}
