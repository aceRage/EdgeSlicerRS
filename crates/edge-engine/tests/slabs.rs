//! Plates that print from nozzles of two sizes, where the larger takes
//! several layers together as slabs (the reference's
//! `AdaptiveLayerMerge.cpp`): a Bambu Lab H2D with a 0.4 and a 0.8 mm nozzle.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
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
    let soup = [140.0_f32, 170.0]
        .into_iter()
        .flat_map(|x| cuboid([x, 150.0, 0.0], [x + 20.0, 170.0, tall]));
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
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL H2D");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![filament; 2],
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
    Ok(String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap())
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
            && next < 2
        {
            in_hand = next;
        } else if layers
            && in_hand == tool
            && feature != "Custom"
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

#[test]
fn a_block_that_ends_inside_a_slab_ends_at_its_height() {
    let dir = tempfile::tempdir().unwrap();
    let text = sliced(&two_blocks(dir.path(), 2.0, true), "{}").unwrap();
    // Nine layers over the first: four slabs and a layer of its own.
    let ladder = [
        (0.2, 0.2),
        (0.6, 0.4),
        (1.0, 0.4),
        (1.4, 0.4),
        (1.8, 0.4),
        (2.0, 0.2),
    ];
    is(&laid(&text, 0), &ladder);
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
    refused(&apart, r#"{"enable_prime_tower": "1"}"#, "prime tower");
    refused(&apart, r#"{"enable_support": "1"}"#, "support");
    refused(&apart, r#"{"raft_layers": "2"}"#, "raft");
    refused(
        &apart,
        r#"{"initial_layer_print_height": "0.1"}"#,
        "first layer too thin",
    );
    refused(&two_blocks(dir.path(), 2.2, false), "{}", "both nozzles");
    // Of one object only: it is laid out by itself, and what it is refused
    // for has to be seen all the same.
    let mut own = two_blocks(dir.path(), 2.2, true);
    let first = own.objects()[0].id();
    own.set_object_settings(None, first, &[("enable_support".into(), Some("1".into()))])
        .unwrap();
    refused(&own, "{}", "of their own");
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
