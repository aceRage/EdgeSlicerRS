//! Paths that cross, between two objects and with the prime tower
//! (GCode/ConflictChecker.cpp). Each case was sliced by the reference as
//! well, which finds the same but for a part in a Bambu tower of plain
//! rectangles, whose lines it does not look at.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Conflict, Model, Overrides, PaintKind, Sliced, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [256.0, 256.0],
};

type Block = ([f32; 3], [f32; 3]);
type Soup = Vec<[[f32; 3]; 3]>;

fn chosen(x1c: bool) -> Chosen {
    let profiles: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let (vendor, machine, process, filament) = if x1c {
        (
            "BBL",
            "Bambu Lab X1 Carbon 0.4 nozzle",
            "0.20mm Standard @BBL X1C",
            "Bambu PLA Basic @BBL X1C",
        )
    } else {
        (
            "Snapmaker",
            "Snapmaker U1 (0.4 nozzle)",
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
            "Generic PLA @U1 0.4 nozzle",
        )
    };
    let vendor = Vendor::open(&profiles, vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, filament);
    Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![filament.clone(), filament],
    }
}

/// Two objects, the second in filament `second`, with `own` settings.
fn objects(soup: Soup, second: usize, own: &[(&str, &str)]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&BED), object).unwrap();
    assert_eq!(model.objects().len(), 2);
    let id = model.objects()[1].id();
    model.set_filament(Some(&BED), id, second).unwrap();
    if !own.is_empty() {
        let own: Vec<(String, Option<String>)> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(Some(&BED), id, &own).unwrap();
    }
    model
}

fn plate(blocks: [Block; 2], second: usize, own: &[(&str, &str)]) -> Model {
    let soup = (blocks.iter()).flat_map(|(low, high)| cuboid(*low, *high));
    objects(soup.collect(), second, own)
}

fn conflict(model: &Model, x1c: bool, more: &str) -> Option<Conflict> {
    sliced(model, x1c, more).conflict
}

fn sliced(model: &Model, x1c: bool, more: &str) -> Sliced {
    let overrides = Overrides {
        settings: Settings::from_json(more).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen(x1c), &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).unwrap()
}

const NO_TOWER: &str = r#"{"enable_prime_tower": "0"}"#;

/// A block 20 mm across from 100, and one that starts at `x`.
fn beside(x: f32) -> [Block; 2] {
    [
        ([100.0, 100.0, 0.0], [120.0, 120.0, 1.4]),
        ([x, 105.0, 0.0], [x + 20.0, 125.0, 1.4]),
    ]
}

#[test]
fn parts_that_overlap_by_more_than_a_line_are_found() {
    for (x, crosses) in [(125.0, false), (119.7, false), (119.0, true)] {
        let found = conflict(&plate(beside(x), 1, &[]), false, NO_TOWER);
        assert_eq!(found.is_some(), crosses, "{x}: {found:?}");
    }
}

#[test]
fn a_part_within_another_is_found() {
    let inside = [
        ([100.0, 100.0, 0.0], [120.0, 120.0, 1.4]),
        ([108.0, 108.0, 0.0], [111.0, 111.0, 1.4]),
    ];
    let found = conflict(&plate(inside, 1, &[]), false, NO_TOWER).unwrap();
    assert_eq!(found.layer, 1);
}

/// Paint on one object keeps the size compensation from that object alone:
/// the other is still laid as much larger as is set, into the painted one.
#[test]
fn size_compensation_counts_for_the_objects_without_paint() {
    let more = r#"{"enable_prime_tower": "0", "xy_contour_compensation": "1"}"#;
    // Filament 2, as TriangleSelector.cpp serializes a whole triangle in it.
    let painted = |model: &mut Model, at: usize| {
        let object = &model.objects()[at];
        let (id, part) = (object.id(), object.shape().part_ids()[0]);
        let count = object.shape().parts()[0].mesh.triangles.len();
        let codes = (0..count as u32).map(|at| (at, "8".to_owned())).collect();
        (model.set_paint(Some(&BED), id, PaintKind::Color, &[(part, codes)])).unwrap();
    };
    let mut model = plate(beside(120.4), 1, &[]);
    painted(&mut model, 0);
    assert!(conflict(&model, false, more).is_some());
    painted(&mut model, 1);
    assert_eq!(conflict(&model, false, more), None);
}

/// The second in layers of its own height.
#[test]
fn layers_of_two_heights_are_held_against_one_another() {
    for (x, crosses) in [(125.0, false), (115.0, true)] {
        let model = plate(beside(x), 1, &[("layer_height", "0.12")]);
        let found = conflict(&model, false, NO_TOWER);
        assert_eq!(found.map(|found| found.layer), crosses.then_some(1), "{x}");
    }
}

/// Two parts 2.5 mm apart: a raft of one layer reaches a millimetre and a
/// half from each, one of two layers as far as under the other.
#[test]
fn a_raft_under_another_object_is_found() {
    for (gap, layers, crosses) in [(2.5, "1", false), (2.5, "2", true), (9.0, "2", false)] {
        let more = format!(r#"{{"enable_prime_tower": "0", "raft_layers": "{layers}"}}"#);
        let found = conflict(&plate(beside(120.0 + gap), 1, &[]), false, &more);
        assert_eq!(found.is_some(), crosses, "{gap} {layers}: {found:?}");
    }
}

/// A part under another's arm: nothing crosses until the arm is supported.
#[test]
fn supports_through_another_object_are_found() {
    let mut soup: Soup = Vec::new();
    // The arm and its post in x and z.
    let outline = [
        [100.0, 0.0],
        [108.0, 0.0],
        [108.0, 5.0],
        [130.0, 5.0],
        [130.0, 6.4],
        [100.0, 6.4],
    ];
    let at = |[x, z]: [f32; 2], y: f32| [x, y, z];
    for [a, b, c] in [[0, 1, 2], [0, 2, 5], [2, 3, 4], [2, 4, 5]] {
        soup.push([a, b, c].map(|of| at(outline[of], 100.0)));
        soup.push([a, c, b].map(|of| at(outline[of], 120.0)));
    }
    for (index, a) in outline.iter().enumerate() {
        let b = outline[(index + 1) % outline.len()];
        soup.push([at(*a, 100.0), at(*a, 120.0), at(b, 120.0)]);
        soup.push([at(*a, 100.0), at(b, 120.0), at(b, 100.0)]);
    }
    soup.extend(cuboid([115.0, 105.0, 0.0], [125.0, 115.0, 2.0]));
    let model = objects(soup, 1, &[]);
    assert_eq!(conflict(&model, false, NO_TOWER), None);
    for kind in ["normal(auto)", "tree(auto)"] {
        let more = format!(
            r#"{{"enable_prime_tower": "0", "enable_support": "1", "support_type": "{kind}"}}"#
        );
        let found = conflict(&model, false, &more);
        assert_eq!(found.map(|found| found.layer), Some(1), "{kind}");
    }
}

/// The tower and its brim, of both kinds, against a part in it, on its brim
/// and clear of it.
#[test]
fn a_part_in_the_prime_tower_is_found() {
    let apart = ([100.0, 100.0, 0.0], [110.0, 110.0, 1.4]);
    let in_it: Block = ([70.0, 151.0, 0.0], [80.0, 165.0, 1.4]);
    let on_brim: Block = ([48.0, 150.0, 0.0], [59.0, 160.0, 1.4]);
    let clear: Block = ([140.0, 150.0, 0.0], [150.0, 160.0, 1.4]);
    for (x1c, wall) in [(false, "rib"), (false, "rectangle"), (true, "rectangle")] {
        for (second, crosses) in [(in_it, true), (on_brim, true), (clear, false)] {
            let model = plate([apart, second], 2, &[]);
            // The model is put on the bed about its middle; the tower goes
            // with it.
            let (low, _) = sliced(&model, x1c, NO_TOWER).bounds;
            let x = 60.0 + low[0] - second.0[0].min(100.0);
            let y = 150.0 + low[1] - 100.0;
            let more = format!(
                r#"{{"enable_prime_tower": "1", "wipe_tower_x": ["{x}"], "wipe_tower_y": ["{y}"],
                    "wipe_tower_wall_type": "{wall}", "prime_tower_brim_width": "3"}}"#
            );
            let found = conflict(&model, x1c, &more);
            assert_eq!(found.is_some(), crosses, "{x1c} {wall} {second:?}");
            if let Some(found) = found {
                assert_eq!((found.first.as_str(), found.layer), ("WipeTower", 1));
            }
        }
    }
}
