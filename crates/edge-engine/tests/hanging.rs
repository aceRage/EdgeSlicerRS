//! What of each layer hangs over the one below, held up or not, as the Preview
//! shows it (SupportOverhangHighlight.cpp `support_overhang_overlay`), on the
//! plate's layers and where it lies on the bed.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, Chosen, Feature, Hanging, Model, MoveKind, Overlay, Overrides, Sliced, Unwatched,
};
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

/// In mm², of triangles.
fn covered(corners: &[[f32; 3]]) -> f64 {
    (corners.chunks(3))
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|p| p.map(f64::from));
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
        })
        .sum()
}

/// The least and greatest x and y.
fn extent(of: impl IntoIterator<Item = [f32; 2]>) -> [f32; 4] {
    let none = [f32::INFINITY, f32::INFINITY, -f32::INFINITY, -f32::INFINITY];
    of.into_iter().fold(none, |own, [x, y]| {
        [own[0].min(x), own[1].min(y), own[2].max(x), own[3].max(y)]
    })
}

fn close(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < by)
}

/// The layers of a toolpath something lies on: their number, how much, where
/// and how high.
fn laid(of: &Overlay) -> Vec<(usize, f64, [f32; 4], f32)> {
    (of.starts.windows(2).enumerate())
        .filter(|(_, ends)| ends[0] < ends[1])
        .map(|(layer, ends)| {
            let own = &of.corners[ends[0] as usize..ends[1] as usize];
            assert!(own.iter().all(|corner| corner[2] == own[0][2]));
            let at = extent(own.iter().map(|corner| [corner[0], corner[1]]));
            (layer, covered(own), at, own[0][2])
        })
        .collect()
}

/// For the page: triangles just over the lines of the toolpath's layers.
#[test]
fn what_hangs_over_is_laid_over_the_lines_of_its_layer() {
    let own = [("layer_height", "0.28"), ("enable_support", "1")];
    let plate = sliced(&two_caps(&own), r#"{"enable_prime_tower": "0"}"#);
    let path = plate.toolpath_of_lines();
    let over = plate.overhangs(&path.places());
    assert_eq!(over.held.starts.len(), path.layers.len() + 1);
    let areas = |of: fn(&Hanging) -> &Vec<ExPolygon>| {
        extent(
            (plate.hanging.iter().flat_map(of))
                .flat_map(|own| &own.contour.points)
                .map(|at| [at.x, at.y].map(|at| unscaled(at) as f32)),
        )
    };
    let there = [areas(|own| &own.held), areas(|own| &own.loose)];
    assert!(!close(there[0], there[1], 1.0));
    for (overlay, there) in [&over.held, &over.loose].into_iter().zip(there) {
        let found = laid(overlay);
        assert_eq!(found.len(), 1, "{found:?}");
        let (layer, covered, at, z) = found[0];
        assert!((covered - RIM).abs() < BESIDE, "{found:?}");
        assert!((z - path.layers[layer].z - 0.01).abs() < 1e-4, "{found:?}");
        assert!(close(at, there, 0.001), "{found:?} {there:?}");
    }
    assert!(laid(&over.held)[0].0 < laid(&over.loose)[0].0);
}

/// Object by object the layers begin anew with each copy: what hangs over of
/// one lies on its own.
#[test]
fn object_by_object_it_is_laid_over_its_own_copy() {
    let set = r#"{"print_sequence": "by object", "extruder_clearance_radius": "2",
        "enable_prime_tower": "0"}"#;
    let plate = sliced(&two_caps(&[]), set);
    let gcode = plate.gcode("").unwrap();
    let path = edge_engine::read_toolpath(&gcode.text);
    let over = plate.overhangs(&path.places());
    let found = laid(&over.loose);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].3, found[1].3);
    for (layer, covered, at, _) in found {
        assert!((covered - RIM).abs() < 1.0, "{covered}");
        let first = path.layers[layer].first;
        let end = (path.layers.get(layer + 1)).map_or(path.moves.len(), |next| next.first);
        let lines = (path.moves[first..end].iter())
            .filter(|step| step.kind == MoveKind::Extrude && step.feature != Feature::Custom);
        let lines = extent(lines.map(|step| [step.to[0], step.to[1]]));
        assert!(close(at, lines, 0.5), "{layer}: {at:?} {lines:?}");
    }
}
