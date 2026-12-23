//! The prime tower of a print in one filament, which a smooth timelapse
//! has the nozzle wiped on after each photo (`timelapse_type` 1).

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// The G-code of a block 15 mm square and 10 mm tall in one filament, on a
/// printer with its presets as shipped but for `set`.
fn slice([vendor, machine, process, filament]: [&str; 4], set: &str) -> String {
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
        filaments: vec![preset(Kind::Filament, filament)],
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
