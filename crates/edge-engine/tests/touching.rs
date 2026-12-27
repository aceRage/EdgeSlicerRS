//! Objects that touch or overlap have walls of their own between them, as
//! in the reference, which slices every object by itself: what is laid of
//! two is what is laid of them set apart.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, Chosen, Model, NewPart, Overrides, PaintKind, PartKind, Transform, Unwatched,
};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.0, 270.0],
};

fn profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles")
}

fn chosen() -> Chosen {
    let vendor = Vendor::open(&profiles(), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let process = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    }
}

/// Two blocks 20 mm across, the first 2 mm high.
struct Blocks<'a> {
    /// How far the second stands to the right of the first, in mm.
    gap: f32,
    /// How high the second is.
    high: f32,
    /// How deep the second is.
    deep: f32,
    /// How far their tops hang out on the sides away from each other.
    lean: f32,
    /// Two objects, or one.
    objects: bool,
    settings: &'a str,
    /// What else is done to the two objects.
    edit: fn(&mut Model),
}

const BLOCKS: Blocks<'_> = Blocks {
    gap: 0.0,
    high: 2.0,
    deep: 20.0,
    lean: 0.0,
    objects: true,
    settings: "{}",
    edit: |_| (),
};

fn sliced(blocks: &Blocks<'_>) -> edge_engine::Sliced {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let right = 120.0 + blocks.gap;
    let out = right + 20.0;
    let mut soup: Vec<[[f32; 3]; 3]> = cuboid([100.0, 100.0, 0.0], [120.0, 120.0, 2.0])
        .into_iter()
        .chain(cuboid(
            [right, 103.0, 0.0],
            [out, 103.0 + blocks.deep, blocks.high],
        ))
        .collect();
    for corner in soup.iter_mut().flatten().filter(|corner| corner[2] > 0.0) {
        if corner[0] == 100.0 {
            corner[0] -= blocks.lean;
        } else if corner[0] == out {
            corner[0] += blocks.lean;
        }
    }
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    if blocks.objects {
        let both = model.objects()[0].id();
        model.split_to_objects(Some(&BED), both).unwrap();
        assert_eq!(model.objects().len(), 2);
        (blocks.edit)(&mut model);
    }
    let place = model.place(None).unwrap();
    let overrides = Overrides {
        settings: Settings::from_json(blocks.settings).unwrap(),
        profiles: Some(profiles()),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(place, &chosen(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    assert_eq!(sliced.conflict, None);
    sliced
}

fn printed(blocks: &Blocks<'_>) -> String {
    let gcode = sliced(blocks).gcode("2001-01-01 at 00:00:00").unwrap();
    String::from_utf8(gcode.text.to_vec()).unwrap()
}

/// The filament that goes into each kind of line of it, in mm.
fn laid(blocks: &Blocks<'_>) -> BTreeMap<String, f64> {
    let (mut kind, mut laid) = (String::new(), BTreeMap::new());
    for line in printed(blocks).lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name.to_owned();
        } else if ["G1 X", "G2 ", "G3 "].iter().any(|of| line.starts_with(of)) {
            let amount = (line.split_whitespace()).find_map(|word| word.strip_prefix('E'));
            let amount = amount.map_or(0.0, |amount| amount.parse::<f64>().unwrap());
            *laid.entry(kind.clone()).or_default() += amount.max(0.0);
        }
    }
    laid
}

/// Whether two have the same walls, but for where they start.
fn same_walls(one: &BTreeMap<String, f64>, other: &BTreeMap<String, f64>) -> bool {
    (["Outer wall", "Inner wall"].iter()).all(|kind| (one[*kind] / other[*kind] - 1.0).abs() < 0.02)
}

#[test]
fn objects_that_touch_or_overlap_a_little_keep_their_walls() {
    let apart = laid(&Blocks { gap: 5.0, ..BLOCKS });
    for gap in [0.0, -0.1, -0.3, 0.05] {
        let close = laid(&Blocks { gap, ..BLOCKS });
        assert!(same_walls(&close, &apart), "{gap}: {close:?} {apart:?}");
        // Nor is a wall along the other object taken for one in the air.
        assert!(!close.contains_key("Overhang wall"), "{gap}: {close:?}");
    }
    // The shells of one object are one outline.
    let one = laid(&Blocks {
        objects: false,
        ..BLOCKS
    });
    assert!(one["Outer wall"] < apart["Outer wall"] * 0.85, "{one:?}");
}

/// PrintObjectSlice.cpp `slice_volumes` resizes each object's outlines by
/// themselves: that they come to touch, or stay overlapped, unites none.
#[test]
fn objects_resized_into_one_another_keep_their_walls() {
    for (contour, gaps) in [("0.1", [0.0, 0.15, -0.1]), ("-0.05", [0.0, -0.3, -0.2])] {
        let settings = &format!(r#"{{"xy_contour_compensation": "{contour}"}}"#);
        let blocks = Blocks { settings, ..BLOCKS };
        let apart = laid(&Blocks { gap: 5.0, ..blocks });
        for gap in gaps {
            let close = laid(&Blocks { gap, ..blocks });
            assert!(
                same_walls(&close, &apart),
                "{contour} {gap}: {close:?} {apart:?}"
            );
            assert!(!close.contains_key("Overhang wall"), "{contour} {gap}");
        }
    }
}

/// Grown, a corner of either lies nearer the other: the lower one still
/// ends where it ends, with the walls of a last layer.
#[test]
fn a_lower_object_ends_beside_a_higher_one_it_is_grown_into() {
    let blocks = Blocks {
        high: 1.0,
        settings: r#"{"xy_contour_compensation": "0.1", "only_one_wall_top": "1"}"#,
        ..BLOCKS
    };
    let (close, apart) = (laid(&blocks), laid(&Blocks { gap: 5.0, ..blocks }));
    assert!(same_walls(&close, &apart), "{close:?} {apart:?}");
}

/// A block over the lower half of the face between the two, in filament 2.
fn modified(model: &mut Model) {
    let object = &model.objects()[0];
    let (id, mesh) = (object.id(), &object.shape().parts()[0].mesh);
    let (low, high) = mesh.bounds().unwrap();
    let part = NewPart {
        name: "Modifier".into(),
        kind: PartKind::Modifier,
        mesh: Mesh::from_triangle_soup(cuboid(
            [high[0] - 6.0, low[1] - 1.0, low[2]],
            [high[0] + 1.0, low[1] + 10.0, high[2]],
        )),
        transform: Transform::translation([0.0; 3]),
    };
    let part = model.add_part(Some(&BED), id, part).unwrap();
    (model.set_part_filament(Some(&BED), id, &[part], Some(2))).unwrap();
}

/// An object in two regions has its outline ten units outside its walls'
/// own (Layer.cpp `Layer::make_slices`, `union_safety_offset_ex`), but on the
/// layers shrunk for the elephant's foot; one in a single region has not.
#[test]
fn the_outline_of_an_object_in_several_regions_is_a_safety_offset_wider() {
    let widths = |edit| {
        let sliced = sliced(&Blocks {
            gap: 5.0,
            settings: r#"{"elefant_foot_compensation": "0.1",
                "elefant_foot_compensation_layers": "1", "enable_prime_tower": "0"}"#,
            edit,
            ..BLOCKS
        });
        [0, 1, 5].map(|layer: usize| {
            let mut found: Vec<[i64; 2]> = (sliced.layers[layer].regions.iter())
                .map(|region| {
                    let along = region.contour.points.iter().map(|p| p.x);
                    let low = along.clone().min().unwrap();
                    [low, along.max().unwrap() - low]
                })
                .collect();
            found.sort_unstable();
            found.iter().map(|[_, wide]| *wide).collect::<Vec<_>>()
        })
    };
    let (foot, whole, grown) = (19_800_000, 20_000_000, 20_000_020);
    let plain = [[foot; 2], [whole; 2], [whole; 2]];
    assert_eq!(widths(|_| ()), plain);
    let of_two = [[foot, foot], [grown, whole], [grown, whole]];
    assert_eq!(widths(modified), of_two);
}

/// What a modifier and paint do to one object's outline leaves the one it
/// touches alone (PrintObjectSlice.cpp `slices_to_regions`,
/// `apply_mm_segmentation`: of one object each).
#[test]
fn what_is_done_to_one_object_does_not_unite_it_with_another() {
    // Filament 2, as TriangleSelector.cpp serializes a whole triangle in it.
    let paint = |model: &mut Model| {
        for at in 0..2 {
            let object = &model.objects()[at];
            let (id, part) = (object.id(), object.shape().part_ids()[0]);
            let count = object.shape().parts()[0].mesh.triangles.len() as u32;
            let codes = (0..count).map(|at| (at, "8".to_owned())).collect();
            (model.set_paint(Some(&BED), id, PaintKind::Color, &[(part, codes)])).unwrap();
        }
    };
    for edit in [modified as fn(&mut Model), paint] {
        let blocks = Blocks {
            settings: r#"{"enable_prime_tower": "0"}"#,
            edit,
            ..BLOCKS
        };
        let (close, apart) = (laid(&blocks), laid(&Blocks { gap: 5.0, ..blocks }));
        assert!(same_walls(&close, &apart), "{close:?} {apart:?}");
    }
    // Nor what is laid under its overhangs.
    let blocks = Blocks {
        lean: 6.0,
        settings: r#"{"make_overhang_printable": "1"}"#,
        ..BLOCKS
    };
    let (close, apart) = (laid(&blocks), laid(&Blocks { gap: 5.0, ..blocks }));
    assert!(same_walls(&close, &apart), "{close:?} {apart:?}");
}

/// The first layer is shrunk all round each object, where it touches one in
/// another filament too: the middles of the two outer walls are half a line
/// and what is set from the face between them.
#[test]
fn the_elephant_foot_is_taken_off_between_two_filaments() {
    let gcode = printed(&Blocks {
        settings: r#"{"elefant_foot_compensation": "0.15",
            "elefant_foot_compensation_layers": "1",
            "initial_layer_line_width": "0.5", "enable_prime_tower": "0"}"#,
        edit: |model| {
            let id = model.objects()[1].id();
            model.set_filament(Some(&BED), id, 2).unwrap();
        },
        ..BLOCKS
    });
    // The model is put in the middle of the bed as it is opened.
    let face = (BED.min[0] + BED.max[0]) / 2.0;
    let mut nearest = [f64::MAX; 2];
    let (mut layer, mut outer) = (0, false);
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layer += 1;
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            outer = name == "Outer wall";
        } else if layer == 1 && outer && line.starts_with("G1 X") && line.contains(" E") {
            let x: f64 = line[4..].split(' ').next().unwrap().parse().unwrap();
            let side = &mut nearest[usize::from(x > face)];
            *side = side.min((x - face).abs());
        }
    }
    for near in nearest {
        assert!((near - 0.4).abs() < 0.02, "{nearest:?}");
    }
}

/// How narrow the elephant's foot may leave a part goes by the outer wall of
/// its own object (PrintObjectSlice.cpp, `m_regions.front()->flow`): a bar
/// 1.7 mm deep from the 0.8 mm nozzle keeps what two lines of that take, beside
/// a block from the 0.4 mm one or from its own.
#[test]
fn the_elephant_foot_goes_by_each_objects_own_nozzle() {
    let deep = |edit| {
        let sliced = sliced(&Blocks {
            gap: 5.0,
            deep: 1.7,
            settings: r#"{"elefant_foot_compensation": "0.15",
                "elefant_foot_compensation_layers": "1", "enable_prime_tower": "0",
                "nozzle_diameter_override": ["0", "0.8", "0", "0"]}"#,
            edit,
            ..BLOCKS
        });
        let depths = sliced.layers[0].regions.iter().map(|region| {
            let along = region.contour.points.iter().map(|p| p.y);
            along.clone().max().unwrap() - along.min().unwrap()
        });
        depths.min().unwrap()
    };
    let second = |model: &mut Model| {
        let id = model.objects()[1].id();
        model.set_filament(Some(&BED), id, 2).unwrap();
    };
    let both = |model: &mut Model| {
        for at in 0..2 {
            let id = model.objects()[at].id();
            model.set_filament(Some(&BED), id, 2).unwrap();
        }
    };
    let (beside_finer, beside_own) = (deep(second), deep(both));
    assert_eq!(beside_finer, beside_own);
    assert!(beside_own > 1_500_000, "{beside_own}");
}
