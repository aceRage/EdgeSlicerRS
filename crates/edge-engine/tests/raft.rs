//! A raft under an object, sliced and written: the object stands on it at
//! the reference's heights, prints there as it does on the bed, and
//! another object on the plate stays on the bed beside it.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Two cubes 12 mm wide and 4 mm tall, 60 mm apart, as two objects.
fn two_cubes(dir: &Path) -> Model {
    two_blocks(dir, 12.0)
}

/// The same with the second `long` mm in y.
fn two_blocks(dir: &Path, long: f32) -> Model {
    let soup = [(100.0, 12.0), (160.0, long)]
        .into_iter()
        .flat_map(|(x, long)| cuboid([x, 130.0, 0.0], [x + 12.0, 130.0 + long, 4.0]));
    let path = dir.join("cubes.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(Some(&U1), object).unwrap();
    assert_eq!(model.objects().len(), 2);
    model
}

/// Sliced for a Snapmaker U1 with PLA, its presets as shipped but for
/// `set`.
fn slice(model: &Model, set: &str) -> String {
    slice_in(model, 1, set)
}

/// The same with that PLA loaded `count` times.
fn slice_in(model: &Model, count: usize, set: &str) -> String {
    let names = [
        "Snapmaker",
        "Snapmaker U1 (0.4 nozzle)",
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        "Generic PLA @U1 0.4 nozzle",
    ];
    slice_on(names, model, count, set)
}

/// The same with the presets named: the vendor, and its machine, process
/// and filament.
fn slice_on(names: [&str; 4], model: &Model, count: usize, set: &str) -> String {
    let [vendor, machine, process, filament] = names;
    let vendor = Vendor::open(&reference("resources/profiles"), vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![preset(Kind::Filament, filament); count],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// A line laid down: the layer's top, its feature, its end and speed in
/// mm/s.
struct Laid {
    top: f64,
    feature: String,
    x: f64,
    speed: f64,
}

fn laid(gcode: &str) -> Vec<Laid> {
    let (mut top, mut feature, mut speed, mut x) = (0.0, String::new(), 0.0, 0.0);
    let mut out = Vec::new();
    for line in gcode.lines() {
        if let Some(value) = line.strip_prefix(";Z:") {
            top = value.parse().unwrap();
        } else if let Some(name) = line.strip_prefix(";TYPE:") {
            feature = name.to_owned();
        } else if line.starts_with("G1 ") {
            let code = line.split(';').next().unwrap_or("");
            let word = |letter: char| {
                code.split_whitespace()
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            speed = word('F').map_or(speed, |f| f / 60.0);
            let to = word('X');
            x = to.unwrap_or(x);
            if top > 0.0
                && word('E').is_some_and(|e| e > 0.0)
                && (to.is_some() || word('Y').is_some())
            {
                out.push(Laid {
                    top,
                    feature: feature.clone(),
                    x,
                    speed,
                });
            }
        }
    }
    out
}

/// The tops of the layers lines were laid on, bottom to top.
fn tops<'a>(lines: impl Iterator<Item = &'a Laid>) -> Vec<f64> {
    let mut tops: Vec<f64> = lines.map(|line| line.top).collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup();
    tops
}

/// The heights the reference's G-code has for these settings: the first
/// layer 0.25 mm, two of 0.3 over it, the object's first one ending at
/// 1.25 after a gap as thick as a layer, and every one of its layers 0.2,
/// the first as well.
#[test]
fn an_object_on_a_raft_prints_as_on_the_bed_and_the_one_beside_it_stays_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_cubes(dir.path());
    let plain = laid(&slice(&model, "{}"));
    // The object at the larger x.
    let on_raft = (model.objects().iter())
        .find(|object| {
            let copy = object.copies()[0].id();
            model.in_scene(Some(&U1), copy).unwrap().1.unwrap()[0][0] > 140.0
        })
        .unwrap()
        .id();
    model
        .set_object_settings(
            Some(&U1),
            on_raft,
            &[("raft_layers".into(), Some("3".into()))],
        )
        .unwrap();
    let gcode = slice(&model, "{}");
    let found = laid(&gcode);
    let (raised, other): (Vec<&Laid>, Vec<&Laid>) = found.iter().partition(|line| line.x > 136.0);
    let raft = |line: &&&Laid| line.feature.starts_with("Support");

    // The cube on the bed has the layers it has with no raft beside it.
    assert!(!other.iter().any(|line| raft(&line)));
    let bed = tops(other.iter().copied());
    assert_eq!(bed, tops(plain.iter().filter(|line| line.x < 136.0)));
    assert_eq!(bed[..3], [0.25, 0.45, 0.65]);

    // The other's raft, then the gap, then the cube.
    assert_eq!(
        tops(raised.iter().filter(raft).copied()),
        [0.25, 0.55, 0.85]
    );
    let own = tops(raised.iter().filter(|line| !raft(line)).copied());
    assert_eq!(own[..3], [1.25, 1.45, 1.65]);
    // 4 mm in layers of 0.2 from 1.05 up: the first is no thicker.
    assert_eq!((own.len(), *own.last().unwrap()), (20, 5.05));

    // Its first layer goes at the first layer's speeds; the next does not.
    let speed = |top: f64| {
        (raised.iter())
            .filter(|line| line.top == top && line.feature == "Outer wall")
            .map(|line| line.speed)
            .fold(0.0, f64::max)
    };
    assert!((speed(1.25) - 50.0).abs() < 0.5, "{}", speed(1.25));
    assert!(speed(1.45) > 60.0, "{}", speed(1.45));
}

/// The first layer over a raft rests on the raft, however empty the layer
/// beneath is in the object's own list (GCode.cpp `_extrude`,
/// `object_layer_over_raft`): on a Centauri Carbon, which slows down for
/// edges that may have curled up, a tube's was laid at 10 mm/s all of it,
/// 31.9 s in place of the 9.8 s of the C++. So it is where the object has
/// layer heights of its own, which had it down as a wall over air.
#[test]
fn the_first_layer_over_a_raft_hangs_over_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let elegoo = [
        "Elegoo",
        "Elegoo Centauri Carbon 0.4 nozzle",
        "0.20mm Standard @Elegoo CC 0.4 nozzle",
        "Elegoo PLA @ECC",
    ];
    let set = r#"{"raft_layers": "1"}"#;
    let first = |model: &Model| -> Vec<Laid> {
        let lines = laid(&slice_on(elegoo, model, 1, set));
        let own = |line: &Laid| !line.feature.starts_with("Support");
        let top = tops(lines.iter().filter(|line| own(line)))[0];
        (lines.into_iter())
            .filter(|line| own(line) && line.top == top)
            .collect()
    };
    let mut model = two_cubes(dir.path());
    let slowest = |lines: &[Laid]| -> f64 {
        assert!(lines.iter().any(|line| line.feature == "Outer wall"));
        assert!(lines.iter().all(|line| line.feature != "Overhang wall"));
        (lines.iter())
            .filter(|line| line.feature.ends_with("wall"))
            .map(|line| line.speed)
            .fold(f64::INFINITY, f64::min)
    };
    let even = slowest(&first(&model));
    assert!(even > 20.0, "{even}");
    let ids: Vec<_> = model.objects().iter().map(|object| object.id()).collect();
    for object in ids {
        let profile = vec![0.0, 0.2, 2.0, 0.24, 4.0, 0.16];
        (model.set_layer_height_profile(Some(&U1), object, Some(profile))).unwrap();
    }
    let own = slowest(&first(&model));
    assert!(own > 20.0, "{own}");
}

/// The reference draws no brim round an object on a raft (Print.hpp
/// `has_brim`), and does round the one beside it.
#[test]
fn an_object_on_a_raft_has_no_brim() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_cubes(dir.path());
    let brimmed = r#"{"brim_type": "outer_only", "brim_width": "5"}"#;
    let brims = |model: &Model| -> Vec<bool> {
        let lines = laid(&slice(model, brimmed));
        [true, false]
            .map(|low| (lines.iter()).any(|line| line.feature == "Brim" && (line.x < 136.0) == low))
            .to_vec()
    };
    assert_eq!(brims(&model), [true, true]);
    let ids: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
    model
        .set_object_settings(
            Some(&U1),
            ids[0],
            &[("raft_layers".into(), Some("2".into()))],
        )
        .unwrap();
    assert_eq!(
        brims(&model).iter().filter(|has| **has).count(),
        1,
        "one object of two keeps its brim"
    );
    // On the raft itself, both have none.
    model
        .set_object_settings(
            Some(&U1),
            ids[1],
            &[("raft_layers".into(), Some("2".into()))],
        )
        .unwrap();
    assert_eq!(brims(&model), [false, false]);
}

/// The heights at which a prime tower is laid, which is not the layer's top
/// where two layers share one of the tower's.
fn tower_heights(gcode: &str) -> Vec<f64> {
    let (mut z, mut on, mut found) = (0.0, false, Vec::new());
    for line in gcode.lines() {
        let feature = (line.strip_prefix(";TYPE:")).or(line.strip_prefix("; FEATURE: "));
        on = feature.map_or(on, |kind| kind == "Prime tower");
        if !line.starts_with("G1 ") {
            continue;
        }
        let code = line.split(';').next().unwrap();
        let word = |letter: char| {
            code.split_whitespace()
                .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
        };
        z = word('Z').unwrap_or(z);
        if on && word('X').is_some() && word('E').is_some_and(|e| e > 0.0) {
            found.push(z);
        }
    }
    found.sort_by(f64::total_cmp);
    found.dedup();
    found
}

/// The prime tower stands on the bed, on every layer of the raft, whatever
/// the layers over it: also where they are thinner than the nozzle's least,
/// 0.08 mm, and share the tower's layers by twos. The heights are those of
/// the reference's G-code for these settings.
#[test]
fn the_prime_tower_is_on_the_layers_of_a_raft() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_cubes(dir.path());
    let other = model.objects()[1].id();
    model.set_filament(Some(&U1), other, 2).unwrap();
    let set = |height: &str| {
        format!(
            r#"{{"raft_layers": "3", "enable_prime_tower": "1", "layer_height": "{height}",
                 "raft_contact_distance": "0.1", "independent_support_layer_height": "0"}}"#
        )
    };
    let tower = |height: &str| tower_heights(&slice_in(&model, 2, &set(height)));
    // The gap of 0.2, a whole layer, and a layer of 0.2 are more than the
    // nozzle lays at once, so the tower has a layer in the gap.
    assert_eq!(tower("0.2")[..6], [0.25, 0.55, 0.85, 1.05, 1.25, 1.45]);
    // The gap, of two layers of 0.06, and a layer of 0.06 are not.
    assert_eq!(tower("0.06")[..6], [0.25, 0.55, 0.85, 1.03, 1.15, 1.27]);
    // So it is with support layers asked to keep heights of their own,
    // which they do not beside a tower (PrintConfig.cpp `normalize_fdm_2`).
    let own = set("0.2").replace(r#"height": "0""#, r#"height": "1""#);
    let own = tower_heights(&slice_in(&model, 2, &own));
    assert_eq!(own[..6], [0.25, 0.55, 0.85, 1.05, 1.25, 1.45]);
    // And Bambu's, which is laid by its own rules on the same layers.
    let x1c = [
        "BBL",
        "Bambu Lab X1 Carbon 0.4 nozzle",
        "0.20mm Standard @BBL X1C",
        "Bambu PLA Basic @BBL X1C",
    ];
    let tower = |height: &str| tower_heights(&slice_on(x1c, &model, 2, &set(height)));
    assert_eq!(tower("0.2")[..6], [0.2, 0.5, 0.8, 1.0, 1.2, 1.4]);
    assert_eq!(tower("0.06")[..6], [0.2, 0.5, 0.8, 0.98, 1.1, 1.22]);
}

/// Nothing but the raft is on the bed, and it is laid in the filament that
/// would go first there without one: that of the larger object, which is
/// not always the lowest on the first layer over the raft.
#[test]
fn a_raft_is_laid_in_the_filament_that_would_go_first() {
    let first = |long: f32| {
        let dir = tempfile::tempdir().unwrap();
        let mut model = two_blocks(dir.path(), long);
        let other = model.objects()[1].id();
        model.set_filament(Some(&U1), other, 2).unwrap();
        let set = r#"{"raft_layers": "2", "enable_prime_tower": "0"}"#;
        let text = slice_in(&model, 2, set);
        let layers = text.split_once(";LAYER_CHANGE").unwrap().1;
        // The other one is what the first tool change is to.
        let change = layers.lines().find(|line| matches!(*line, "T0" | "T1"));
        change.unwrap().to_owned()
    };
    assert_eq!(first(12.0), "T1");
    assert_eq!(first(20.0), "T0");
}
