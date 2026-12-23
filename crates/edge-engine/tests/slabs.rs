//! Plates that print from nozzles of two sizes, where the larger takes
//! several layers together as slabs (the reference's
//! `AdaptiveLayerMerge.cpp`): a Bambu Lab H2D with a 0.4 and a 0.8 mm nozzle.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, NewPart, Overrides, PartKind, Transform, Unwatched};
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
    refused(&apart, r#"{"enable_support": "1"}"#, "support");
    refused(&apart, r#"{"raft_layers": "2"}"#, "raft");
    refused(
        &apart,
        r#"{"initial_layer_print_height": "0.1"}"#,
        "first layer too thin",
    );
    refused(
        &apart,
        r#"{"sparse_infill_rotate_template": "0,30"}"#,
        "rotation template",
    );
    refused(&two_blocks(dir.path(), 2.2, false), "{}", "both nozzles");
    // Of one object only: it is laid out by itself, and what it is refused
    // for has to be seen all the same.
    let mut own = two_blocks(dir.path(), 2.2, true);
    let first = own.objects()[0].id();
    own.set_object_settings(None, first, &[("enable_support".into(), Some("1".into()))])
        .unwrap();
    refused(&own, "{}", "support");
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

/// A skirt that goes on above the finer nozzle's part, and lines round the
/// parts of a plate printed object by object, are refused by name.
#[test]
fn skirts_the_finer_nozzle_cannot_lay_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path(), 3.0, true);
    let set = r#"{"skirt_loops": "1", "skirt_height": "12", "brim_type": "no_brim"}"#;
    assert!(sliced(&model, set).is_ok());
    // The finer nozzle's part is ten layers high.
    let said = sliced(&blocks(dir.path(), [140.0, 170.0], [3.0, 2.0], true), set).unwrap_err();
    assert!(
        said.contains("skirt_height") && said.contains("layer 11 "),
        "{said}"
    );
    let shield = r#"{"skirt_loops": "1", "draft_shield": "enabled", "brim_type": "no_brim"}"#;
    let said = sliced(
        &blocks(dir.path(), [140.0, 170.0], [3.0, 2.0], true),
        shield,
    )
    .unwrap_err();
    assert!(
        said.contains("draft_shield") && said.contains("layer 11 "),
        "{said}"
    );
    // A 0.6 mm nozzle held to 0.28 mm lays no slabs, which are refused
    // object by object before this is.
    let set = r#"{"nozzle_diameter": ["0.4", "0.6"], "max_layer_height": ["0.28", "0.28"],
        "print_sequence": "by object", "brim_type": "outer_only", "brim_width": "3"}"#;
    let model = blocks(dir.path(), [80.0, 220.0], [3.0, 3.0], true);
    let said = sliced(&model, set).unwrap_err();
    assert!(said.contains("a brim or skirt"), "{said}");
    assert!(said.contains("object by object"), "{said}");
}
