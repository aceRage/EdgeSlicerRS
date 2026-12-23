//! Cooling on plates that print from nozzles of two sizes, where the larger
//! lays several layers as one: a layer between two slabs has the finer
//! nozzle's lines alone to fill its time, one with a slab on it both
//! nozzles'. The speeds and fans are the reference's for the same plate.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks 20 × 20 × 2.6 mm on an H2D without a prime tower, in 0.2 mm
/// layers: the left one from the 0.8 mm nozzle (filament 1, `T0`), the
/// right one from the 0.4 (filament 2, `T1`).
fn sliced(set: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(
        [140.0_f32, 170.0]
            .into_iter()
            .flat_map(|x| cuboid([x, 150.0, 0.0], [x + 20.0, 170.0, 2.6])),
    );
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|object| object.id()).collect();
    for (at, id) in ids.into_iter().enumerate() {
        model.set_filament(None, id, at + 1).unwrap();
    }
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL H2D");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![filament; 2],
    };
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
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// For each layer and tool, the speed of its outer walls in mm/s and the
/// part fan's `S` under them.
fn outer_walls(text: &str) -> Vec<[Option<(f64, f64)>; 2]> {
    let mut out: Vec<[Option<(f64, f64)>; 2]> = Vec::new();
    let (mut tool, mut speed, mut fan, mut feature) = (1, 0.0, 0.0, "");
    for line in text.lines() {
        let word = |letter: char| {
            (line.split(';').next().unwrap().split_whitespace())
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        if line.starts_with("; CHANGE_LAYER") {
            out.push([None; 2]);
        } else if let Some(rest) = line.strip_prefix("; FEATURE: ") {
            feature = rest;
        } else if line.starts_with("T0 ") || line.starts_with("T1 ") {
            tool = usize::from(line.starts_with("T1"));
        } else if line.starts_with("M106 ") && word('P').is_none() {
            fan = word('S').unwrap();
        } else if line.starts_with("G1 ") {
            speed = word('F').map_or(speed, |feed| feed / 60.0);
            if feature == "Outer wall"
                && word('E').is_some_and(|fed| fed > 0.0)
                && word('X').or(word('Y')).is_some()
                && let Some(layer) = out.last_mut()
            {
                layer[tool] = Some((speed, fan));
            }
        }
    }
    out
}

#[test]
fn layers_between_slabs_are_slowed_by_the_finer_nozzles_lines_alone() {
    let text = sliced(
        r#"{
            "slow_down_layer_time": ["20", "20"], "slow_down_min_speed": ["10", "10"],
            "fan_cooling_layer_time": ["60", "60"], "fan_min_speed": ["20", "20"],
            "fan_max_speed": ["80", "80"], "close_fan_the_first_x_layers": ["3", "1"],
            "full_fan_speed_layer": ["0", "0"]
        }"#,
    );
    let walls = outer_walls(&text);
    assert_eq!(walls.len(), 13);
    let near = |found: Option<(f64, f64)>, speed: f64, within: f64| {
        let (found, _) = found.unwrap();
        assert!(
            (found - speed).abs() < within,
            "{found}, not {speed}: {walls:?}"
        );
    };
    // Layers 0.8 and 1.2 mm up lie between slabs: 20 s from one block.
    for layer in [3, 5] {
        assert_eq!(walls[layer][0], None);
        near(walls[layer][1], 15.2, 0.3);
    }
    // On those at 1.0 and 1.4 both nozzles' lines share it, slowed to one
    // speed; the reference comes to 32.5 and 31.0 with a filament each.
    for layer in [4, 6] {
        near(walls[layer][0], 31.7, 1.0);
        near(walls[layer][1], 31.7, 1.0);
        assert_eq!(walls[layer][0].unwrap().0, walls[layer][1].unwrap().0);
    }
    // The first layers without a fan are counted in the plate's layers, not
    // in slabs: filament 1's three end with its first slab, at 0.6 mm.
    assert_eq!(walls[2][0].unwrap().1, 0.0);
    assert!(walls[4][0].unwrap().1 > 190.0);
    assert!(walls[1][1].unwrap().1 > 190.0);
}
