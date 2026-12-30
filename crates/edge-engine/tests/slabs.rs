//! Plates that print from nozzles of two sizes, where the larger takes
//! several layers together as slabs (the reference's
//! `AdaptiveLayerMerge.cpp`): a Bambu Lab H2D with a 0.4 and a 0.8 mm nozzle.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Chosen, FlushBasis, LayerRange, Model, NewPart, Overrides, PartKind, Transform, Unwatched,
};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks 20 × 20 mm and `tall` high, 10 mm apart, the left one in
/// filament 1 and the right one in filament 2: objects of their own, or
/// parts of one.
fn two_blocks(dir: &Path, tall: f32, objects: bool) -> Model {
    blocks(dir, [140.0, 170.0], [tall, tall], objects)
}

/// Two shelves on a post each, `under` mm high below them and 1.2 mm thick,
/// an object each: the left in filament 1, from the 0.8 mm nozzle, the right
/// in filament 2, from the 0.4 mm one.
fn two_shelves(dir: &Path, under: f32) -> Model {
    shelves_at(dir, under, [130.0, 175.0])
}

/// The same with their left edges at `left`.
fn shelves_at(dir: &Path, under: f32, left: [f32; 2]) -> Model {
    let shelf = |x: f32| {
        let (y0, y1, top) = (150.0, 170.0, under + 1.2);
        let mut soup: Vec<[[f32; 3]; 3]> = Vec::new();
        // Its front, of rectangles, and the same behind; and what goes round.
        for [x0, x1, z0, z1] in [
            [x + 8.0, x + 16.0, 0.0, under],
            [x, x + 8.0, under, top],
            [x + 8.0, x + 16.0, under, top],
            [x + 16.0, x + 24.0, under, top],
        ] {
            let at = |x: f32, y: f32, z: f32| [x, y, z];
            soup.push([at(x0, y0, z0), at(x1, y0, z0), at(x1, y0, z1)]);
            soup.push([at(x0, y0, z0), at(x1, y0, z1), at(x0, y0, z1)]);
            soup.push([at(x0, y1, z0), at(x1, y1, z1), at(x1, y1, z0)]);
            soup.push([at(x0, y1, z0), at(x0, y1, z1), at(x1, y1, z1)]);
        }
        let round = [
            [x + 8.0, 0.0],
            [x + 16.0, 0.0],
            [x + 16.0, under],
            [x + 24.0, under],
            [x + 24.0, top],
            [x + 16.0, top],
            [x + 8.0, top],
            [x, top],
            [x, under],
            [x + 8.0, under],
        ];
        for (at, [xa, za]) in round.into_iter().enumerate() {
            let [xb, zb] = round[(at + 1) % round.len()];
            soup.push([[xa, y0, za], [xa, y1, za], [xb, y1, zb]]);
            soup.push([[xa, y0, za], [xb, y1, zb], [xb, y0, zb]]);
        }
        soup
    };
    let path = dir.join("shelves.stl");
    let mesh = Mesh::from_triangle_soup(left.into_iter().flat_map(shelf));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    assert_eq!(ids.len(), 2);
    for (at, id) in ids.into_iter().enumerate() {
        model.set_filament(None, id, at + 1).unwrap();
    }
    model
}

/// The same, each from its place in `left` and as high as `tall` has it.
fn blocks(dir: &Path, left: [f32; 2], tall: [f32; 2], objects: bool) -> Model {
    let soup = left
        .into_iter()
        .zip(tall)
        .flat_map(|(x, tall)| cuboid([x, 150.0, 0.0], [x + 20.0, 170.0, tall]));
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    if objects {
        model.split_to_objects(None, object).unwrap();
        let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
        assert_eq!(ids.len(), 2);
        for (at, id) in ids.into_iter().enumerate() {
            model.set_filament(None, id, at + 1).unwrap();
        }
    } else {
        model.split_to_parts(None, object).unwrap();
        let parts = model.objects()[0].shape().part_ids().to_vec();
        for (at, part) in parts.into_iter().enumerate() {
            model
                .set_part_filament(None, object, &[part], Some(at + 1))
                .unwrap();
        }
    }
    model
}

fn sliced(model: &Model, set: &str) -> Result<String, String> {
    sliced_in(model, 2, set)
}

/// The same in `count` filaments.
fn sliced_in(model: &Model, count: usize, set: &str) -> Result<String, String> {
    noted(model, count, set).map(|(text, _)| text)
}

/// The same, and what the slice notes.
fn noted(model: &Model, count: usize, set: &str) -> Result<(String, Vec<String>), String> {
    said(model, count, set).map(|(text, _, notes)| (text, notes))
}

/// The same, and what it settled by itself and says.
fn remarked(model: &Model, count: usize, set: &str) -> Result<(String, Vec<String>), String> {
    said(model, count, set).map(|(text, remarks, _)| (text, remarks))
}

/// The G-code, the remarks and the notes.
fn said(
    model: &Model,
    count: usize,
    set: &str,
) -> Result<(String, Vec<String>, Vec<String>), String> {
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL H2D");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![filament; count],
    };
    // Filament 1 on the right nozzle, the 0.8.
    let mut settings = Settings::from_json(
        r##"{
            "nozzle_diameter": ["0.4", "0.8"],
            "min_layer_height": ["0.08", "0.16"],
            "max_layer_height": ["0.28", "0.56"],
            "filament_colour": ["#FF0000", "#00FF00"],
            "filament_map": ["2", "1"],
            "filament_map_mode": "Manual",
            "enable_prime_tower": "0"
        }"##,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    let notes = sliced.notes().cloned().collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    Ok((text, sliced.remarks.clone(), notes))
}

/// A height a tool lays at, the line height the file gives there for its
/// outer walls, and the filament fed there, in all and for those walls, in
/// mm.
type Height = (f64, f64, f64, f64);

/// What a tool lays at each height.
fn laid(text: &str, tool: u32) -> Vec<Height> {
    let mut out: Vec<Height> = Vec::new();
    let (mut in_hand, mut z, mut height, mut layers) = (0, 0.0, 0.0, false);
    let mut feature = "";
    for line in text.lines() {
        let number = |rest: &str| rest.trim().parse::<f64>().unwrap();
        if line.starts_with("; CHANGE_LAYER") {
            layers = true;
        } else if let Some(rest) = line.strip_prefix("; Z_HEIGHT: ") {
            z = number(rest);
        } else if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = number(rest);
        } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            feature = rest;
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<u32>)
            && next < 4
        {
            in_hand = next;
        } else if layers
            && in_hand == tool
            && feature != "Custom"
            && feature != "Prime tower"
            && (line.starts_with("G1 X") || line.starts_with("G1 Y"))
            && let Some((_, fed)) = line.split_once(" E")
        {
            let fed = number(fed.split_whitespace().next().unwrap());
            if fed <= 0.0 {
                continue;
            }
            match out.last_mut() {
                Some(last) if (last.0 - z).abs() < 1e-6 => last.2 += fed,
                _ => out.push((z, 0.0, fed, 0.0)),
            }
            if feature == "Outer wall" {
                let last = out.last_mut().unwrap();
                last.1 = height;
                last.3 += fed;
            }
        }
    }
    out
}

fn is(found: &[Height], expected: &[(f64, f64)]) {
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (one, (z, height)) in found.iter().zip(expected) {
        assert!(
            (one.0 - z).abs() < 1e-6 && (one.1 - height).abs() < 1e-6,
            "{one:?} is not at {z}, {height} high: {found:?}"
        );
    }
}

#[test]
fn the_larger_nozzle_lays_two_layers_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 2.2, true);
    let text = sliced(&model, r#"{"sparse_infill_density": "100%"}"#).unwrap();
    // The first layer as it is, then two at a time.
    let slabs = laid(&text, 0);
    let ladder = [
        (0.2, 0.2),
        (0.6, 0.4),
        (1.0, 0.4),
        (1.4, 0.4),
        (1.8, 0.4),
        (2.2, 0.4),
    ];
    is(&slabs, &ladder);
    let layers: Vec<(f64, f64)> = (1..=11).map(|at| (f64::from(at) * 0.2, 0.2)).collect();
    let finer = laid(&text, 1);
    is(&finer, &layers);
    // The finer nozzle's block is solid, its layers laid once each.
    let mm3 = |fed: f64| fed * std::f64::consts::PI * (1.75_f64 / 2.0).powi(2);
    let share = mm3(finer.iter().map(|one| one.2).sum()) / (20.0 * 20.0 * 2.2);
    assert!((share - 1.0).abs() < 0.04, "{share} of the block");
    // The other's process keeps its own sparse fill, so its outer walls:
    // 0.82 mm wide once round, as high as the slab.
    let round = 4.0 * (20.0 - 0.82);
    let across = 0.4 * (0.82 - 0.4 * (1.0 - std::f64::consts::PI / 4.0));
    for slab in &slabs[1..] {
        let share = mm3(slab.3) / (round * across);
        assert!(
            (share - 1.0).abs() < 0.04,
            "{share} of its outer wall: {slab:?}"
        );
    }
}

/// The 0.4 mm nozzle's walls round the 0.8's sparse fill: every layer of
/// both is the plate's, each line at the width of the nozzle that lays it.
#[test]
fn a_part_may_have_its_fill_from_the_larger_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([150.0, 150.0, 0.0], [180.0, 180.0, 4.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.set_filament(None, object, 2).unwrap();
    let fill = [("sparse_infill_filament".into(), Some("1".into()))];
    model.set_object_settings(None, object, &fill).unwrap();
    let text = sliced(&model, "{}").unwrap();
    let widths = |tool: u32, feature: &str| {
        let (mut in_hand, mut own, mut found) = (0, false, Vec::new());
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("; FEATURE: ") {
                own = rest == feature;
            } else if let Some(rest) = line.strip_prefix("; LINE_WIDTH: ") {
                if own && in_hand == tool && !found.contains(&rest) {
                    found.push(rest);
                }
            } else if let Some(rest) = line.strip_prefix('T')
                && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<u32>)
                && next < 4
            {
                in_hand = next;
            }
        }
        found
    };
    assert_eq!(widths(0, "Sparse infill"), ["0.82"]);
    assert_eq!(widths(1, "Outer wall").last(), Some(&"0.42"));
    assert_eq!(widths(1, "Inner wall").last(), Some(&"0.45"));
    assert!(widths(1, "Sparse infill").is_empty());
    assert!(widths(0, "Internal solid infill").is_empty());
    let wide = laid(&text, 0);
    assert!(wide.len() > 5);
    for pair in wide.windows(2) {
        assert!((pair[1].0 - pair[0].0 - 0.2).abs() < 1e-6, "{wide:?}");
    }
    assert_eq!(laid(&text, 1).len(), 20);
}

/// Parts of one object, one from each nozzle: the 0.8's two layers at a
/// time and the 0.4's every layer, as if they were objects of their own,
/// and also where they touch.
#[test]
fn parts_of_one_object_are_laid_each_by_its_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let ladder = [
        (0.2, 0.2),
        (0.6, 0.4),
        (1.0, 0.4),
        (1.4, 0.4),
        (1.8, 0.4),
        (2.2, 0.4),
    ];
    let layers: Vec<(f64, f64)> = (1..=11).map(|at| (f64::from(at) * 0.2, 0.2)).collect();
    for left in [[140.0, 170.0], [140.0, 160.0]] {
        let model = blocks(dir.path(), left, [2.2, 2.2], false);
        let text = sliced(&model, "{}").unwrap();
        is(&laid(&text, 0), &ladder);
        is(&laid(&text, 1), &layers);
    }
}

/// Outer walls from the 0.4 mm nozzle round what the 0.8 lays: at 0.2 mm
/// every layer is laid by both, since two are more than the finer nozzle
/// lays, and that is said; at 0.12 mm two are not, but the layer left over
/// at the top is not taken along with them. The reference has the 0.4 lay
/// 0.4 and 0.36 mm there.
#[test]
fn a_part_from_both_nozzles_is_no_higher_than_the_finer_lays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([150.0, 150.0, 0.0], [180.0, 180.0, 2.2]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.set_filament(None, object, 1).unwrap();
    let outer = [("outer_wall_filament".into(), Some("2".into()))];
    model.set_object_settings(None, object, &outer).unwrap();
    let (text, notes) = remarked(&model, 2, "{}").unwrap();
    let layers: Vec<(f64, f64)> = (1..=11).map(|at| (f64::from(at) * 0.2, 0.2)).collect();
    is(&laid(&text, 1), &layers);
    // The topmost has but the outer wall and what is inside it.
    assert_eq!(laid(&text, 0).len(), 10);
    let says = |notes: &[String]| {
        (notes.iter()).any(|note| {
            note.contains("print the same part")
                && note.contains("laid 0.2 mm at a time instead of 0.4 mm")
        })
    };
    assert!(says(&notes), "{notes:?}");
    let (text, notes) = remarked(&model, 2, r#"{"layer_height": "0.12"}"#).unwrap();
    let finer = laid(&text, 1);
    assert!(finer.iter().all(|one| one.1 < 0.28 + 1e-6), "{finer:?}");
    assert!(
        (finer[1..finer.len() - 1].iter()).all(|one| (one.1 - 0.24).abs() < 1e-6),
        "{finer:?}"
    );
    assert!(!says(&notes), "{notes:?}");
}

/// Below 0.16 mm the 0.8 mm nozzle does not lay the first layer: it lays the
/// layers up to 0.4 mm at once, as the bottom of its part, and goes on above.
#[test]
fn a_first_layer_too_thin_for_the_larger_nozzle_is_a_slab() {
    let dir = tempfile::tempdir().unwrap();
    let set = r#"{"initial_layer_print_height": "0.1", "layer_height": "0.1"}"#;
    let (text, notes) = remarked(&two_blocks(dir.path(), 2.2, true), 2, set).unwrap();
    assert!(
        !notes.iter().any(|note| note.contains("too thin")),
        "{notes:?}"
    );
    let slabs = laid(&text, 0);
    is(&slabs[..1], &[(0.4, 0.4)]);
    let layers: Vec<(f64, f64)> = (1..=22).map(|at| (f64::from(at) * 0.1, 0.1)).collect();
    is(&laid(&text, 1), &layers);
    // Every line of the slab is the part's bottom or its walls.
    let slab = (text
        .split("; Z_HEIGHT: ")
        .find(|layer| layer.starts_with("0.4\n")))
    .unwrap();
    assert!(slab.contains("; FEATURE: Bottom surface"), "{slab}");
    // As much as the block has in 0.4 mm, less what its edges round off.
    let fed = 20.0 * 20.0 * 0.4 / (std::f64::consts::PI * 0.875 * 0.875);
    assert!(
        (slabs[0].2 / fed - 1.0).abs() < 0.08,
        "{slabs:?} is not {fed}"
    );
    // Object by object it begins with the slab too, and the other's object
    // with its first layer.
    let set = r#"{"initial_layer_print_height": "0.1", "layer_height": "0.1",
        "print_sequence": "by object"}"#;
    let apart = blocks(dir.path(), [40.0, 240.0], [2.2, 2.2], true);
    let (text, notes) = remarked(&apart, 2, set).unwrap();
    is(&laid(&text, 0)[..1], &[(0.4, 0.4)]);
    is(&laid(&text, 1), &layers);
    assert!(
        !notes.iter().any(|note| note.contains("too thin")),
        "{notes:?}"
    );
}

/// An object of the larger nozzle with layers of its own heights is sliced
/// apart from the finer one's beside it, and begins with its slab the same.
#[test]
fn an_object_of_its_own_layers_begins_with_its_slab() {
    let dir = tempfile::tempdir().unwrap();
    let set = r#"{"initial_layer_print_height": "0.1", "layer_height": "0.1"}"#;
    let mut model = two_blocks(dir.path(), 2.2, true);
    let object = model.objects()[0].id();
    let own = [("layer_height".into(), Some("0.15".into()))];
    model.set_object_settings(None, object, &own).unwrap();
    let (text, notes) = remarked(&model, 2, set).unwrap();
    assert!(
        !notes.iter().any(|note| note.contains("too thin")),
        "{notes:?}"
    );
    is(&laid(&text, 0)[..1], &[(0.4, 0.4)]);
    is(&laid(&text, 1)[..2], &[(0.1, 0.1), (0.2, 0.1)]);
}

/// Object by object, what goes round an object that begins with a slab is
/// laid with the slab, by its nozzle and as high; the reference leaves the
/// brim out or lays both 0.1 mm high from the 0.8.
#[test]
fn what_goes_round_a_slab_on_the_bed_is_as_high_as_it() {
    let dir = tempfile::tempdir().unwrap();
    // Fed for each mm of a line, by the file's own heights and widths.
    let section =
        |width: f64, high: f64| (width - high * (1.0 - std::f64::consts::PI / 4.0)) * high;
    for filaments in [[1, 2], [2, 1]] {
        let mut model = blocks(dir.path(), [40.0, 240.0], [2.2, 2.2], true);
        let ids: Vec<u64> = (model.objects().iter()).map(|own| own.id()).collect();
        for (id, filament) in ids.into_iter().zip(filaments) {
            model.set_filament(None, id, filament).unwrap();
        }
        for skirts in ["combined", "perobject"] {
            let set = format!(
                r#"{{"initial_layer_print_height": "0.1", "layer_height": "0.1",
                    "print_sequence": "by object", "brim_type": "outer_only", "brim_width": "3",
                    "skirt_loops": "1", "skirt_height": "2", "skirt_type": "{skirts}"}}"#
            );
            let (text, notes) = remarked(&model, 2, &set).unwrap();
            assert!(!notes.iter().any(|note| note.contains("too thin")));
            // Every line round the parts, by tool: how high and wide it is.
            let round = |feature: &str| -> Vec<(u32, f64, f64, f64)> {
                let mut found: Vec<(u32, f64, f64, f64)> = Vec::new();
                for tool in [0, 1] {
                    for own in lines_of(&text, tool, feature) {
                        let top = (text.split("; CHANGE_LAYER").nth(own.0))
                            .and_then(|layer| layer.split("; Z_HEIGHT: ").nth(1))
                            .and_then(|rest| rest.lines().next()?.trim().parse().ok())
                            .unwrap();
                        found.push((tool, top, own.1, own.2));
                    }
                }
                found
            };
            let brim = round("Brim");
            let of = |tool: u32| brim.iter().filter(|own| own.0 == tool).collect::<Vec<_>>();
            assert!(
                of(0).len() == 1 && of(0)[0].1 == 0.4 && of(0)[0].2 == 0.82,
                "{brim:?}"
            );
            assert!(of(1).len() == 1 && of(1)[0].1 == 0.1, "{brim:?}");
            // About as much ground, so as much more as it is higher.
            let ground = |own: &(u32, f64, f64, f64)| own.3 / section(own.2, own.1) * own.2;
            let more = ground(of(0)[0]) / ground(of(1)[0]);
            assert!((more - 1.0).abs() < 0.15, "{more}: {brim:?}");
            let skirt = round("Skirt");
            let first = skirt.iter().find(|own| own.0 == 0);
            if skirts == "perobject" || filaments[0] == 1 {
                let first = first.unwrap();
                assert!(first.1 == 0.4 && first.2 == 0.82, "{skirt:?}");
                let second = skirt.iter().filter(|own| own.0 == 0).nth(1).unwrap();
                // Its second layer is a slab of two, 0.2 mm high.
                let more = first.3 / second.3 * section(0.82, second.1 - 0.4) / section(0.82, 0.4);
                assert!((more - 1.0).abs() < 0.02, "{more}: {skirt:?}");
            } else {
                assert!(first.is_none(), "{skirt:?}");
            }
        }
    }
}

/// Object by object the supports in a filament chosen for them are laid in it
/// also where that filament starts every layer of the plate, but not of the
/// object.
#[test]
fn chosen_supports_keep_their_filament_object_by_object() {
    let dir = tempfile::tempdir().unwrap();
    let model = shelves_at(dir.path(), 3.2, [40.0, 240.0]);
    let set = r#"{"enable_support": "1", "support_type": "normal(auto)",
        "support_filament": "2", "support_interface_filament": "2",
        "print_sequence": "by object",
        "initial_layer_print_height": "0.1", "layer_height": "0.1"}"#;
    let found = supports_of(&sliced(&model, set).unwrap());
    assert!(found.iter().map(|one| one.5).sum::<f64>() > 20.0);
    assert!(found.iter().all(|one| one.1 == 1), "{found:?}");
}

/// Supports from the larger nozzle begin with a slab where the first layer is
/// too thin for it, beside a part of the finer one that begins with that
/// layer, by layer and object by object, normal ones and trees of each style.
#[test]
fn chosen_supports_begin_with_a_slab_on_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    let model = shelves_at(dir.path(), 3.2, [40.0, 240.0]);
    let on = |more: &str| {
        let set = format!(
            r#"{{"enable_support": "1", "support_filament": "1",
                "support_interface_filament": "1", "initial_layer_print_height": "0.1",
                "layer_height": "0.1", {more}}}"#
        );
        remarked(&model, 2, &set).unwrap()
    };
    let thin = |notes: &[String]| notes.iter().any(|note| note.contains("too thin"));
    for more in [
        r#""support_type": "normal(auto)""#,
        r#""support_type": "normal(auto)", "print_sequence": "by object""#,
        r#""support_type": "tree(auto)", "support_style": "tree_slim""#,
        r#""support_type": "tree(auto)", "support_style": "tree_strong""#,
        r#""support_type": "tree(auto)", "support_style": "tree_hybrid""#,
        r#""support_type": "tree(auto)", "support_style": "organic",
            "tree_support_tip_diameter": "1.2""#,
        r#""support_type": "tree(auto)", "support_style": "tree_hybrid",
            "print_sequence": "by object""#,
    ] {
        let (text, notes) = on(more);
        assert!(!thin(&notes), "{notes:?}");
        let found = supports_of(&text);
        let lowest: Vec<_> = found.iter().filter(|one| one.0 < 0.45).collect();
        assert!(!lowest.is_empty());
        for one in &lowest {
            assert!(
                (one.0 - 0.4).abs() < 1e-6 && one.1 == 0 && !one.2,
                "{one:?}"
            );
            assert!((one.3 - 0.4).abs() < 1e-6 && (one.4 - 0.82).abs() < 1e-6);
        }
        // The next is a slab of the usual two layers or more, over it.
        let next = (found.iter().map(|one| one.0))
            .filter(|z| *z > 0.45)
            .fold(f64::MAX, f64::min);
        assert!(next > 0.55, "{found:?}");
    }
}

/// Layers of 0.1 mm from the bed up, too thin for the 0.8 mm nozzle, with a
/// prime tower.
const THIN_WITH_TOWER: &str = r#""layer_height": "0.1", "initial_layer_print_height": "0.1",
    "enable_prime_tower": "1", "prime_tower_brim_width": "3""#;

/// The tower's lines: the tool, the layer's top, and the line's height and
/// width as the file gives them.
fn tower_lines(text: &str) -> Vec<(usize, f64, f64, f64)> {
    let mut out: Vec<(usize, f64, f64, f64)> = Vec::new();
    let (mut tool, mut z, mut height, mut width, mut tower) = (0, 0.0, 0.0, 0.0, false);
    for line in text.lines() {
        let number = |text: &str| text.trim().parse::<f64>().unwrap();
        if let Some(kind) = line.strip_prefix("; FEATURE: ") {
            tower = kind == "Prime tower";
        } else if let Some(at) = line.strip_prefix("; Z_HEIGHT: ") {
            z = number(at);
        } else if let Some(at) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = number(at);
        } else if let Some(at) = line.strip_prefix("; LINE_WIDTH: ") {
            width = number(at);
        } else if let Some(at) = line.strip_prefix('T') {
            let at = at.split(' ').next().and_then(|at| at.parse::<usize>().ok());
            tool = at.filter(|at| *at < 2).unwrap_or(tool);
        } else if tower && line.starts_with("G1 X") && line.contains(" E") && !line.contains(" E-")
        {
            let laid = (tool, z, height, width);
            if out.last() != Some(&laid) {
                out.push(laid);
            }
        }
    }
    out
}

/// Bambu's tower beside a nozzle that lays slabs: each nozzle fills its own
/// block, no thinner than it lays, on the reference's heights and widths.
#[test]
fn a_bambu_tower_is_laid_in_slabs_with_the_parts() {
    let dir = tempfile::tempdir().unwrap();
    let apart = two_blocks(dir.path(), 2.0, true);
    let set = format!("{{{THIN_WITH_TOWER}}}");
    let (text, notes) = noted(&apart, 2, &set).unwrap();
    let lines = tower_lines(&text);
    let of = |tool| lines.iter().filter(move |line| line.0 == tool);
    assert!(of(0).count() > 10 && of(1).count() > 10, "{lines:?}");
    for (_, z, height, width) in of(0) {
        // (1.4 mm wide where it rams.)
        assert!(
            (0.16..=0.56).contains(height) && [1.0, 1.4].contains(width),
            "{height} x {width} at {z}"
        );
    }
    // The finer nozzle keeps the plate's layers; what bridges is 0.2 high.
    assert!(of(1).all(|(.., height, _)| [0.1, 0.2].contains(height)));
    assert!(of(1).any(|(_, z, height, _)| *height == 0.1 && *z > 0.2));
    // Nothing is laid thicker than the room under it.
    assert!(
        lines
            .iter()
            .all(|(_, z, height, _)| *height <= z + 1e-6 || *height == 0.2)
    );
    // Nor is the tower said to be laid too thin.
    let thin = "prints every filament at the layer height";
    assert!(!notes.iter().any(|note| note.contains(thin)), "{notes:?}");
    // A plate whose first layer is not too thin keeps the tower it had.
    let plain = set.replace(r#"print_height": "0.1""#, r#"print_height": "0.2""#);
    let text = sliced(&apart, &plain).unwrap();
    let heights = tower_lines(&text);
    assert!(heights.iter().all(|line| line.2 <= 0.2), "{heights:?}");
}

/// The same where the first layer is raised for the larger nozzle.
#[test]
fn a_bambu_tower_on_a_raised_first_layer_is_laid_in_slabs() {
    let dir = tempfile::tempdir().unwrap();
    // The finer nozzle's part stands on the other's.
    let soup = cuboid([140.0, 150.0, 0.0], [160.0, 170.0, 1.6])
        .into_iter()
        .chain(cuboid([140.0, 150.0, 1.6], [160.0, 170.0, 3.2]));
    let path = dir.path().join("stack.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    assert_eq!(parts.len(), 2);
    for (at, part) in parts.into_iter().enumerate() {
        (model.set_part_filament(None, object, &[part], Some(at + 1))).unwrap();
    }
    let text = sliced(&model, &format!("{{{THIN_WITH_TOWER}}}")).unwrap();
    let lines = tower_lines(&text);
    let first = lines.iter().find(|line| line.0 == 0).unwrap();
    assert_eq!((first.1, first.2), (0.4, 0.4), "{lines:?}");
    for (_, z, height, _) in lines.iter().filter(|line| line.0 == 0) {
        assert!((0.16..=0.56).contains(height), "{height} at {z}");
    }
}

/// A tower that has to be moved is moved by the first layer the project
/// states, before that is raised for the larger nozzle: it stands where it
/// would with the finer nozzle's part on the bed.
#[test]
fn a_tower_is_moved_before_the_first_layer_is_raised() {
    let dir = tempfile::tempdir().unwrap();
    let soup = cuboid([140.0, 150.0, 0.0], [160.0, 170.0, 1.6])
        .into_iter()
        .chain(cuboid([140.0, 150.0, 1.6], [160.0, 170.0, 3.2]));
    let path = dir.path().join("stack.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let placed = |lower: usize| {
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        model.split_to_parts(None, object).unwrap();
        let parts = model.objects()[0].shape().part_ids().to_vec();
        for (part, filament) in parts.into_iter().zip([lower, 3 - lower]) {
            (model.set_part_filament(None, object, &[part], Some(filament))).unwrap();
        }
        let set = format!(r#"{{{THIN_WITH_TOWER}, "wipe_tower_x": "0", "wipe_tower_y": "220"}}"#);
        let (_, _, notes) = said(&model, 2, &set).unwrap();
        let moved = (notes.iter()).find_map(|note| note.split_once("moved to "));
        moved.unwrap_or_else(|| panic!("{notes:?}")).1.to_owned()
    };
    // Filament 1 is on the 0.8 mm nozzle.
    assert_eq!(placed(1), placed(2));
}

/// After the tower a line says its own height again, and after a bridge that
/// is the first of them so does the next: what the file gives for the height
/// and width of each fits its plastic.
#[test]
fn lines_after_a_bambu_tower_say_their_own_height() {
    let dir = tempfile::tempdir().unwrap();
    // A low block and a tall one for each nozzle: the top of the low one is
    // bridged while the tall one's walls and fill go on.
    let soup = [140.0, 170.0].into_iter().flat_map(|x| {
        [(120.0, 3.0), (150.0, 6.0)]
            .into_iter()
            .flat_map(move |(y, tall)| cuboid([x, y, 0.0], [x + 20.0, y + 20.0, tall]))
    });
    let path = dir.path().join("steps.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut blocks = Model::open(&path).unwrap();
    let object = blocks.objects()[0].id();
    blocks.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (blocks.objects().iter())
        .map(|object| object.id())
        .collect();
    assert_eq!(ids.len(), 4);
    for (at, id) in ids.into_iter().enumerate() {
        blocks.set_filament(None, id, at / 2 + 1).unwrap();
    }
    // Each nozzle lays every layer: no line is thicker than it but a bridge.
    let set = r#"{"layer_height": "0.3", "enable_prime_tower": "1"}"#;
    let text = sliced(&blocks, set).unwrap();
    let number = |text: &str| text.trim().parse::<f64>().unwrap();
    let filament = std::f64::consts::PI * 0.25 * 1.75 * 1.75;
    let (mut feature, mut height, mut width) = ("", 0.0, 0.0);
    let (mut at, mut looked, mut tower) = ([0.0, 0.0], 0, false);
    for line in text.lines() {
        if let Some(kind) = line.strip_prefix("; FEATURE: ") {
            feature = kind;
            tower |= kind == "Prime tower";
        } else if let Some(own) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = number(own);
        } else if let Some(own) = line.strip_prefix("; LINE_WIDTH: ") {
            width = number(own);
        } else if line.starts_with("G1 ") {
            let word =
                |axis| (line.split(' ')).find_map(|word| word.strip_prefix(axis).map(number));
            let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
            let length = (to[0] - at[0]).hypot(to[1] - at[1]);
            at = to;
            let solid = [
                "Outer wall",
                "Inner wall",
                "Sparse infill",
                "Internal solid infill",
            ];
            let fed = word('E').unwrap_or(0.0);
            if !tower || !solid.contains(&feature) || fed <= 0.0 || length < 3.0 {
                continue;
            }
            let said = height * (width - height * (1.0 - 0.25 * std::f64::consts::PI));
            let share = fed * filament / length / said;
            assert!(
                (0.6..1.5).contains(&share),
                "{share}: {feature}, {height}, {width}"
            );
            looked += 1;
        }
    }
    assert!(looked > 1000, "{looked}");
}

/// Under a smooth timelapse, and with "No sparse layers", the parts are laid
/// in slabs and the tower is not: each nozzle lays the plate's layers there,
/// which is said. What is printed after a
/// visit says its own height again.
#[test]
fn a_tower_on_every_layer_stands_beside_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let apart = two_blocks(dir.path(), 2.2, true);
    for more in [
        r#""timelapse_type": "1""#,
        r#""wipe_tower_no_sparse_layers": "1""#,
    ] {
        let set = format!("{{{THIN_WITH_TOWER}, {more}}}");
        let (text, remarks, notes) = said(&apart, 2, &set).unwrap();
        let weak = "The prime tower prints every filament at the layer height";
        let mut all = remarks.iter().chain(&notes);
        assert!(all.any(|note| note.contains(weak)), "{more}: {notes:?}");
        // No slab of the tower: 0.2 mm is what a bridge over its grid is.
        let lines = tower_lines(&text);
        for tool in [0, 1] {
            let own: Vec<_> = lines.iter().filter(|line| line.0 == tool).collect();
            assert!(!own.is_empty(), "{more}, {tool}");
            for (_, z, height, _) in own {
                assert!(*height < 0.2 + 1e-6, "{more}, {tool}: {height} at {z}");
            }
        }
        // The parts' slabs, by the height the file gives their outer walls.
        let coarse = laid(&text, 0);
        assert!(coarse.len() > 4, "{more}: {coarse:?}");
        for (z, height, ..) in coarse.iter().skip(1) {
            assert!((height - 0.2).abs() < 1e-6, "{more}: {height} at {z}");
        }
        for (z, height, ..) in laid(&text, 1) {
            assert!((height - 0.1).abs() < 1e-6, "{more}: {height} at {z}");
        }
    }
}

#[test]
fn what_is_not_done_with_slabs_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let apart = two_blocks(dir.path(), 2.2, true);
    let refused = |model: &Model, set: &str, why: &str| {
        let said = sliced(model, set).unwrap_err();
        assert!(
            said.contains(why) && said.contains("0.8 mm nozzle") && said.contains("no G-code"),
            "{set}: {said}"
        );
    };
    refused(
        &apart,
        &format!(r#"{{{THIN_WITH_TOWER}, "filament_type": ["PLA", "TPU"]}}"#),
        "prime tower for a TPU",
    );
    refused(
        &apart,
        r#"{"sparse_infill_rotate_template": "0,30"}"#,
        "rotation template",
    );
}

/// Resin wells beside slabs: the layers a pocket is cut in are the plate's,
/// and each nozzle's walls round it are laid in its own. Set on the objects,
/// as the larger nozzle has a process of its own, without wells.
#[test]
fn resin_wells_are_cut_beside_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let text = |wells: bool| {
        let mut model = two_blocks(dir.path(), 2.2, true);
        let ids: Vec<u64> = (model.objects().iter()).map(|own| own.id()).collect();
        let set = [
            ("resin_rim_layers".into(), Some("4".into())),
            ("resin_well_mode".into(), Some("lower_highest".into())),
        ];
        for id in ids.into_iter().filter(|_| wells) {
            model.set_object_settings(None, id, &set).unwrap();
        }
        let thin = r#"{"layer_height": "0.1", "initial_layer_print_height": "0.1"}"#;
        sliced(&model, thin).unwrap()
    };
    let (plain, wells) = (text(false), text(true));
    for tool in 0..2 {
        // The top 0.4 mm are open: nothing but walls is laid there.
        let above = |text: &str| -> f64 {
            let own = laid(text, tool).into_iter();
            own.filter(|(top, ..)| *top > 1.85).map(|own| own.2).sum()
        };
        let (open, whole) = (above(&wells), above(&plain));
        assert!(
            open < 0.4 * whole && open > 0.0,
            "{tool}: {open} of {whole}"
        );
        // Slabs still: the 0.8 mm nozzle lays every other layer.
        assert_eq!(laid(&wells, tool).len(), laid(&plain, tool).len());
    }
}

/// Loops round the contacts and woven layers are laid beside slabs, each
/// nozzle's supports in its own lines.
#[test]
fn loops_and_woven_layers_of_supports_go_with_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_shelves(dir.path(), 3.0);
    let with = |more: &str| {
        let set = format!(
            r#"{{"enable_support": "1", "support_type": "normal(auto)",
                "support_interface_filament": "2", "support_interface_top_layers": "4"{more}}}"#
        );
        sliced(&model, &set).unwrap()
    };
    let plain = with("");
    for (key, value) in [
        ("support_interface_loop_pattern", "1"),
        ("support_interface_interlock", "1"),
        ("support_interface_pattern", "concentric"),
        ("support_ironing", "1"),
    ] {
        let made = with(&format!(r#", "{key}": "{value}""#));
        assert_ne!(made, plain, "{key}");
        for tool in [0, 1] {
            // The part's own lines are what they were.
            let walls = |text: &str| -> Vec<_> {
                let all = laid(text, tool).into_iter();
                all.map(|(z, height, _, fed)| (z, height, fed))
                    .filter(|(.., fed)| *fed > 0.0)
                    .collect()
            };
            assert_eq!(walls(&made), walls(&plain), "{key}, T{tool}");
        }
    }
}

/// The top of a support in slabs is ironed by the nozzle that laid it, once
/// and with one layer's plastic, as in the reference; one part's ironing stays with the supports
/// under that part, which are then laid layer by layer.
#[test]
fn a_supports_top_in_slabs_is_ironed_by_its_own_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let ironed = |model: &Model, kind: &str, more: &str| -> [Vec<(usize, f64, f64)>; 2] {
        let set = format!(r#"{{"enable_support": "1", {kind}{more}}}"#);
        let text = sliced(model, &set).unwrap();
        [0, 1].map(|tool| lines_of(&text, tool, "Ironing"))
    };
    for kind in [
        r#""support_type": "normal(auto)""#,
        r#""support_type": "tree(auto)", "support_style": "tree_organic""#,
        r#""support_type": "tree(auto)", "support_style": "tree_hybrid""#,
    ] {
        // The contact is on the layer that ends at 3.0 mm, and a slab with it.
        let model = two_shelves(dir.path(), 3.2);
        let [large, fine] = ironed(&model, kind, r#", "support_ironing": "1""#);
        // The dense layers of the older trees are the finer nozzle's.
        let older = kind.contains("hybrid");
        let count = usize::from(!older);
        assert_eq!(
            (large.len(), fine.len()),
            (count, 1),
            "{kind}: {large:?} {fine:?}"
        );
        if !older {
            assert_eq!(large[0].0, fine[0].0, "{kind}");
            // The 0.8 has a slab of two layers under it and irons with what
            // the 0.4 does, not with a tenth of its own dense line.
            let ratio = large[0].2 / fine[0].2;
            assert!((ratio - 1.0).abs() < 0.1, "{kind}: {ratio}");
        }
        // Only the left shelf's object has its supports ironed.
        let mut own = two_shelves(dir.path(), 3.2);
        let first = own.objects()[0].id();
        let chosen = [("support_ironing".into(), Some("1".into()))];
        own.set_object_settings(None, first, &chosen).unwrap();
        let [left, right] = ironed(&own, kind, "");
        if older {
            let part = right[0].2 / fine[0].2;
            assert!(
                left.is_empty() && (part - 0.5).abs() < 0.1,
                "{kind}: {part}"
            );
        } else {
            assert!(
                right.is_empty() && left == large,
                "{kind}: {left:?} {right:?}"
            );
        }
        // One of two parts of the 0.8's object, both in its slabs.
        let mut parts = two_shelves(dir.path(), 3.2);
        let first = parts.objects()[0].id();
        let beside = Mesh::from_triangle_soup(cuboid([154.0, 150.0, 3.2], [166.0, 170.0, 4.4]));
        let beside = NewPart {
            name: "beside".into(),
            kind: PartKind::Normal,
            mesh: beside,
            transform: Transform::translation([0.0; 3]),
        };
        let part = parts.add_part(None, first, beside).unwrap();
        parts.set_part_settings(None, first, part, &chosen).unwrap();
        // Its object's supports are then in no slabs, as in the reference,
        // which is said.
        let [none, some] = ironed(&parts, kind, "");
        assert!(
            none.is_empty() && some.len() == 1,
            "{kind}: {none:?} {some:?}"
        );
        let told = |model: &Model| {
            let set = format!(r#"{{"enable_support": "1", {kind}}}"#);
            let notes = noted(model, 2, &set).unwrap().1;
            notes
                .iter()
                .any(|note| note.contains("support settings of a single part"))
        };
        assert!(told(&parts) && !told(&own), "{kind}");
        // The rest of its object is ironed where the object says so, and
        // the part its own way.
        let object = [("support_ironing".into(), Some("1".into()))];
        parts.set_object_settings(None, first, &object).unwrap();
        let loops = [("support_ironing_pattern".into(), Some("concentric".into()))];
        parts.set_part_settings(None, first, part, &loops).unwrap();
        let [_, all] = ironed(&parts, kind, "");
        let share = some[0].2 / all[0].2;
        assert!((0.25..0.75).contains(&share), "{kind}: {share}");
    }
}

/// An object's own layer height is what its slabs are made of, measured by
/// the finest nozzle on the plate and not by its own.
#[test]
fn an_object_of_its_own_layer_height_is_laid_in_its_own_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let with = |at: usize, height: &str| {
        let mut model = two_blocks(dir.path(), 2.2, true);
        let object = model.objects()[at].id();
        let own = [("layer_height".into(), Some(height.into()))];
        model.set_object_settings(None, object, &own).unwrap();
        sliced(&model, "{}").unwrap()
    };
    let up = |step: f64, count: u32| -> Vec<(f64, f64)> {
        std::iter::once((0.2, 0.2))
            .chain((1..=count).map(|at| (0.2 + f64::from(at) * step, step)))
            .collect()
    };
    // The 0.8's at 0.1 mm: two of its layers at a time.
    let text = with(0, "0.1");
    is(&laid(&text, 0), &up(0.2, 10));
    is(&laid(&text, 1), &up(0.2, 10));
    // The 0.4's at 0.1 mm: every one of them, and the other as before.
    let text = with(1, "0.1");
    is(&laid(&text, 0), &up(0.4, 5));
    is(&laid(&text, 1), &up(0.1, 20));
    // At 0.28 mm the 0.8's are as high as it can lay, 0.56 mm.
    let slabs = laid(&with(0, "0.28"), 0);
    is(&slabs[..4], &up(0.56, 3));
}

/// A part of an object with settings of its own lies in the object's slabs
/// with its own walls; on the first layer, which is in no slab, parts whose
/// walls are alike have them laid round both, as in the reference.
#[test]
fn a_part_with_settings_of_its_own_lies_in_the_objects_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let walls = |set: [(&str, &str); 1]| -> Vec<(f64, f64)> {
        let mut model = two_blocks(dir.path(), 2.2, true);
        let object = model.objects()[0].id();
        let mesh = Mesh::from_triangle_soup(cuboid([140.0, 170.0, 0.0], [160.0, 190.0, 2.2]));
        let part = model
            .add_part(
                None,
                object,
                NewPart {
                    name: "behind".into(),
                    kind: PartKind::Normal,
                    mesh,
                    transform: Transform::translation([0.0; 3]),
                },
            )
            .unwrap();
        let own = set.map(|(key, value)| (key.into(), Some(value.into())));
        model.set_part_settings(None, object, part, &own).unwrap();
        let slabs = laid(&sliced(&model, "{}").unwrap(), 0);
        let ladder: Vec<(f64, f64)> = std::iter::once((0.2, 0.2))
            .chain((1..=5).map(|at| (0.2 + f64::from(at) * 0.4, 0.4)))
            .collect();
        is(&slabs, &ladder);
        slabs.iter().map(|slab| (slab.2, slab.3)).collect()
    };
    let alike = walls([("sparse_infill_density", "40%")]);
    let other = walls([("wall_loops", "4")]);
    // Round 20 x 40 mm once, or round 20 x 20 twice, in lines 0.82 mm wide.
    let part = other[0].1 / alike[0].1;
    let expected = 4.0 * 19.18 / (19.18 + 39.18);
    assert!((part - expected).abs() < 0.01, "{part}, not {expected}");
    for (one, two) in alike.iter().zip(&other).skip(1) {
        assert!((one.1 / two.1 - 1.0).abs() < 0.01, "{one:?} {two:?}");
    }
}

/// Two parts of one object in two filaments of the larger nozzle, side by
/// side, are both laid in its slabs.
#[test]
fn parts_in_two_filaments_of_the_larger_nozzle_are_laid_in_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_blocks(dir.path(), 2.2, true);
    let object = model.objects()[0].id();
    // As big as the block, right behind it.
    let mesh = Mesh::from_triangle_soup(cuboid([140.0, 170.0, 0.0], [160.0, 180.0, 2.2]));
    let part = model
        .add_part(
            None,
            object,
            NewPart {
                name: "behind".into(),
                kind: PartKind::Normal,
                mesh,
                transform: Transform::translation([0.0; 3]),
            },
        )
        .unwrap();
    model
        .set_part_filament(None, object, &[part], Some(3))
        .unwrap();
    let set = r##"{"filament_map": ["2", "1", "2"],
        "filament_colour": ["#FF0000", "#00FF00", "#0000FF"]}"##;
    let text = sliced_in(&model, 3, set).unwrap();
    let ladder = [
        (0.2, 0.2),
        (0.6, 0.4),
        (1.0, 0.4),
        (1.4, 0.4),
        (1.8, 0.4),
        (2.2, 0.4),
    ];
    is(&laid(&text, 0), &ladder);
    is(&laid(&text, 2), &ladder);
}

/// What the prime tower lays at each height, by any tool: the height of its
/// lines, and the filament fed there by each of three.
fn tower(text: &str) -> Vec<(f64, f64, [f64; 3])> {
    let mut out: Vec<(f64, f64, [f64; 3])> = Vec::new();
    let (mut tool, mut z, mut height) = (0, 0.0_f64, 0.0);
    let mut on = false;
    for line in text.lines() {
        let number = |rest: &str| rest.trim().parse::<f64>().unwrap();
        if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = number(rest);
        } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            on = rest == "Prime tower";
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<usize>)
            && next < 3
        {
            tool = next;
        } else if ["G1 ", "G2 ", "G3 "]
            .iter()
            .any(|word| line.starts_with(word))
        {
            let code = line.split(';').next().unwrap();
            let word = |letter: char| {
                (code.split_whitespace())
                    .find_map(|word| word.strip_prefix(letter))
                    .map(number)
            };
            z = word('Z').unwrap_or(z);
            let fed = word('E').unwrap_or(0.0);
            if on && fed > 0.0 && (word('X').is_some() || word('Y').is_some()) {
                if out.last().is_none_or(|last| (last.0 - z).abs() > 1e-6) {
                    out.push((z, height, [0.0; 3]));
                }
                let last = out.last_mut().unwrap();
                assert!((last.1 - height).abs() < 1e-6, "{line} at {z}");
                last.2[tool] += fed;
            }
        }
    }
    out
}

#[test]
fn the_tower_stands_on_the_finer_nozzles_layers() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 2.2, true);
    let text = sliced(
        &model,
        r#"{"enable_prime_tower": "1", "wipe_tower_wall_type": "rectangle"}"#,
    )
    .unwrap();
    let ladder = [
        (0.2, 0.2),
        (0.6, 0.4),
        (1.0, 0.4),
        (1.4, 0.4),
        (1.8, 0.4),
        (2.2, 0.4),
    ];
    is(&laid(&text, 0), &ladder);
    // The reference's tower for this plate (H2D, pin 2611c93e95): the
    // height, and what each filament feeds into it there, in mm.
    let expected = [
        (0.2, 6.50, 34.52),
        (0.4, 0.0, 12.25),
        (0.6, 24.13, 9.80),
        (0.8, 6.50, 25.55),
        (1.0, 24.13, 9.80),
        (1.2, 6.50, 25.55),
        (1.4, 24.13, 9.80),
        (1.6, 6.50, 25.55),
        (1.8, 24.13, 9.80),
        (2.0, 6.50, 25.55),
        (2.2, 19.08, 9.65),
    ];
    let found = tower(&text);
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (one, (z, larger, finer)) in found.iter().zip(expected) {
        assert!(
            (one.0 - z).abs() < 1e-6
                && (one.1 - 0.2).abs() < 1e-6
                && (one.2[0] - larger).abs() < 0.05
                && (one.2[1] - finer).abs() < 0.05,
            "{one:?} for {z}: {larger} and {finer}"
        );
    }
}

/// A block 25 mm wide and 2.4 mm high with one 15 mm wide and as high on it,
/// the lower in filament 1 from the 0.8 mm nozzle of a Snapmaker U1, the
/// upper in filament 2 from a 0.4; the first layer, which only the larger
/// prints, is raised to 0.4 mm.
fn stacked(set: &str) -> Result<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stack.stl");
    let mesh = Mesh::from_triangle_soup(
        cuboid([100.0, 150.0, 0.0], [125.0, 175.0, 2.4])
            .into_iter()
            .chain(cuboid([105.0, 155.0, 2.4], [120.0, 170.0, 4.8])),
    );
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    assert_eq!(parts.len(), 2);
    for (at, part) in parts.into_iter().enumerate() {
        model
            .set_part_filament(None, object, &[part], Some(at + 1))
            .unwrap();
    }
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    };
    let mut settings = Settings::from_json(
        r##"{
            "nozzle_diameter": ["0.8", "0.4", "0.4", "0.4"],
            "min_layer_height": ["0.16", "0.08", "0.08", "0.08"],
            "max_layer_height": ["0.56", "0.28", "0.28", "0.28"],
            "filament_colour": ["#FF0000", "#00FF00"],
            "enable_prime_tower": "1"
        }"##,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides)
        .map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    Ok(String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap())
}

/// The tower of a U1 stands on the raised first layer and then on every
/// layer that prints, the larger nozzle's slabs up to where the finer one
/// comes, as the reference lays it, and Bambu's as well.
#[test]
fn a_tower_stands_on_a_first_layer_raised_for_the_larger_nozzle() {
    for kind in ["type2", "type1"] {
        let text = stacked(&format!(r#"{{"wipe_tower_type": "{kind}"}}"#)).unwrap();
        stands_on_a_raised_first_layer(&text, kind);
    }
}

fn stands_on_a_raised_first_layer(text: &str, kind: &str) {
    // Where the tower's lines lie and how high they are, by the tool.
    let mut at: Vec<(usize, f64, f64)> = Vec::new();
    let (mut tool, mut z, mut height, mut on) = (0, 0.0, 0.0, false);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(";HEIGHT:") {
            height = rest.trim().parse().unwrap();
        } else if let Some(rest) = line.strip_prefix(";TYPE:") {
            on = rest.trim() == "Prime tower";
        } else if ["T0", "T1"].contains(&line.trim()) {
            tool = usize::from(line.trim() == "T1");
        } else if line.starts_with("G1 ") {
            let word = |letter| {
                (line.split(';').next().unwrap().split_whitespace())
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            z = word('Z').unwrap_or(z);
            let laid = word('E').is_some_and(|fed| fed > 0.0) && word('X').is_some();
            if on && laid && at.last() != Some(&(tool, z, height)) {
                at.push((tool, z, height));
            }
        }
    }
    let mut expected = vec![
        (0, 0.4, 0.4),
        (0, 0.8, 0.4),
        (0, 1.2, 0.4),
        (0, 1.6, 0.4),
        (0, 2.0, 0.4),
        (0, 2.4, 0.4),
        (0, 2.6, 0.2),
        (1, 2.6, 0.2),
    ];
    if kind == "type1" {
        // The tool put away lays nothing there first.
        expected.remove(6);
    }
    assert_eq!(at, expected, "{kind}");
}

/// The tower's speeds are those of the filament that prints first: with a
/// 0.2 mm nozzle beside the 0.8, whose process has 40 mm/s for the first
/// layer, the reference lays it at the 0.8's 50.
#[test]
fn the_tower_goes_at_the_first_filaments_speed() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 1.0, true);
    let set = r#"{"enable_prime_tower": "1", "wipe_tower_wall_type": "rectangle",
        "nozzle_diameter": ["0.2", "0.8"], "min_layer_height": ["0.04", "0.16"],
        "max_layer_height": ["0.14", "0.56"], "layer_height": "0.1"}"#;
    let text = sliced(&model, set).unwrap();
    let (mut on, mut speed, mut fastest) = (false, 0.0, 0.0_f64);
    for line in text.lines() {
        if line.starts_with("; Z_HEIGHT: 0.3") {
            break;
        } else if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            on = feature == "Prime tower";
        } else if line.starts_with("G1 ") {
            let words = || line.split_whitespace();
            speed = (words().find_map(|word| word.strip_prefix('F')))
                .map_or(speed, |f| f.parse().unwrap());
            let fed = words().any(|word| word.starts_with('E') && !word.starts_with("E-"));
            if on && fed && words().any(|word| word.starts_with('X')) {
                fastest = fastest.max(speed);
            }
        }
    }
    assert!((fastest - 3000.0).abs() < 1.0, "{fastest}");
}

#[test]
fn over_the_finer_nozzles_part_the_tower_goes_on_in_slabs() {
    // Two blocks in filaments of the 0.8, 3.8 mm tall, with a lower one of
    // the 0.4 between them.
    let dir = tempfile::tempdir().unwrap();
    let soup = [(110.0_f32, 3.8_f32), (140.0, 1.4), (170.0, 3.8)]
        .into_iter()
        .flat_map(|(x, tall)| cuboid([x, 150.0, 0.0], [x + 20.0, 170.0, tall]));
    let path = dir.path().join("three.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    assert_eq!(ids.len(), 3);
    for (at, id) in ids.into_iter().enumerate() {
        model.set_filament(None, id, at + 1).unwrap();
    }
    let set = |tower: &str| {
        format!(
            r##"{{"enable_prime_tower": "{tower}", "filament_map": ["2", "1", "2"],
                "filament_colour": ["#FF0000", "#00FF00", "#0000FF"]}}"##
        )
    };
    let tops = [
        0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.8, 2.2, 2.6, 3.0, 3.4, 3.8,
    ];
    for with in ["1", "0"] {
        let text = sliced_in(&model, 3, &set(with)).unwrap();
        // The file has no layer where every part is in the middle of a slab.
        let said = |tag: &str| -> Vec<f64> {
            (text.lines())
                .skip_while(|line| !line.starts_with("; CHANGE_LAYER"))
                .filter_map(|line| line.strip_prefix(tag)?.trim().parse().ok())
                .collect()
        };
        let zs = said("; Z_HEIGHT: ");
        assert_eq!(zs, tops, "tower {with}");
        assert!(
            text.contains("; total layer number: 13"),
            "tower {with}: counted otherwise"
        );
        for tool in [0, 2] {
            let ladder: Vec<(f64, f64)> = [0.2, 0.6, 1.0, 1.4, 1.8, 2.2, 2.6, 3.0, 3.4, 3.8]
                .into_iter()
                .map(|z| (z, if z < 0.3 { 0.2 } else { 0.4 }))
                .collect();
            is(&laid(&text, tool), &ladder);
        }
        if with == "0" {
            continue;
        }
        // Each of the tower's layers lies on the one before it.
        let found = tower(&text);
        let at: Vec<f64> = found.iter().map(|one| one.0).collect();
        assert_eq!(at, tops);
        let mut below = 0.0;
        for (z, height, _) in &found {
            assert!((z - below - height).abs() < 1e-6, "{z}, {height} high");
            below = *z;
        }
    }
}

/// A block that leans out on every side from its foot at `x`, 10 mm wide,
/// to 25 mm wide 3 mm up.
fn leaning(x: f32) -> Vec<[[f32; 3]; 3]> {
    let ring = |out: f32, z: f32| {
        [
            [x - out, 160.0 - out, z],
            [x + out, 160.0 - out, z],
            [x + out, 160.0 + out, z],
            [x - out, 160.0 + out, z],
        ]
    };
    let (low, high) = (ring(5.0, 0.0), ring(12.5, 3.0));
    let mut faces = vec![
        [low[0], low[2], low[1]],
        [low[0], low[3], low[2]],
        [high[0], high[1], high[2]],
        [high[0], high[2], high[3]],
    ];
    for at in 0..4 {
        let next = (at + 1) % 4;
        faces.push([low[at], low[next], high[next]]);
        faces.push([low[at], high[next], high[at]]);
    }
    faces
}

#[test]
fn no_wall_of_a_slab_is_a_round_thread() {
    // Both blocks' walls hang over air: thick bridges would lay the larger
    // nozzle's 0.8 mm high, in slabs of 0.4.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("leaning.stl");
    let mesh = Mesh::from_triangle_soup([150.0, 180.0].into_iter().flat_map(leaning));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    assert_eq!(ids.len(), 2);
    for (at, id) in ids.into_iter().enumerate() {
        model.set_filament(None, id, at + 1).unwrap();
    }
    let set = r#"{"thick_bridges": "1", "detect_overhang_wall": "1"}"#;
    let text = sliced(&model, set).unwrap();
    let (mut feature, mut height, mut tool) = ("", 0.0, 0);
    let mut highest = [0.0_f64; 2];
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            feature = rest;
        } else if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = rest.trim().parse::<f64>().unwrap();
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<usize>)
            && next < 2
        {
            tool = next;
        } else if feature == "Overhang wall" && line.starts_with("G1 X") && line.contains(" E") {
            highest[tool] = highest[tool].max(height);
        }
    }
    assert!((highest[0] - 0.4).abs() < 1e-6, "{highest:?}");
    // The finer nozzle's are the round threads asked for.
    assert!(highest[1] > 0.3, "{highest:?}");
}

/// Where a part of the finer nozzle begins again above its last one, on the
/// layer a slab ends on, that nozzle purges at its own height: the tower
/// then has a layer for each inside the slab.
#[test]
fn a_finer_nozzle_that_comes_back_does_not_purge_a_slabs_height() {
    let dir = tempfile::tempdir().unwrap();
    let soup = [(140.0_f32, 5.8_f32), (170.0, 1.4)]
        .into_iter()
        .flat_map(|(x, tall)| cuboid([x, 150.0, 0.0], [x + 20.0, 170.0, tall]));
    let path = dir.path().join("two.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    for (at, id) in ids.iter().enumerate() {
        model.set_filament(None, *id, at + 1).unwrap();
    }
    // The slab from 3.4 to 3.8 has its lowest layer to itself.
    let mesh = Mesh::from_triangle_soup(cuboid([175.0, 155.0, 3.6], [185.0, 165.0, 5.0]));
    model
        .add_part(
            None,
            ids[1],
            NewPart {
                name: "above".into(),
                kind: PartKind::Normal,
                mesh,
                transform: Transform::translation([0.0; 3]),
            },
        )
        .unwrap();
    let text = sliced(&model, r#"{"enable_prime_tower": "1"}"#).unwrap();
    let found = tower(&text);
    let mut below = 0.0;
    let mut slabs = 0;
    for (z, height, fed) in &found {
        assert!((z - below - height).abs() < 1e-6, "{z}, {height} high");
        assert!(fed[1] == 0.0 || *height < 0.29, "{z}, {height} high");
        slabs += usize::from(*height > 0.39);
        below = *z;
    }
    assert!(slabs > 3, "{slabs} layers as high as a slab");
    assert!(
        (found.iter()).any(|(z, _, fed)| (z - 3.8).abs() < 1e-6 && fed[1] > 0.0),
        "nothing is purged where the part begins again"
    );
}

/// The finer nozzle irons with lines of its own width, whichever number its
/// filament has.
#[test]
fn ironing_goes_by_the_nozzle_the_filament_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 2.2, true);
    let text = sliced(&model, r#"{"ironing_type": "top"}"#).unwrap();
    let widths: Vec<f64> = (text.split("; FEATURE: Ironing").skip(1))
        .filter_map(|rest| {
            let own = rest.split("; FEATURE: ").next()?;
            let width = own.split("; LINE_WIDTH: ").nth(1)?;
            width.lines().next()?.trim().parse().ok()
        })
        .collect();
    assert!(!widths.is_empty());
    assert!(widths.iter().all(|width| *width < 0.45), "{widths:?}");
}

/// What a tool lays of `feature` on each layer: the layer, the lines'
/// width and the filament fed, in mm.
fn lines_of(text: &str, tool: u32, feature: &str) -> Vec<(usize, f64, f64)> {
    let mut out: Vec<(usize, f64, f64)> = Vec::new();
    let (mut in_hand, mut layer, mut width, mut now) = (0, 0, 0.0, "");
    for line in text.lines() {
        if line.starts_with("; CHANGE_LAYER") {
            layer += 1;
        } else if let Some(rest) = line.strip_prefix("; LINE_WIDTH: ") {
            width = rest.trim().parse().unwrap();
        } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            now = rest.trim();
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<u32>)
            && next < 4
        {
            in_hand = next;
        } else if in_hand == tool
            && now == feature
            && layer > 0
            && line.starts_with("G1 X")
            && let Some((_, fed)) = line.split_once(" E")
        {
            let fed: f64 = fed.split_whitespace().next().unwrap().parse().unwrap();
            match out.last_mut() {
                _ if fed <= 0.0 => {}
                Some(last) if (last.0, last.1) == (layer, width) => last.2 += fed,
                _ => out.push((layer, width, fed)),
            }
        }
    }
    out
}

/// Each object's brim is as wide as the nozzle that lays it asks, also an
/// automatic one; the reference lays both at the 0.8's 0.82 mm.
#[test]
fn each_nozzle_lays_the_brim_of_its_own_object() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 3.0, true);
    let set = r#"{"brim_type": "outer_only", "brim_width": "5"}"#;
    let text = sliced(&model, set).unwrap();
    for (tool, width) in [(0, 0.82), (1, 0.5)] {
        let brim = lines_of(&text, tool, "Brim");
        assert_eq!(brim.len(), 1, "{brim:?}");
        assert_eq!((brim[0].0, brim[0].1), (1, width));
        assert!(brim[0].2 > 15.0, "{brim:?}");
    }
}

/// A skirt of one layer is laid by the filament the plate starts with, at
/// its width. One that goes on beside slabs is laid from the finer nozzle
/// all the way up, as only that prints every layer.
#[test]
fn a_skirt_beside_slabs_goes_up_with_the_finer_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 3.0, true);
    let skirt = |tool, layers: u32| {
        let set = format!(
            r#"{{"skirt_loops": "2", "skirt_height": "{layers}", "brim_type": "no_brim"}}"#
        );
        (lines_of(&sliced(&model, &set).unwrap(), tool, "Skirt").into_iter())
            .map(|(layer, width, _)| (layer, width))
            .collect::<Vec<_>>()
    };
    let first = [skirt(0, 1), skirt(1, 1)].concat();
    assert!(matches!(first[..], [(1, 0.82 | 0.5)]), "{first:?}");
    assert_eq!(skirt(0, 3), []);
    assert_eq!(skirt(1, 3), [(1, 0.5), (2, 0.5), (3, 0.5)]);
    // A draft shield is a skirt up to the top, whatever its height.
    let set = r#"{"skirt_loops": "1", "draft_shield": "enabled", "brim_type": "no_brim"}"#;
    let shield = sliced(&model, set).unwrap();
    assert_eq!(lines_of(&shield, 0, "Skirt"), []);
    let layers = lines_of(&shield, 1, "Skirt");
    assert_eq!(layers.len(), 15);
    assert!(layers.iter().all(|(_, width, _)| *width == 0.5));
}

/// Above the finer nozzle's part, ten layers high, the larger lays the
/// skirt in its slabs, one line of 0.82 mm over two of 0.5; the reference
/// goes on with those of 0.82 mm all the way, whichever nozzle lays them.
#[test]
fn a_skirt_goes_on_above_the_finer_nozzles_part() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), [140.0, 170.0], [3.0, 2.0], true);
    for high in [
        r#""skirt_height": "13""#,
        r#""skirt_height": "1", "draft_shield": "enabled""#,
    ] {
        let set = format!(r#"{{"skirt_loops": "2", {high}, "brim_type": "no_brim"}}"#);
        let text = sliced(&model, &set).unwrap();
        let fine = lines_of(&text, 1, "Skirt");
        assert_eq!(fine.len(), 10, "{fine:?}");
        assert!(fine.iter().all(|(_, width, _)| *width == 0.5));
        // The rest of the slab from 1.8 to 2.2 mm, and whole ones.
        let wide = lines_of(&text, 0, "Skirt");
        let count = if high.contains("shield") { 3 } else { 2 };
        let layers: Vec<_> = wide
            .iter()
            .map(|(layer, width, _)| (*layer, *width))
            .collect();
        assert_eq!(layers, [(11, 0.82), (12, 0.82), (13, 0.82)][..count]);
        // (0.82 - 0.2146 h) h for each mm, 0.2 and 0.4 mm high.
        let more = wide[1].2 / wide[0].2;
        assert!((more - 1.8894).abs() < 0.01, "{more}");
    }
}

/// Each object's own skirt, layer by layer and object by object, is laid by
/// its nozzle at its width, and so is its brim; the reference lays all of
/// them 0.82 mm wide, and layer by layer both skirts from the 0.8.
#[test]
fn each_nozzle_lays_the_skirt_round_its_own_object() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), [60.0, 230.0], [3.0, 3.0], true);
    let fed = |lines: &[(usize, f64, f64)]| lines.iter().map(|line| line.2).sum::<f64>();
    let mut before: Option<[Vec<(f64, f64)>; 2]> = None;
    for order in ["by layer", "by object"] {
        let set = format!(
            r#"{{"skirt_type": "perobject", "skirt_loops": "2", "skirt_height": "3",
                "brim_type": "outer_only", "brim_width": "3", "print_sequence": "{order}"}}"#
        );
        let text = sliced(&model, &set).unwrap();
        let both = [(0, 0.82), (1, 0.5)].map(|(tool, width)| {
            let (skirt, brim) = (
                lines_of(&text, tool, "Skirt"),
                lines_of(&text, tool, "Brim"),
            );
            assert!(
                (skirt.iter().chain(&brim)).all(|line| line.1 == width),
                "{order}: {skirt:?} {brim:?}"
            );
            assert_eq!(brim.len(), 1, "{order}");
            // Three of a copy's own layers, slabs among them, object by
            // object; the slab up to the plate's third layer by layer.
            let slabs = tool == 0 && order == "by layer";
            assert_eq!(skirt.len(), if slabs { 2 } else { 3 }, "{order}");
            (fed(&brim), fed(&skirt))
        });
        assert!(
            (both[0].0 > 10.0) && (both[1].0 > 15.0),
            "{order}: {both:?}"
        );
        // The parts themselves are laid the same either way.
        let parts = [0, 1].map(|tool| {
            laid(&text, tool)
                .iter()
                .map(|at| (at.0, at.1))
                .collect::<Vec<_>>()
        });
        match &before {
            Some(before) => assert_eq!(before, &parts),
            None => before = Some(parts),
        }
    }
}

/// An object from both nozzles whose brim goes to the filament of the
/// nearest wall: each half is as wide as its own nozzle lays, and as much
/// is laid round the one as round the other; the reference lays both
/// halves 0.82 mm wide.
#[test]
fn a_brim_by_the_nearest_wall_is_as_wide_as_each_nozzle_lays() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), [140.0, 160.0], [3.0, 3.0], false);
    let set = r#"{"brim_type": "outer_only", "brim_width": "5",
        "brim_filament_source": "nearest_wall"}"#;
    let text = sliced(&model, set).unwrap();
    let brims = [(0, 0.82), (1, 0.5)].map(|(tool, width)| {
        let brim = lines_of(&text, tool, "Brim");
        assert!(
            !brim.is_empty() && brim.iter().all(|line| line.1 == width),
            "{brim:?}"
        );
        brim.iter().map(|line| line.2).sum::<f64>()
    });
    assert!((brims[0] / brims[1] - 1.0).abs() < 0.12, "{brims:?}");
}

/// Object by object each copy is a vase of its own, one from either nozzle:
/// one wall that rises all the way round, 0.2 mm a turn from the 0.4 and
/// 0.4 mm in the 0.8's slabs. The reference takes walls and fill of the
/// 0.8's own process, so that its vase is a filled block.
#[test]
fn a_vase_from_each_nozzle_rises_by_what_that_nozzle_lays() {
    let dir = tempfile::tempdir().unwrap();
    let model = blocks(dir.path(), [60.0, 230.0], [6.0, 6.0], true);
    let set = r#"{"spiral_mode": "1", "print_sequence": "by object",
        "skirt_loops": "0", "brim_type": "no_brim"}"#;
    let text = sliced(&model, set).unwrap();
    for feature in ["Inner wall", "Sparse infill"] {
        assert!(
            !text.contains(&format!("; FEATURE: {feature}")),
            "{feature}"
        );
    }
    // Where each tool's outer walls lie, move by move.
    let (mut tool, mut wall, mut z) = (0, false, 0.0);
    let mut at: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for line in text.lines() {
        if let Some(feature) = line.strip_prefix("; FEATURE: ") {
            wall = feature.trim() == "Outer wall";
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<usize>)
            && next < 2
        {
            tool = next;
        } else if line.starts_with("G1 ") {
            let word = |axis| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(axis)?.parse::<f64>().ok())
            };
            z = word('Z').unwrap_or(z);
            if wall && word('X').is_some() && word('E').is_some_and(|fed| fed > 0.0) {
                at[tool].push(z);
            }
        }
    }
    for (tool, rise) in [(0, 0.4), (1, 0.2)] {
        let at = &at[tool];
        assert!((at.last().unwrap() - 6.0).abs() < 1e-6, "{tool}: {at:?}");
        // Above the bottom no side goes up by more than its share, a
        // quarter of the turn and what a corner's rounding takes.
        let steps: Vec<f64> = (at.windows(2).filter(|pair| pair[0] > 1.0))
            .map(|pair| pair[1] - pair[0])
            .collect();
        let most = steps.iter().copied().fold(0.0, f64::max);
        assert!(steps.iter().all(|step| *step >= 0.0), "{tool}");
        assert!(
            (0.2..=0.26).contains(&(most / rise)),
            "{tool}: {most} of {rise}"
        );
    }
}

/// What supports there are on each layer: the tool, whether they are dense,
/// how high and wide the lines are, and the filament fed, in mm.
fn supports_of(text: &str) -> Vec<(f64, u32, bool, f64, f64, f64)> {
    let mut out: Vec<(f64, u32, bool, f64, f64, f64)> = Vec::new();
    let (mut in_hand, mut z, mut height, mut width, mut now) = (0, 0.0, 0.0, 0.0, "");
    for line in text.lines() {
        let number = |rest: &str| rest.trim().parse::<f64>().unwrap();
        if let Some(rest) = line.strip_prefix("; Z_HEIGHT: ") {
            z = number(rest);
        } else if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
            height = number(rest);
        } else if let Some(rest) = line.strip_prefix("; LINE_WIDTH: ") {
            width = number(rest);
        } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            now = rest.trim();
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(Ok(next)) = rest.split_whitespace().next().map(str::parse::<u32>)
            && next < 4
        {
            in_hand = next;
        } else if now.starts_with("Support")
            && (line.starts_with("G1 X") || line.starts_with("G1 Y"))
            && let Some((_, fed)) = line.split_once(" E")
        {
            let fed = number(fed.split_whitespace().next().unwrap());
            let dense = now == "Support interface";
            let same = out.iter_mut().find(|one| {
                one.0 == z
                    && one.1 == in_hand
                    && one.2 == dense
                    && one.3 == height
                    && one.4 == width
            });
            match same {
                _ if fed <= 0.0 => {}
                Some(one) => one.5 += fed,
                None => out.push((z, in_hand, dense, height, width, fed)),
            }
        }
    }
    out
}

/// Where no nozzle takes layers together the dense layers under a part are
/// its own nozzle's all the same, as wide as that lays them
/// (SupportMergePlan.cpp `finest_interface_for_slab`), and the body is laid as
/// on any plate.
#[test]
fn dense_layers_are_laid_by_their_objects_nozzle_without_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_shelves(dir.path(), 3.2);
    let set = r#"{"enable_support": "1", "layer_height": "0.3", "support_type": "normal(auto)"}"#;
    let found = supports_of(&sliced(&model, set).unwrap());
    let widths = |dense: bool, tool: u32| -> Vec<f64> {
        (found.iter())
            .filter(|one| one.0 > 0.3 && one.1 == tool && one.2 == dense)
            .map(|one| one.4)
            .collect()
    };
    for (tool, own) in [(0, 0.82), (1, 0.42)] {
        let dense = widths(true, tool);
        assert!(!dense.is_empty(), "T{tool}");
        let as_wide = |width: &f64| (width - own).abs() < 1e-6;
        assert!(dense.iter().all(as_wide), "T{tool}: {dense:?}");
    }
    let body = [widths(false, 0), widths(false, 1)].concat();
    let first = body[0];
    assert!(
        body.iter().all(|width| (width - first).abs() < 1e-6),
        "{body:?}"
    );
}

/// Each object's supports are laid by its own nozzle, the 0.8's in slabs of
/// two layers with the lines it lays for supports; on the bed too, each at
/// its first layer's width.
#[test]
fn supports_are_laid_in_the_slabs_of_their_objects_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    // The contact is on the layer that ends at 3.0 mm, and a slab with it.
    let model = two_shelves(dir.path(), 3.2);
    for kind in [
        r#""support_type": "normal(auto)""#,
        r#""support_type": "tree(auto)", "support_style": "tree_organic""#,
        r#""support_type": "tree(auto)", "support_style": "tree_hybrid""#,
    ] {
        let set = format!(r#"{{"enable_support": "1", {kind}}}"#);
        let found = supports_of(&sliced(&model, &set).unwrap());
        for (z, tool, dense, height, width, _) in &found {
            let told = format!("{kind}: {z} T{tool} {dense} {height} {width}");
            let first = (z - 0.2).abs() < 1e-6;
            let slab = ((z - 0.2) / 0.4 - ((z - 0.2) / 0.4).round()).abs() < 1e-6;
            // The dense layers of the older trees are laid layer by layer,
            // by the nozzle that lays every one.
            let own = match (*tool, first) {
                (0, true) => (0.2, 0.82),
                (0, false) => {
                    assert!(slab, "{told}");
                    (0.4, 0.82)
                }
                (_, true) => (0.2, 0.5),
                (_, false) => (0.2, 0.42),
            };
            assert!((height - own.0).abs() < 1e-6, "{told}");
            assert!((width - own.1).abs() < 1e-6, "{told}");
            assert!(*z < 3.0 + 1e-6, "{told}");
        }
        let fed = |tool: u32| -> f64 {
            (found.iter().filter(|one| one.1 == tool))
                .map(|one| one.5)
                .sum()
        };
        assert!(
            fed(0) > 10.0 && fed(1) > 10.0,
            "{kind}: {} {}",
            fed(0),
            fed(1)
        );
    }
}

/// Lines of a support that end inside a slab are laid by the nozzle that
/// lays every layer, and what is chosen for the supports lays them, at its
/// own width.
#[test]
fn a_supports_thin_layers_and_chosen_filaments_go_to_a_nozzle_that_lays_them() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_shelves(dir.path(), 3.0);
    let normal = r#""enable_support": "1", "support_type": "normal(auto)""#;
    // Contacts on the layer that ends at 2.8 mm, in the middle of a slab.
    let found = supports_of(&sliced(&model, &format!("{{{normal}}}")).unwrap());
    let top: Vec<_> = found.iter().filter(|one| one.0 > 2.7).collect();
    assert!(top.iter().all(|one| one.1 == 1 && one.3 < 0.21), "{top:?}");
    assert!(!top.is_empty());
    // All of them in filament 2: no slabs, and none of it from the 0.8.
    let set =
        format!(r#"{{{normal}, "support_filament": "2", "support_interface_filament": "2"}}"#);
    let found = supports_of(&sliced(&model, &set).unwrap());
    assert!(
        found
            .iter()
            .all(|one| one.1 == 1 && one.3 < 0.21 && one.4 < 0.51)
    );
    // The dense layers in filament 1, asked for by the 0.4's object alone.
    let mut own = two_shelves(dir.path(), 3.2);
    let second = own.objects()[1].id();
    let chosen = [("support_interface_filament".into(), Some("1".into()))];
    own.set_object_settings(None, second, &chosen).unwrap();
    let found = supports_of(&sliced(&own, &format!("{{{normal}}}")).unwrap());
    let dense: Vec<_> = found.iter().filter(|one| one.2).collect();
    assert!(
        !dense.is_empty()
            && dense
                .iter()
                .all(|one| one.1 == 0 && (one.4 - 0.82).abs() < 1e-6),
        "{dense:?}"
    );
    assert!(found.iter().any(|one| one.1 == 1 && !one.2));
}

/// Supports no filament is chosen for ask for none: with the walls and fill
/// of the 0.4's object flushed into, no change is made to it for its
/// supports' bodies alone. The 0.8 lays their lines, as wide as they were
/// made, where it lays them so thin; the dense layers are planned for the
/// 0.4 and stay in it.
#[test]
fn no_change_is_made_for_a_supports_body_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_shelves(dir.path(), 3.2);
    let second = model.objects()[1].id();
    let into = [("flush_into_objects".into(), Some("1".into()))];
    model.set_object_settings(None, second, &into).unwrap();
    for (least, lays) in [("0.16", true), ("0.24", false)] {
        let set = format!(
            r#"{{"enable_support": "1", "enable_prime_tower": "1",
                "support_type": "normal(auto)", "min_layer_height": ["0.08", "{least}"]}}"#
        );
        let found = supports_of(&sliced(&model, &set).unwrap());
        let of = |tool: u32, dense: bool, thin: bool| -> f64 {
            (found.iter())
                .filter(|one| {
                    one.0 > 0.3 && one.1 == tool && one.2 == dense && (one.3 < 0.21) == thin
                })
                .map(|one| one.5)
                .sum()
        };
        assert_eq!(of(0, false, true) > 1.0, lays, "{found:?}");
        assert_eq!(of(1, false, true) > 1.0, !lays, "{found:?}");
        assert!(of(0, false, false) > 10.0 && of(1, true, true) > 1.0);
        for one in found.iter().filter(|one| one.0 > 0.3 && one.3 < 0.21) {
            assert!((one.4 - 0.42).abs() < 1e-6, "{one:?}");
        }
    }
}

/// The body's stripes in woven layers are never in the dense layers'
/// filament, also where the walls and fill of the object they are for were
/// flushed into: on those layers a change is made for them.
#[test]
fn the_stripes_of_woven_layers_take_no_flush() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_shelves(dir.path(), 3.2);
    let into = [("flush_into_objects".into(), Some("1".into()))];
    for at in 0..2 {
        let object = model.objects()[at].id();
        model.set_object_settings(None, object, &into).unwrap();
    }
    let set = r#"{"enable_support": "1", "support_type": "normal(auto)",
        "support_interface_filament": "1", "support_interface_top_layers": "4",
        "support_interface_interlock": "1", "enable_prime_tower": "1"}"#;
    let found = supports_of(&sliced(&model, set).unwrap());
    // The contact is on the layer that ends at 3.0 mm, and two are woven
    // under it.
    for woven in [2.6, 2.8] {
        let body = |tool: u32| -> f64 {
            (found.iter())
                .filter(|one| (one.0 - woven).abs() < 1e-6 && one.1 == tool && !one.2)
                .map(|one| one.5)
                .sum()
        };
        assert!(
            body(0) == 0.0 && body(1) > 1.0,
            "{woven}: {} {}",
            body(0),
            body(1)
        );
    }
}

/// Each object stands on a raft from its own nozzle, but where a layer of
/// it is higher than that lays: the 0.4's at most 0.28 mm.
#[test]
fn a_raft_is_laid_by_nozzles_that_lay_its_height() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 2.2, true);
    let found = supports_of(&sliced(&model, r#"{"raft_layers": "3"}"#).unwrap());
    let tools = |z: f64| -> Vec<(u32, f64)> {
        (found.iter())
            .filter(|one| (one.0 - z).abs() < 1e-6)
            .map(|one| (one.1, one.4))
            .collect()
    };
    let mut first = tools(0.2);
    first.sort_by_key(|one| one.0);
    assert_eq!(first, [(0, 0.82), (1, 0.5)]);
    assert_eq!(tools(0.5), [(0, 0.82)]);
    assert_eq!(tools(0.8), [(0, 0.82)]);
    let found = supports_of(
        &sliced(
            &model,
            r#"{"raft_layers": "3", "support_filament": "2", "support_interface_filament": "2"}"#,
        )
        .unwrap(),
    );
    assert!(
        found.iter().all(|one| one.1 == 1 && one.3 < 0.28 + 1e-6),
        "{found:?}"
    );
}

/// Walls the finer nozzle lays only within a modifier or a height range
/// count for how the larger one lays its own: in slabs, beside the finer
/// one's layers of the same object.
#[test]
fn walls_in_a_modifier_or_a_height_range_measure_the_slabs_too() {
    let dir = tempfile::tempdir().unwrap();
    let both = |model: &Model, finer: &[(f64, f64)]| {
        let text = sliced(model, "{}").unwrap();
        let slabs = laid(&text, 0);
        assert!(
            slabs.iter().any(|one| (one.1 - 0.4).abs() < 1e-6),
            "{slabs:?}"
        );
        is(&laid(&text, 1), finer);
    };
    let all_in_the_first = |lefts: [f32; 2]| {
        let mut model = blocks(dir.path(), lefts, [2.2, 1.2], false);
        let object = model.objects()[0].id();
        let parts = model.objects()[0].shape().part_ids().to_vec();
        model
            .set_part_filament(None, object, &[parts[1]], Some(1))
            .unwrap();
        (model, object, parts[1])
    };
    let (mut ranged, object, _) = all_in_the_first([100.0, 130.0]);
    assert!(sliced(&ranged, "{}").is_ok());
    let range = |filament: &str| {
        vec![LayerRange {
            min_z: 0.8,
            max_z: 1.6,
            settings: vec![
                ("layer_height".to_owned(), "0.2".to_owned()),
                ("extruder".to_owned(), filament.to_owned()),
            ],
        }]
    };
    ranged.set_height_ranges(None, object, range("2")).unwrap();
    // The layers from 0.8 to 1.6 mm.
    both(&ranged, &[(1.0, 0.2), (1.2, 0.2), (1.4, 0.2), (1.6, 0.2)]);
    ranged.set_height_ranges(None, object, range("1")).unwrap();
    assert!(sliced(&ranged, "{}").is_ok());

    let modified = |lefts: [f32; 2]| {
        let mut model = blocks(dir.path(), lefts, [2.2, 1.2], false);
        let object = model.objects()[0].id();
        let part = model.objects()[0].shape().part_ids()[1];
        model
            .set_part_kind(None, object, &[part], PartKind::Modifier)
            .unwrap();
        model
    };
    let up =
        |top: usize| -> Vec<(f64, f64)> { (1..=top).map(|at| (at as f64 * 0.2, 0.2)).collect() };
    both(&modified([100.0, 115.0]), &up(6));
    // One that holds nothing of the object lays nothing.
    let clear = sliced(&modified([100.0, 130.0]), "{}").unwrap();
    assert!(laid(&clear, 1).is_empty());
}

/// Supports, a raft and a prime tower in a filament the project does not
/// have are laid by the nozzle of what takes its place, as high and as wide
/// as that one lays them.
#[test]
fn a_missing_filaments_supports_are_laid_by_the_first_ones_nozzle() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_shelves(dir.path(), 3.0);
    model
        .add_filament(None, "#00FF00", &FlushBasis::default())
        .unwrap();
    assert_eq!(model.filament_count(), 3);
    let lines = |set: &str| -> Vec<String> {
        let map = r#""filament_map": ["2", "1", "1"], "#;
        let text = sliced_in(&model, 3, &set.replacen('{', &format!("{{{map}"), 1)).unwrap();
        (text.lines().filter(|line| !line.starts_with("; ")))
            .map(str::to_owned)
            .collect()
    };
    let same = |missing: &str, had: &str| {
        assert!(lines(missing) == lines(had), "{missing}: the files differ");
    };
    for keys in [
        // With the other left open any nozzle might print it, which the
        // finer cannot at this width (edge-engine `refusal`).
        r#""support_filament": "N", "support_interface_filament": "1""#,
        r#""support_filament": "1", "support_interface_filament": "N""#,
    ] {
        for raft in ["0", "3"] {
            let set = format!(
                r#"{{"enable_support": "1", "support_type": "normal(auto)", "raft_layers": "{raft}", {keys}}}"#
            );
            same(&set.replace('N', "14"), &set.replace('N', "1"));
        }
    }
    let tower = r#"{"enable_prime_tower": "1", "wipe_tower_filament": "N"}"#;
    same(&tower.replace('N', "14"), &tower.replace('N', "0"));
}

/// A deck 2.4 mm thick from `under` mm between two posts 15 mm apart, in
/// one piece.
fn deck(under: f32) -> Vec<[[f32; 3]; 3]> {
    let top = under + 2.4;
    let (y0, y1) = (150.0, 175.0);
    let mut soup: Vec<[[f32; 3]; 3]> = Vec::new();
    for [x0, x1, z0, z1] in [
        [130.0, 135.0, 0.0, under],
        [150.0, 155.0, 0.0, under],
        [130.0, 135.0, under, top],
        [135.0, 150.0, under, top],
        [150.0, 155.0, under, top],
    ] {
        soup.push([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1]]);
        soup.push([[x0, y0, z0], [x1, y0, z1], [x0, y0, z1]]);
        soup.push([[x0, y1, z0], [x1, y1, z1], [x1, y1, z0]]);
        soup.push([[x0, y1, z0], [x0, y1, z1], [x1, y1, z1]]);
    }
    let round = [
        [130.0, 0.0],
        [135.0, 0.0],
        [135.0, under],
        [150.0, under],
        [150.0, 0.0],
        [155.0, 0.0],
        [155.0, under],
        [155.0, top],
        [150.0, top],
        [135.0, top],
        [130.0, top],
        [130.0, under],
    ];
    for (at, [xa, za]) in round.into_iter().enumerate() {
        let [xb, zb] = round[(at + 1) % round.len()];
        soup.push([[xa, y0, za], [xa, y1, za], [xb, y1, zb]]);
        soup.push([[xa, y0, za], [xb, y1, zb], [xb, y0, zb]]);
    }
    soup
}

/// A bridge under a slab fills the slab's height, as the same bridge does
/// from a nozzle whose layers are that high. The reference gives it one
/// layer's plastic there, half of it.
#[test]
fn a_bridge_under_a_slab_fills_the_slab() {
    let dir = tempfile::tempdir().unwrap();
    // A deck from 6.2 mm, where a slab begins, and a block for the finer
    // nozzle beside it.
    let deck = || deck(6.2);
    let opened = |name: &str, soup: Vec<[[f32; 3]; 3]>| {
        let path = dir.path().join(name);
        let mesh = Mesh::from_triangle_soup(soup);
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        Model::open(&path).unwrap()
    };

    // The plastic for each mm of the bridge, how high it is said to be and
    // where the nozzle is.
    let bridge = |model: &Model, set: &str| -> (f64, f64, f64) {
        let text = sliced(model, set).unwrap();
        let (mut feature, mut height, mut z) = ("", 0.0, 0.0);
        let (mut at, mut laid, mut long, mut found) = ([0.0_f64; 2], 0.0, 0.0, (0.0, 0.0));
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("; FEATURE: ") {
                feature = rest;
            } else if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
                height = rest.trim().parse::<f64>().unwrap();
            } else if line.starts_with("G1 ") {
                let word = |name: char| {
                    (line
                        .split_whitespace()
                        .find_map(|word| word.strip_prefix(name)))
                    .and_then(|number| number.parse::<f64>().ok())
                };
                z = word('Z').unwrap_or(z);
                let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
                let run = (to[0] - at[0]).hypot(to[1] - at[1]);
                if feature == "Bridge" && run > 3.0 && word('E').is_some_and(|e| e > 0.0) {
                    laid += word('E').unwrap();
                    long += run;
                    found = (height, z);
                }
                at = to;
            }
        }
        assert!(long > 100.0, "{long} mm of bridge");
        (laid / long, found.0, found.1)
    };
    let set = r#"{"thick_bridges": "0"}"#;
    let alone = bridge(
        &opened("deck.stl", deck()),
        r#"{"thick_bridges": "0", "layer_height": "0.4", "initial_layer_print_height": "0.2"}"#,
    );
    let block = cuboid([175.0, 150.0, 0.0], [195.0, 172.0, 6.0]);
    let mut model = opened("both.stl", deck().into_iter().chain(block).collect());
    let both = model.objects()[0].id();
    model.split_to_objects(None, both).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    assert_eq!(ids.len(), 2);
    for (at, id) in ids.into_iter().enumerate() {
        model.set_filament(None, id, at + 1).unwrap();
    }
    let slab = bridge(&model, set);
    assert!(
        (slab.1 - 0.4).abs() < 1e-6 && (slab.2 - 6.6).abs() < 1e-6,
        "{slab:?}"
    );
    assert!(
        (slab.0 - alone.0).abs() < 0.01 * alone.0,
        "{slab:?} {alone:?}"
    );
}

/// Supports matched to what they touch (`support_filament_matching`) go with
/// their own object's nozzle, slabs and all; and where a filament of the
/// other one is chosen for them, whose lines the object's cannot lay, they
/// stay in it, which a note says.
#[test]
fn matched_supports_stay_with_a_nozzle_that_lays_their_lines() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_shelves(dir.path(), 3.2);
    let laid = |more: &str| {
        let set = format!(
            r##"{{"enable_support": "1", "support_type": "normal(auto)",
                "filament_map": ["2", "1", "1"],
                "filament_colour": ["#FF0000", "#00FF00", "#0000FF"]{more}}}"##
        );
        let (text, notes) = noted(&model, 3, &set).unwrap();
        let notes = (notes.into_iter())
            .filter(|note| note.contains("support_filament_matching"))
            .collect::<Vec<_>>();
        (supports_of(&text), notes)
    };
    let matching = r#", "support_filament_matching": "1""#;
    let (off, _) = laid("");
    let (on, notes) = laid(matching);
    assert_eq!(on, off);
    assert!(notes.is_empty(), "{notes:?}");
    // Dense layers in filament 3, of the 0.4 as filament 2 is: under the
    // 0.4's object they go to 2, and under the 0.8's they stay in 3.
    let dense = |found: &[(f64, u32, bool, f64, f64, f64)], tool: u32| -> (f64, bool) {
        let lines = found.iter().filter(|one| one.1 == tool && one.2);
        lines.fold((0.0, true), |(fed, fits), one| {
            (fed + one.5, fits && one.3 < 0.21 && one.4 < 0.43)
        })
    };
    let chosen = r#", "support_interface_filament": "3""#;
    let (all, _) = laid(chosen);
    let (matched, notes) = laid(&format!("{chosen}{matching}"));
    assert_eq!((dense(&all, 0).0, dense(&all, 1).0), (0.0, 0.0));
    let (whole, stays, goes) = (dense(&all, 2), dense(&matched, 2), dense(&matched, 1));
    assert!(whole.1 && stays.1 && goes.1);
    assert!((stays.0 - whole.0 / 2.0).abs() < 0.5 && (goes.0 - whole.0 / 2.0).abs() < 0.5);
    assert_eq!(dense(&matched, 0).0, 0.0);
    assert!(notes.len() == 1 && notes[0].contains("printed in filament 1, whose nozzle"));
}

/// The bands of a locked zigzag keep their widths in slabs, and what it lays
/// in place of the solid surfaces is as high as the slab.
#[test]
fn a_locked_zigzags_bands_keep_their_widths_in_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = [[130.0, 150.0], [175.0, 195.0]]
        .iter()
        .flat_map(|[from, to]| cuboid([*from, 150.0, 0.0], [*to, 172.0, 6.0]));
    let path = dir.path().join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(blocks);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let both = model.objects()[0].id();
    model.split_to_objects(None, both).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    for (at, id) in ids.iter().enumerate() {
        model.set_filament(None, *id, at + 1).unwrap();
    }
    for all in ["0", "1"] {
        let own = [
            ("sparse_infill_pattern", "lockedzag"),
            ("skin_infill_line_width", "0.9"),
            ("skeleton_infill_line_width", "1"),
            ("infill_instead_top_bottom_surfaces", all),
        ]
        .map(|(key, value)| (key.to_owned(), Some(value.to_owned())));
        model.set_object_settings(None, ids[0], &own).unwrap();
        let text = sliced(&model, "{}").unwrap();
        let (mut height, mut sparse) = (0.0, false);
        let mut widths = std::collections::BTreeSet::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("; LAYER_HEIGHT: ") {
                height = rest.trim().parse::<f64>().unwrap();
            } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
                sparse = rest.trim() == "Sparse infill";
            } else if let Some(rest) = line.strip_prefix("; LINE_WIDTH: ")
                && sparse
                && height > 0.35
            {
                widths.insert(rest.trim().to_owned());
            }
        }
        assert_eq!(
            widths.into_iter().collect::<Vec<_>>(),
            ["0.9", "1"],
            "{all}"
        );
    }
}

/// Nothing is held up under a bridge a slab lays, whichever of the slab's
/// layers it begins on. Where it is the first one the reference finds no
/// walls and no fill on it, and holds the whole bridge up.
#[test]
fn no_support_goes_under_a_bridge_laid_in_slabs() {
    let dir = tempfile::tempdir().unwrap();
    // Slabs begin at 6.2 and at 6.6 mm.
    for under in [6.2, 6.4] {
        let block = cuboid([175.0, 150.0, 0.0], [195.0, 172.0, 6.0]);
        let soup: Vec<[[f32; 3]; 3]> = deck(under).into_iter().chain(block).collect();
        let mesh = Mesh::from_triangle_soup(soup);
        let path = dir.path().join("deck.stl");
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        let mut model = Model::open(&path).unwrap();
        let both = model.objects()[0].id();
        model.split_to_objects(None, both).unwrap();
        let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
        assert_eq!(ids.len(), 2);
        let first = ids[0];
        for (at, id) in ids.into_iter().enumerate() {
            model.set_filament(None, id, at + 1).unwrap();
        }
        let held = |model: &Model, set: &str| !supports_of(&sliced(model, set).unwrap()).is_empty();
        let normal = r#""enable_support": "1", "support_type": "normal(auto)""#;
        assert!(held(&model, &format!("{{{normal}}}")), "{under}");
        assert!(
            !held(
                &model,
                &format!(r#"{{{normal}, "bridge_no_support": "1"}}"#)
            ),
            "{under}"
        );
        let tree = r#""enable_support": "1", "support_type": "tree(auto)""#;
        // The deck is 25 mm deep, and a short bridge is short both ways.
        assert!(
            held(&model, &format!(r#"{{{tree}, "max_bridge_length": "20"}}"#)),
            "{under}"
        );
        assert!(
            !held(&model, &format!(r#"{{{tree}, "max_bridge_length": "30"}}"#)),
            "{under}"
        );
        // Laid as a locked zigzag's skin it is no bridge, and is held up.
        let own = [
            ("sparse_infill_pattern", "lockedzag"),
            ("infill_instead_top_bottom_surfaces", "1"),
        ]
        .map(|(key, value)| (key.to_owned(), Some(value.to_owned())));
        model.set_object_settings(None, first, &own).unwrap();
        assert!(
            held(
                &model,
                &format!(r#"{{{normal}, "bridge_no_support": "1"}}"#)
            ),
            "{under}"
        );
        assert!(
            held(&model, &format!(r#"{{{tree}, "max_bridge_length": "30"}}"#)),
            "{under}"
        );
    }
}
