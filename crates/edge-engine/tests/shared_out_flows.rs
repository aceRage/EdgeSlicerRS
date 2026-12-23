//! An H2D with one High Flow nozzle and an automatic filament map: each
//! filament prints at the flow of the nozzle the grouping gives it, as in
//! the reference (ToolOrdering.cpp
//! `reorder_extruders_for_minimum_flush_volume`).

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks 12 × 12 mm side by side, 2 mm tall, in filaments 1 and 2:
/// parts of one object, the second laid by settings of its own.
fn two_blocks(dir: &Path) -> Model {
    let soup = (0..2).flat_map(|at| {
        let x = 150.0 + 20.0 * at as f32;
        cuboid([x, 150.0, 0.0], [x + 12.0, 162.0, 2.0])
    });
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (filament, part) in parts.iter().enumerate() {
        model
            .set_part_filament(None, object, &[*part], Some(filament + 1))
            .unwrap();
    }
    model
}

/// `plain`: the second filament's preset has no values for High Flow.
fn h2d(plain: bool) -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let (name, first) = preset(Kind::Filament, "Bambu PLA Basic @BBL H2D");
    let mut second = first.clone();
    second.overlay(
        &Settings::from_json(
            r#"{"filament_max_volumetric_speed": ["11", "19", "13"],
                "nozzle_temperature": ["245", "255", "250"]}"#,
        )
        .unwrap(),
    );
    if plain {
        second.remove("filament_extruder_variant");
        second.remove("filament_flow_support");
    }
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H2D 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H2D")),
        filaments: vec![(name, first), ("Second".to_owned(), second)],
    }
}

/// The G-code, and what is said of flows.
fn slice(model: &Model, plain: bool, set: &str) -> (String, Vec<String>) {
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        ..Overrides::default()
    };
    let loaded = model.place(None).unwrap();
    let job = edge_engine::prepare(loaded, &h2d(plain), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = (sliced.remarks.iter().chain(sliced.notes()))
        .filter(|note| note.contains("flow"))
        .cloned()
        .collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

fn stated<'a>(gcode: &'a str, key: &str) -> &'a str {
    (gcode.lines())
        .find_map(|line| line.strip_prefix(&format!("; {key} = ")))
        .unwrap()
}

#[test]
fn a_filament_shared_out_prints_at_the_flow_of_the_nozzle_it_lands_on() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let run = |kinds: &str, rest: &str| {
        slice(
            &model,
            false,
            &format!(r#"{{"nozzle_volume_type": [{kinds}]{rest}}}"#),
        )
        .0
    };
    let mode = |text: &str| {
        text.lines()
            .filter(|line| !line.starts_with("; filament_map_mode"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let speeds = [["25", "40"], ["11", "19"]];
    let heats = [["220", "220"], ["245", "255"]];
    for (kinds, high) in [
        (r#""Standard", "High Flow""#, 2),
        (r#""High Flow", "Standard""#, 1),
    ] {
        let shared = run(kinds, "");
        let map: Vec<usize> = (stated(&shared, "filament_map").split(','))
            .map(|nozzle| nozzle.parse().unwrap())
            .collect();
        assert_eq!(map.len(), 2);
        assert_ne!(map[0], map[1], "one filament on each nozzle");
        let on = |filament: usize| usize::from(map[filament] == high);
        let flows = [0, 1].map(|filament| ["standard", "high_flow"][on(filament)]);
        assert_eq!(stated(&shared, "filament_volume_type"), flows.join(","));
        for (key, values) in [
            ("filament_max_volumetric_speed", speeds),
            ("nozzle_temperature", heats),
        ] {
            let own = [0, 1].map(|filament| values[filament][on(filament)]);
            assert_eq!(stated(&shared, key), own.join(","), "{key}");
        }
        // The same print as with that map set by hand, whose flows are
        // known before the slice.
        let by_hand = run(
            kinds,
            &format!(
                r#", "filament_map_mode": "Manual", "filament_map": ["{}", "{}"]"#,
                map[0], map[1]
            ),
        );
        assert!(mode(&shared) == mode(&by_hand), "{kinds}");
    }
}

/// A preset without High Flow values is said only of a filament that is to
/// print at it.
#[test]
fn a_preset_without_high_flow_values_is_said_where_they_are_wanted() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let run = |kinds: &str| {
        slice(
            &model,
            true,
            &format!(r#"{{"nozzle_volume_type": [{kinds}]}}"#),
        )
    };
    let mut said = 0;
    for (kinds, high) in [
        (r#""Standard", "High Flow""#, "2"),
        (r#""High Flow", "Standard""#, "1"),
    ] {
        let (gcode, notes) = run(kinds);
        let second = stated(&gcode, "filament_map").split(',').nth(1).unwrap();
        let wanted = usize::from(second == high);
        assert_eq!(notes.len(), wanted, "{notes:?}");
        if wanted == 1 {
            assert!(notes[0].starts_with("filament 2 is set to print at high_flow"));
        }
        said += wanted;
    }
    assert_eq!(said, 1);
}
