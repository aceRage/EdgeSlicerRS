//! A prime tower turned about its corner (`wipe_tower_rotation_angle`), one
//! with a cone round it (`wipe_tower_wall_type`), and one laid in a filament
//! of its own (`wipe_tower_filament`), in the G-code of a printer with a
//! nozzle for each filament: where the tower stands, that the skirt goes
//! round it there, and that it is kept on the bed as it stands.

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// Three blocks one on the other: 2.4 mm in filament 1, 0.4 mm in filament
/// 2 and 1.2 mm in filament 3.
fn stack(dir: &Path) -> Model {
    let soup = cuboid([110.0, 120.0, 0.0], [125.0, 135.0, 2.4])
        .into_iter()
        .chain(cuboid([110.0, 120.0, 2.4], [125.0, 135.0, 2.8]))
        .chain(cuboid([110.0, 120.0, 2.8], [125.0, 135.0, 4.0]));
    let mesh = Mesh::from_triangle_soup(soup);
    let path = dir.join("stack.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (part, filament) in parts.into_iter().zip(1..).skip(1) {
        model
            .set_part_filament(None, object, &[part], Some(filament))
            .unwrap();
    }
    model
}

/// The G-code on the Snapmaker U1, and the notes.
fn slice(set: &str) -> (String, Vec<String>) {
    let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 3],
    };
    let dir = tempfile::tempdir().unwrap();
    let model = stack(dir.path());
    let set = format!(
        r#"{{"enable_prime_tower": "1", "prime_tower_width": "30",
            "prime_tower_brim_width": "0", "skirt_loops": "1", "skirt_distance": "2",
            "brim_type": "no_brim"{set}}}"#
    );
    let overrides = Overrides {
        settings: Settings::from_json(&set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let notes = sliced.notes().cloned().collect();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// The box round what is laid as `feature`, layer by layer from the bed:
/// min x, min y, max x, max y.
fn boxes(text: &str, feature: &str) -> Vec<[f64; 4]> {
    let none = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut layers = Vec::new();
    let (mut on, mut at) = (false, [0.0, 0.0]);
    for line in text.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layers.push(none);
        } else if let Some(kind) = line.strip_prefix(";TYPE:") {
            on = kind == feature;
        } else if line.starts_with("G1 ") {
            let from = at;
            let mut laid = false;
            for word in line.split(' ').skip(1) {
                let Some(value) = word.get(1..).and_then(|v| v.parse::<f64>().ok()) else {
                    continue;
                };
                match word.as_bytes()[0] {
                    b'X' => at[0] = value,
                    b'Y' => at[1] = value,
                    b'E' => laid = value > 0.0,
                    _ => {}
                }
            }
            if let (true, true, true, Some(all)) = (on, laid, from != at, layers.last_mut()) {
                for [x, y] in [from, at] {
                    *all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
                }
            }
        }
    }
    layers
}

fn near(a: [f64; 4], b: [f64; 4]) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01),
        "{a:?} {b:?}"
    );
}

const PLACE: &str = r#", "wipe_tower_wall_type": "rectangle",
    "wipe_tower_x": ["200"], "wipe_tower_y": ["100"]"#;

#[test]
fn a_turned_tower_stands_turned_and_the_skirt_goes_round_it() {
    let (square, _) = slice(PLACE);
    let (turned, notes) = slice(&format!(r#"{PLACE}, "wipe_tower_rotation_angle": "90""#));
    assert!(!notes.iter().any(|note| note.contains("wipe_tower")));
    let [left, front, right, back] = boxes(&square, "Prime tower")[1];
    let tower = boxes(&turned, "Prime tower")[1];
    // A quarter turn counter-clockwise about (200, 100).
    near(
        tower,
        [300.0 - back, left - 100.0, 300.0 - front, right - 100.0],
    );
    let skirt = boxes(&turned, "Skirt")[0];
    assert!(
        skirt[0] < tower[0] - 1.0 && skirt[3] > tower[3] + 1.0,
        "{skirt:?} {tower:?}"
    );
}

#[test]
fn a_turned_tower_is_kept_on_the_bed_as_it_stands() {
    // Square to the bed there is room for it at 8 mm; turned it would hang
    // over the left edge.
    let place = r#", "wipe_tower_wall_type": "rectangle",
        "wipe_tower_x": ["8"], "wipe_tower_y": ["60"]"#;
    let moved = |notes: &[String]| notes.iter().any(|note| note.contains("no longer fits"));
    let (_, notes) = slice(place);
    assert!(!moved(&notes));
    let (text, notes) = slice(&format!(r#"{place}, "wipe_tower_rotation_angle": "90""#));
    assert!(moved(&notes), "{notes:?}");
    assert!(boxes(&text, "Prime tower")[0][0] > 0.5);
}

#[test]
fn a_cone_is_widest_on_the_bed() {
    let (text, notes) = slice(
        r#", "wipe_tower_wall_type": "cone", "wipe_tower_cone_angle": "90",
            "prime_tower_width": "15", "prime_volume": "5",
            "wipe_tower_x": ["200"], "wipe_tower_y": ["100"]"#,
    );
    assert!(!notes.iter().any(|note| note.contains("wipe_tower")));
    let layers = boxes(&text, "Prime tower");
    let deep = |[_, front, _, back]: [f64; 4]| back - front;
    let top = layers.iter().rposition(|all| all[0] < all[2]).unwrap();
    assert!(
        deep(layers[1]) > deep(layers[top]) + 1.0,
        "{:?} {:?}",
        layers[1],
        layers[top]
    );
}

#[test]
fn the_tower_s_own_filament_prints_on_each_of_its_layers() {
    // The filaments in the order each layer takes them up.
    let changes = |text: &str| -> Vec<Vec<String>> {
        let mut layers = vec![Vec::new()];
        for line in text.lines() {
            if line.starts_with(";LAYER_CHANGE") {
                layers.push(Vec::new());
            } else if let Some(tool) = line.strip_prefix('T')
                && tool.len() == 1
            {
                layers.last_mut().unwrap().push(tool.to_owned());
            }
        }
        layers
    };
    let (own, _) = slice("");
    let (set, notes) = slice(r#", "wipe_tower_filament": "2""#);
    assert!(
        !notes
            .iter()
            .any(|note| note.contains("wipe_tower_filament"))
    );
    // Without it the filament changes twice, with it on every layer up to
    // the first of the third block.
    let count = |text: &str| changes(text)[2..].iter().flatten().count();
    assert_eq!(count(&own), 2);
    let layers = changes(&set);
    for layer in &layers[2..=12] {
        assert!(!layer.is_empty(), "{layers:?}");
    }
    assert!(layers[16..].iter().all(Vec::is_empty), "{layers:?}");
}

/// The tower's wall goes at the walls' speed and what is inside it at the
/// fill's (WipeTower2.cpp `finish_layer`: `m_perimeter_speed`,
/// `m_infill_speed`), each held to `wipe_tower_max_purge_speed`.
#[test]
fn the_towers_wall_goes_as_fast_as_walls_do() {
    let speeds = |walls: &str, fill: &str| {
        let set = format!(
            r#"{PLACE}, "slow_down_for_layer_cooling": ["0"],
                "inner_wall_speed": "{walls}", "sparse_infill_speed": "{fill}""#
        );
        let (text, _) = slice(&set);
        let [left, ..] = boxes(&text, "Prime tower")[5];
        let (mut layer, mut on, mut feed) = (0, false, 0.0);
        let mut at = 0.0;
        let (mut wall, mut inside) = (Vec::new(), Vec::new());
        for line in text.lines() {
            if line.starts_with(";LAYER_CHANGE") {
                layer += 1;
            } else if let Some(kind) = line.strip_prefix(";TYPE:") {
                on = kind == "Prime tower";
            } else if line.starts_with("G1 ") {
                let from = at;
                let word = |of: char| {
                    (line.split(' ')).find_map(|word| word.strip_prefix(of)?.parse::<f64>().ok())
                };
                (feed, at) = (word('F').unwrap_or(feed), word('X').unwrap_or(at));
                if on && layer == 6 && word('X').is_some() && word('E').is_some_and(|e| e > 0.0) {
                    let edge = [from, at].iter().all(|x| (x - left).abs() < 0.01);
                    (if edge { &mut wall } else { &mut inside }).push(feed);
                }
            }
        }
        (wall, inside)
    };
    let (wall, inside) = speeds("40", "70");
    assert!(
        !wall.is_empty() && wall.iter().all(|f| *f == 2400.0),
        "{wall:?}"
    );
    assert!(inside.contains(&4200.0), "{inside:?}");
    let (wall, inside) = speeds("70", "40");
    assert!(
        !wall.is_empty() && wall.iter().all(|f| *f == 4200.0),
        "{wall:?}"
    );
    assert!(inside.contains(&2400.0), "{inside:?}");
}
