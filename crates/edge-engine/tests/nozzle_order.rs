//! The order of filaments within a layer on a printer of two extruders
//! whose filaments the grouping places (a Bambu Lab H2D): extruder by
//! extruder, each from the filament it last printed (Bambu Studio's
//! `reorder_filaments_for_minimum_flush_volume`, as the reference orders
//! the layers since aceRage/EdgeSlicer#1169).

use std::path::{Path, PathBuf};

use edge_config::mixed::Mixed;
use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Three blocks 12 × 12 mm in a row, 1 mm tall, in filaments 1 to 3 from
/// the left: parts of one object, so every layer prints all three.
fn three_blocks(dir: &Path) -> Model {
    let soup = (0..3).flat_map(|at| {
        let x = 150.0 + 20.0 * at as f32;
        cuboid([x, 150.0, 0.0], [x + 12.0, 162.0, 1.0])
    });
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("blocks.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let shape = model.objects()[0].shape().clone();
    let left = |at: usize| {
        let part = &shape.parts()[at];
        part.mesh
            .vertices
            .iter()
            .map(|vertex| part.transform.apply(vertex.map(f64::from))[0])
            .fold(f64::INFINITY, f64::min)
    };
    let mut by_place: Vec<usize> = (0..shape.parts().len()).collect();
    by_place.sort_by(|a, b| left(*a).total_cmp(&left(*b)));
    assert_eq!(by_place.len(), 3);
    for (filament, at) in by_place.into_iter().enumerate() {
        let part = shape.part_ids()[at];
        model
            .set_part_filament(None, object, &[part], Some(filament + 1))
            .unwrap();
    }
    model
}

fn h2d() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL H2D");
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![filament; 3],
    }
}

fn gcode(model: &Model, set: &str) -> String {
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &h2d(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// The filaments (from 0) each layer takes up, in turn, the tool in hand
/// at a layer's start not counted again.
fn layer_tools(model: &Model, set: &str) -> Vec<Vec<u32>> {
    let text = gcode(model, set);
    let mut layers: Vec<Vec<u32>> = Vec::new();
    for line in text.lines() {
        if line.starts_with("; CHANGE_LAYER") {
            layers.push(Vec::new());
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(layer) = layers.last_mut()
            && let Ok(tool) = rest.split_whitespace().next().unwrap_or("").parse::<u32>()
            && tool < 3
        {
            layer.push(tool);
        }
    }
    layers
}

#[test]
fn each_nozzle_is_ordered_from_the_filament_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let model = three_blocks(dir.path());
    // Filaments 1 and 2 on the left, 3 on the right. From 3 the chain over
    // the whole layer takes 3, 1, 2 (10 + 500 by this matrix), charging
    // 3 -> 1 though the right nozzle keeps 3, and flushes 2 -> 1 -> 2 on
    // the left (600 mm³); extruder by extruder the layer is 3, then 2, 1 on the
    // left (100 mm³), and the next layer goes on from 1 on the left.
    let set = r##"{
        "filament_colour": ["#FF0000", "#00FF00", "#0000FF"],
        "filament_map": ["1", "1", "2"],
        "filament_map_mode": "Manual",
        "flush_volumes_matrix": ["0", "500", "300", "100", "0", "300", "10", "1000", "0"],
        "flush_multiplier": ["1"]
    }"##;
    let layers = layer_tools(&model, set);
    assert_eq!(layers.len(), 5, "{layers:?}");
    // The tool in hand at a layer's start is not taken up again: the first
    // layer (1, 2, 3, filament 1 taken up before it) ends on 3, so the
    // second takes up 2, 1 and ends on the left; the third goes on from 1
    // on the left: 2, then 3. The chain would take 1, 2 on the second.
    assert_eq!(layers[1], [1, 0], "{layers:?}");
    assert_eq!(layers[2], [1, 2], "{layers:?}");
    // No layer turns back to an extruder it left.
    let extruder = |tool: u32| if tool == 2 { 1 } else { 0 };
    let mut in_hand = Some(0);
    for (index, layer) in layers.iter().enumerate() {
        let mut taken: Vec<u32> = in_hand.into_iter().collect();
        taken.extend(layer.iter().copied());
        let switches = (taken.windows(2))
            .filter(|pair| extruder(pair[0]) != extruder(pair[1]))
            .count();
        assert!(switches <= 1, "layer {index}: {layers:?}");
        in_hand = taken.last().copied();
    }
}

/// A mix laid as a thinner layer of each filament in every layer
/// (`enable_mixed_color_sublayer`) is laid so on two nozzles as on one, each
/// layer going on with the filament in hand (MixedSublayer.cpp knows no
/// difference; ours laid whole layers in turns here).
#[test]
fn a_mix_is_laid_in_thinner_layers_on_two_nozzles() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = three_blocks(dir.path());
    let mix = Mixed::parse("1,2,1,50", 3);
    model.set_mixed(None, mix.rows().to_vec()).unwrap();
    let object = model.objects()[0].id();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for part in parts {
        model
            .set_part_filament(None, object, &[part], Some(4))
            .unwrap();
    }
    let set = |thinner: &str| {
        format!(
            r##"{{
        "filament_colour": ["#FF0000", "#00FF00", "#0000FF"],
        "filament_map": ["1", "2", "2"],
        "filament_map_mode": "Manual",
        "dithering_local_z_whole_objects": "1",
        "enable_mixed_color_sublayer": "{thinner}"
    }}"##
        )
    };
    // One change in every layer over the first: the lower half in the filament
    // in hand, the upper one in the other. What is seen from above always ends
    // with the same one.
    let own: [&[u32]; 5] = [&[], &[1], &[0], &[1], &[0, 1]];
    assert_eq!(layer_tools(&model, &set("1")), own);
    // 0.1 mm each, where whole layers are 0.2 mm high.
    let heights = |thinner: &str| -> Vec<String> {
        (gcode(&model, &set(thinner)).lines())
            .filter_map(|line| line.strip_prefix("; LAYER_HEIGHT: "))
            .map(str::to_owned)
            .collect()
    };
    assert!(heights("1").iter().any(|own| own == "0.1"));
    assert!(heights("0").iter().all(|own| own != "0.1"));
}

/// The layers of a range keep the order set for them, extruder by extruder
/// or not; those of no range are ordered as ever.
#[test]
fn a_range_of_layers_keeps_the_order_set_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let model = three_blocks(dir.path());
    // Layers 2 and 3 in 3, 1, 2; layer 5 and up in 2, 3, 1.
    let set = r##"{
        "filament_colour": ["#FF0000", "#00FF00", "#0000FF"],
        "filament_map": ["1", "1", "2"],
        "filament_map_mode": "Manual",
        "other_layers_print_sequence": ["2", "3", "3", "1", "2", "5", "100", "2", "3", "1"],
        "other_layers_print_sequence_nums": "2"
    }"##;
    let layers = layer_tools(&model, set);
    assert_eq!(layers.len(), 5, "{layers:?}");
    let mut in_hand = 0;
    for (index, wanted) in [(1, [2, 0, 1]), (2, [2, 0, 1]), (4, [1, 2, 0])] {
        if let Some(last) = layers[..index].iter().flatten().last() {
            in_hand = *last;
        }
        // The tool in hand is not taken up again.
        let wanted = &wanted[usize::from(wanted[0] == in_hand)..];
        assert_eq!(layers[index], wanted, "layer {index}: {layers:?}");
    }
}

/// The fastest each filament's outer walls are laid at, in mm/s.
fn outer_walls(text: &str) -> [f64; 3] {
    let mut fastest = [0.0_f64; 3];
    let (mut tool, mut feed, mut outer) = (0, 0.0, false);
    for line in text.lines() {
        if let Some(role) = line.strip_prefix("; FEATURE: ") {
            outer = role == "Outer wall";
        } else if let Some(rest) = line.strip_prefix('T')
            && let Some(taken) = rest.split_whitespace().next().and_then(|n| n.parse().ok())
            && taken < 3
        {
            tool = taken;
        } else if line.starts_with("G1 ") {
            let word = |letter: char| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            feed = word('F').unwrap_or(feed);
            if outer && word('X').is_some() && word('E').is_some_and(|e| e > 0.0) {
                fastest[tool] = fastest[tool].max((feed / 60.0).round());
            }
        }
    }
    fastest
}

/// The H2D's process lists seven speeds, for each extruder's kinds of
/// nozzle, and nothing says which nozzles are fitted: every filament prints
/// at the first, whatever its number (PrintConfig.cpp `process_config_idx`).
#[test]
fn a_filament_does_not_read_the_speed_at_its_number() {
    let dir = tempfile::tempdir().unwrap();
    let model = three_blocks(dir.path());
    let set = |more: &str| {
        format!(
            r##"{{"filament_colour": ["#FF0000", "#00FF00", "#0000FF"],
                "slow_down_for_layer_cooling": ["0", "0", "0"], "enable_prime_tower": "0",
                "flush_volumes_matrix": ["0", "500", "300", "100", "0", "300", "10", "1000", "0"],
                "flush_multiplier": ["1"],
                "outer_wall_speed": ["100", "220", "210", "60", "190", "180", "170"]{more}}}"##
        )
    };
    assert_eq!(outer_walls(&gcode(&model, &set(""))), [100.0; 3]);
    // With values for each extruder, that of the one the grouping put it on.
    let text = gcode(&model, &set(r#", "process_extruder_values": "1""#));
    let map = text
        .lines()
        .find_map(|line| line.strip_prefix("; filament_map = "))
        .unwrap();
    let wanted: Vec<f64> = map
        .split(',')
        .map(|extruder| if extruder == "2" { 60.0 } else { 100.0 })
        .collect();
    assert!(wanted.contains(&60.0) && wanted.contains(&100.0), "{map}");
    assert_eq!(outer_walls(&text).to_vec(), wanted, "{map}");
}
