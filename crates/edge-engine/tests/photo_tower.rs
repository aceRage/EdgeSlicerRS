//! The prime tower of a print in one filament, which a smooth timelapse
//! has the nozzle wiped on after each photo (`timelapse_type` 1), and the
//! layers' one time is made up on (`consistent_layer_time_tower`).

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// The G-code of a block 15 mm square and 10 mm tall in one filament, on a
/// printer with its presets as shipped but for `set`.
fn slice(presets: [&str; 4], set: &str) -> String {
    slice_in(1, presets, set)
}

/// The same with that many of the filament to choose from.
fn slice_in(
    filaments: usize,
    [vendor, machine, process, filament]: [&str; 4],
    set: &str,
) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let block = Mesh::from_triangle_soup(cuboid([120.0, 120.0, 0.0], [135.0, 135.0, 10.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&block)).unwrap();
    let model = Model::open(&path).unwrap();
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, filament); filaments],
    };
    let overrides = Overrides {
        settings: Settings::from_json(&format!("{{{set}}}")).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

fn on_a_p2s(set: &str) -> String {
    let presets = [
        "BBL",
        "Bambu Lab P2S 0.4 nozzle",
        "0.20mm Standard @BBL P2S",
        "Bambu PLA Basic @BBL P2S",
    ];
    slice(presets, set)
}

/// What a layer lays on the tower, in mm of filament, the wipes over it
/// taken off, and the kinds of line it has in turn, the photo (`M971`)
/// among them.
struct Layer {
    tower: f64,
    order: Vec<String>,
}

fn layers(gcode: &str) -> Vec<Layer> {
    let mut layers: Vec<Layer> = Vec::new();
    for line in gcode.lines().map(str::trim) {
        if line == "; CHANGE_LAYER" || line == ";LAYER_CHANGE" {
            layers.push(Layer {
                tower: 0.0,
                order: Vec::new(),
            });
            continue;
        }
        let Some(layer) = layers.last_mut() else {
            continue;
        };
        let feature = (line.strip_prefix("; FEATURE: ")).or_else(|| line.strip_prefix(";TYPE:"));
        if let Some(name) = feature.or_else(|| line.starts_with("M971 ").then_some("photo")) {
            layer.order.push(name.to_owned());
            layer.order.dedup();
        }
        let moves = line.starts_with("G1 X") || line.starts_with("G2 ") || line.starts_with("G3 ");
        if moves
            && layer.order.iter().rfind(|name| *name != "photo") == Some(&"Prime tower".to_owned())
            && let Some(e) = line.split(" E").nth(1)
        {
            let e: f64 = e.split(' ').next().unwrap().parse().unwrap();
            layer.tower += e.max(0.0);
        }
    }
    layers
}

/// On a layer that changes filament too (GCode.cpp
/// `WipeTowerIntegration::tool_change`, `m_is_first_print`): what oozed at
/// the photo is wiped off on the tower, not on the part.
#[test]
fn a_smooth_timelapse_in_two_filaments_comes_to_the_tower_before_the_part() {
    let presets = [
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    ];
    let set = r#""timelapse_type": "1", "enable_prime_tower": "1", "sparse_infill_filament": "2""#;
    let layers = layers(&slice_in(2, presets, set));
    assert_eq!(layers.len(), 50);
    let mut changed = 0;
    for layer in &layers[1..] {
        assert_eq!(
            layer.order[..2],
            ["photo", "Prime tower"],
            "{:?}",
            layer.order
        );
        let visits = layer.order.iter().filter(|name| *name == "Prime tower");
        changed += usize::from(visits.count() > 1);
    }
    assert!(changed > 30, "{changed}");
}

#[test]
fn a_smooth_timelapse_in_one_filament_has_its_tower() {
    let gcode = on_a_p2s(r#""timelapse_type": "1", "enable_prime_tower": "1""#);
    let layers = layers(&gcode);
    assert_eq!(layers.len(), 50);
    // The reference's own plate as tall as this lays 116.29 mm on its
    // tower, 8.441 mm on the second layer.
    let laid: f64 = layers.iter().map(|layer| layer.tower).sum();
    assert!((laid - 116.29).abs() < 0.05, "{laid}");
    assert!((layers[1].tower - 8.441).abs() < 0.005);
    // The photo first, the tower next, and only then the part.
    for layer in &layers[1..] {
        assert_eq!(layer.order[..2], ["photo", "Prime tower"]);
        assert!(
            !layer.order[2..].iter().any(|name| name == "Prime tower"),
            "{:?}",
            layer.order
        );
    }
}

/// A layer slowed for its time takes that time with the way to the photo at
/// its start and back, each once: on two nozzles the photo is taken ahead of
/// the layer's lines, and the way there was timed from where it ends.
#[test]
fn the_way_to_a_photo_is_timed_from_where_the_layer_before_ended() {
    let presets = [
        "BBL",
        "Bambu Lab H2D 0.4 nozzle",
        "0.20mm Standard @BBL H2D",
        "Bambu PLA Basic @BBL H2D",
    ];
    let set = r#""timelapse_type": "1", "enable_prime_tower": "1",
        "time_lapse_gcode": "G90\nG1 Y300 F12000\n", "layer_change_gcode": "",
        "slow_down_layer_time": ["12"], "slow_down_min_speed": ["10"]"#;
    let gcode = slice(presets, set);
    let limits = edge_time::Limits::from_gcode(&gcode).unwrap();
    let times = edge_time::estimate(&gcode, &limits, edge_time::Model::Reference).by_line;
    let mut layers: Vec<f64> = Vec::new();
    for (line, seconds) in gcode.lines().zip(times) {
        if line == "; CHANGE_LAYER" {
            layers.push(0.0);
        }
        if let Some(layer) = layers.last_mut() {
            *layer += seconds;
        }
    }
    assert_eq!(layers.len(), 50);
    // Neither on the bed nor the last, which the end G-code follows.
    for (at, seconds) in layers.iter().enumerate().take(49).skip(1) {
        assert!((seconds - 12.0).abs() < 0.2, "{seconds} s on layer {at}");
    }
}

#[test]
fn without_a_smooth_timelapse_one_filament_has_no_tower() {
    for set in [
        r#""timelapse_type": "0", "enable_prime_tower": "1""#,
        r#""timelapse_type": "1", "enable_prime_tower": "0""#,
    ] {
        assert!(
            layers(&on_a_p2s(set))
                .iter()
                .all(|layer| layer.tower == 0.0)
        );
    }
}

#[test]
fn a_toolchangers_bambu_tower_stands_for_the_photos_too() {
    // What is not done yet of Bambu's tower on four nozzles is how they
    // are changed, and there is no change here.
    let presets = [
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    ];
    let gcode = slice(
        presets,
        r#""timelapse_type": "1", "enable_prime_tower": "1", "wipe_tower_type": "type1""#,
    );
    assert!(layers(&gcode).iter().all(|layer| layer.tower > 1.0));
}

/// The speeds, in mm/min, at which lines are laid between a line `from` and
/// one of `to`, layer by layer.
fn speeds_between(gcode: &str, from: &str, to: &[&str]) -> Vec<Vec<f64>> {
    let mut layers: Vec<Vec<f64>> = Vec::new();
    let (mut inside, mut speed) = (false, 0.0);
    for line in gcode.lines().map(str::trim) {
        if line == "; CHANGE_LAYER" || line == ";LAYER_CHANGE" {
            layers.push(Vec::new());
        }
        inside |= line == from;
        inside &= !to.contains(&line);
        if !line.starts_with('G') {
            continue;
        }
        if let Some(own) = line.split(" F").nth(1) {
            speed = own.split(' ').next().unwrap().parse().unwrap();
        }
        if inside && line.contains(" E") && line.contains(" X") {
            let layer = layers.last_mut().unwrap();
            if layer.last() != Some(&speed) {
                layer.push(speed);
            }
        }
    }
    layers
}

/// What each layer's line says for `key`.
fn said(gcode: &str, key: &str) -> Vec<f64> {
    gcode
        .lines()
        .filter(|line| line.starts_with("; CONSISTENT_LAYER_TIME t_raw"))
        .filter_map(|line| {
            let word = line.split(' ').find_map(|word| word.strip_prefix(key));
            word?.strip_prefix('=')?.parse().ok()
        })
        .collect()
}

#[test]
fn the_time_a_layer_lacks_is_made_up_on_the_tower() {
    let gcode = on_a_p2s(
        r#""consistent_layer_time": "1", "consistent_layer_time_target": "25",
           "enable_prime_tower": "1", "timelapse_type": "0""#,
    );
    let laid = layers(&gcode);
    assert_eq!(laid.len(), 50);
    // The reference's plate as tall as this: 142.02 mm on the tower, 11.832
    // on the first layer, which is as usual, and 2.657 on those with loops.
    let all: f64 = laid.iter().map(|layer| layer.tower).sum();
    assert!((all - 142.02).abs() < 0.07, "{all}");
    assert!((laid[0].tower - 11.832).abs() < 0.005);
    assert!((laid[20].tower - 2.657).abs() < 0.005);
    // The tower ends each layer but the first and the last.
    for (index, layer) in laid.iter().enumerate() {
        let first = layer.order.iter().position(|name| name == "Prime tower");
        let ends = index > 0 && index < 49;
        let there = if ends { layer.order.len() - 1 } else { 0 };
        assert_eq!(first, Some(there), "{index}: {:?}", layer.order);
    }
    // Its last loop takes what the outer walls do: 200 mm/s of 0.42 mm lines
    // is 165 mm/s of its 0.5 mm ones.
    let ends = ["; WIPE_TOWER_END"];
    let last = speeds_between(&gcode, ";CLT_CONDITIONING_LOOP", &ends);
    assert!(last[0].is_empty());
    assert!(
        last[1..].iter().all(|speeds| *speeds == [9900.0]),
        "{last:?}"
    );
    // The others are slowed to 10 mm/s before anything is waited for.
    let slowed = speeds_between(&gcode, ";CLT_PACE_START", &[";CLT_PACE_END"]);
    let (paces, waits) = (said(&gcode, "pace"), said(&gcode, "wait"));
    assert_eq!((paces.len(), waits.len()), (49, 49));
    for (index, (pace, wait)) in paces.iter().zip(&waits).enumerate() {
        let written = &slowed[index + 1];
        assert_eq!(written.len(), 1, "{written:?}");
        assert!((written[0] - 60.0 * pace).abs() < 4.0, "{written:?} {pace}");
        assert!(*wait == 0.0 || *pace == 10.0, "{pace} {wait}");
    }
    assert!(waits.iter().any(|wait| *wait > 1.0), "{waits:?}");
    for time in &said(&gcode, "t_out")[..48] {
        assert!((time - 25.0).abs() <= 2.0, "{time}");
    }
    // What marks it out while the layer is laid does not stay.
    assert!(!gcode.contains("_ONLY_"));
}

#[test]
fn the_wait_over_a_toolchangers_tower_goes_to_and_fro() {
    let presets = [
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    ];
    let even = r#""consistent_layer_time": "1", "consistent_layer_time_target": "60",
        "enable_prime_tower": "1", "wipe_tower_type": "type2""#;
    let gcode = slice(presets, even);
    // The last layer goes on with it from the one before, its kind not said
    // again.
    let laid = layers(&gcode);
    assert!(laid[..laid.len() - 1].iter().all(|layer| layer.tower > 1.0));
    let over = "s (travel over the prime tower)";
    let waits: Vec<&str> = (gcode.lines())
        .filter(|line| line.ends_with(over))
        .collect();
    assert!(waits.len() > 40, "{}", waits.len());
    // No standing, and no slower than the loops may go.
    assert!(!gcode.lines().any(|line| line.starts_with("G4 ")));
    let from = gcode.find(over).unwrap();
    let ways: Vec<f64> = (gcode[from..].lines().skip(1))
        .map_while(|line| line.strip_prefix("G1 X")?.split(" F").nth(1)?.parse().ok())
        .collect();
    assert!(
        ways.len() >= 2 && ways[..2].iter().all(|speed| *speed <= 600.0),
        "{ways:?}"
    );
    // With the layers without a change left out there is no such tower.
    let without = slice(
        presets,
        &format!(r#"{even}, "wipe_tower_no_sparse_layers": "1""#),
    );
    assert!(layers(&without).iter().all(|layer| layer.tower == 0.0));
}

/// Short layers get more sparse infill where the profile allows it, one line
/// more from a layer to the next at most, and the file says how much of what.
#[test]
fn what_a_layer_lacks_goes_into_its_infill_first() {
    let base = r#""consistent_layer_time": "1", "consistent_layer_time_target": "25",
        "enable_prime_tower": "0", "sparse_infill_pattern": "crosshatch",
        "sparse_infill_density": "15%""#;
    let given = |more: &str| -> (String, Vec<usize>) {
        let gcode = on_a_p2s(&format!("{base}{more}"));
        let lines = (gcode.lines())
            .filter_map(|line| line.strip_prefix("; CLT_INFILL lines="))
            .map(|rest| rest.split(' ').next().unwrap().parse().unwrap())
            .collect();
        (gcode, lines)
    };
    let (plain, none) = given("");
    assert_eq!(none, Vec::<usize>::new());
    let (more, lines) = given(r#", "consistent_layer_time_infill_lines_max": "3""#);
    // Not on the first layer. 0 is for the layer's own.
    assert_eq!(lines.len(), 49);
    assert!(lines.contains(&3), "{lines:?}");
    let steps = |pair: &[usize]| pair[0].max(1).abs_diff(pair[1].max(1));
    assert!(lines.windows(2).all(|pair| steps(pair) <= 1), "{lines:?}");
    // What of the filament the sparse infill takes, and the walls the same.
    let laid = |gcode: &str, kind: &str| -> f64 {
        let mut on = false;
        let mut sum = 0.0;
        for line in gcode.lines() {
            if let Some(name) = line.strip_prefix("; FEATURE: ") {
                on = name == kind;
            } else if on
                && line.starts_with("G1 X")
                && let Some(fed) = line.split(" E").nth(1)
            {
                let fed = fed.split(' ').next().unwrap();
                sum += fed.parse::<f64>().unwrap().max(0.0);
            }
        }
        sum
    };
    let sparse = laid(&more, "Sparse infill") / laid(&plain, "Sparse infill");
    assert!((2.0..3.05).contains(&sparse), "{sparse}");
    let walls = laid(&more, "Outer wall") - laid(&plain, "Outer wall");
    assert!(walls.abs() < 0.1, "{walls}");
}
