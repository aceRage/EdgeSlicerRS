//! `z_hop_when_prime`: how the nozzle is lifted on its way to the prime
//! tower (GCode.cpp `append_tcr2`).

use std::path::Path;

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

/// Two blocks 2 mm high, each in its own filament, on the U1 with each
/// change made over the tower.
fn gcode(hops: bool, lift: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([130.0, 130.0, 0.0], [142.0, 142.0, 2.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let more = Model::open(&path).unwrap();
    model.import(Some(&U1), &more, None).unwrap();
    let second = model.objects()[1].id();
    model.set_filament(Some(&U1), second, 2).unwrap();
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle"); 2],
    };
    let hops = u8::from(hops);
    let set = format!(
        r#"{{"z_hop_when_prime": ["{hops}", "{hops}"], "z_hop_types": ["{lift}", "{lift}"],
            "enable_prime_tower": "1", "filament_multitool_ramming": ["1", "1"]}}"#
    );
    let overrides = Overrides {
        settings: Settings::from_json(&set).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("then").unwrap().text).unwrap()
}

/// How many moves in turn go up as they go across, at each lift: one or
/// two of a ramp, many of a turn on the spot.
fn climbs(gcode: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let (mut run, mut at) = (0, 0.0);
    for line in gcode.lines().filter(|line| line.starts_with("G1 ")) {
        let word = |letter| line.split(' ').find_map(|word| word.strip_prefix(letter));
        let z = word('Z').and_then(|z| z.parse::<f64>().ok());
        if word('X').is_some() && z.is_some_and(|z| z > at) {
            run += 1;
        } else if run > 0 {
            found.push(std::mem::take(&mut run));
        }
        at = z.unwrap_or(at);
    }
    found
}

#[test]
fn an_auto_lift_turns_on_its_way_to_the_tower_where_asked() {
    let turns = |hops| {
        let climbs = climbs(&gcode(hops, "Auto Lift"));
        climbs.iter().filter(|moves| **moves > 5).count()
    };
    // Ten layers, two filaments in each: one change a layer, over the tower.
    // Where the lift is not asked for, only the layers' own changes and the
    // way to the tower at the very end turn.
    let (with, without) = (turns(true), turns(false));
    assert!(with >= without + 9, "{with} with, {without} without");
}

#[test]
fn a_chosen_lift_is_the_same_either_way() {
    let ways = [true, false].map(|hops| climbs(&gcode(hops, "Slope Lift")));
    assert!(ways[0].len() > 20 && ways[0].iter().all(|moves| *moves <= 2));
    assert_eq!(ways[0], ways[1]);
}
