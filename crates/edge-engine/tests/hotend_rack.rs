//! Plates sliced whole for the Bambu Lab H3C, whose rack hotends count as
//! extruders: every filament keeps a hotend.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

fn h3c() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "BBL").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Bambu PLA Basic @BBL H3C");
    Chosen {
        machine: Some(preset(Kind::Machine, "Bambu Lab H3C 0.4 nozzle")),
        process: Some(preset(Kind::Process, "0.20mm Standard @BBL H3C")),
        filaments: vec![filament.clone(), filament],
    }
}

/// Two blocks 1 mm high, parts of one object, in filaments 1 and `other`,
/// sliced with `settings` over the presets.
fn sliced(other: usize, settings: &str) -> Result<(String, Vec<String>), String> {
    let dir = tempfile::tempdir().unwrap();
    let soup = [120.0, 150.0]
        .into_iter()
        .flat_map(|left| cuboid([left, 120.0, 0.0], [left + 12.0, 132.0, 1.0]));
    let path = dir.path().join("blocks.stl");
    std::fs::write(
        &path,
        edge_mesh::stl::to_binary(&Mesh::from_triangle_soup(soup)),
    )
    .unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (part, filament) in parts.iter().zip([1, other]) {
        model
            .set_part_filament(None, object, &[*part], Some(filament))
            .unwrap();
    }
    let overrides = Overrides {
        settings: Settings::from_json(settings).unwrap(),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &h3c(), &overrides)
        .map_err(|error| error.to_string())?;
    let sliced = edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())?;
    let notes = sliced.remarks.iter().chain(sliced.notes()).cloned();
    let notes = notes.collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let gcode = String::from_utf8(gcode.text).unwrap();
    // Without the settings, whose templates look like what they make.
    let body = gcode.split_once("; CONFIG_BLOCK_END").unwrap().1;
    Ok((body.to_owned(), notes))
}

fn count(gcode: &str, line: &str) -> usize {
    gcode.lines().filter(|own| *own == line).count()
}

/// Every change goes to the other filament's own hotend, with nothing to
/// flush and the heater of the one put away turned off; the template's span
/// is marked, and the start's filament is not changed to again.
#[test]
fn a_change_goes_to_the_filaments_own_hotend() {
    let (gcode, notes) = sliced(2, r#"{"enable_pre_heating": "0"}"#).unwrap();
    // Five layers, the second filament first on every other one.
    assert_eq!(count(&gcode, "; FilamentChangeGCodeStart"), 5);
    assert_eq!(count(&gcode, "; FilamentChangeGCodeEnd"), 5);
    let mut on: Vec<(usize, usize)> = Vec::new();
    let marks = gcode
        .lines()
        .filter_map(|line| line.strip_prefix("; NOZZLE_CHANGE_START OF"));
    for mark in marks {
        let numbers: Vec<usize> = (mark.split(|c: char| !c.is_ascii_digit()))
            .filter_map(|word| word.parse().ok())
            .collect();
        let [old, new, from, to] = numbers[..] else {
            panic!("{mark}")
        };
        on.extend([(old, from), (new, to)]);
    }
    assert_eq!(on.len(), 10);
    on.sort_unstable();
    on.dedup();
    assert!(on.len() == 2 && on[0].1 != on[1].1, "{on:?}");
    // What the printer is told of each: no length to flush.
    let told = gcode.lines().filter(|line| line.starts_with("M620.10 A"));
    let of_changes: Vec<&str> = told.filter(|line| line.contains(" L")).collect();
    assert_eq!(of_changes.len(), 10);
    assert!(
        of_changes.iter().all(|line| line.contains(" L0 ")),
        "{of_changes:?}"
    );
    // The part fan at full for the hotend put away, and nothing rammed.
    let lines: Vec<&str> = gcode.lines().collect();
    let start = |line: &&str| line.starts_with("; NOZZLE_CHANGE_START");
    let marks = (0..lines.len()).filter(|at| start(&lines[*at]));
    for (layer, at) in marks.enumerate() {
        assert!(lines[at + 1].starts_with("; NOZZLE_CHANGE_END"));
        // The first layer goes there as if to ram.
        assert_eq!(lines[at - 1] == "M106 S255", layer > 0);
    }
    assert!(
        !notes.iter().any(|note| note.contains("handle_hotend")),
        "{notes:?}"
    );
    assert!(
        !notes.iter().any(|note| note.contains("pre_heating")),
        "{notes:?}"
    );
}

/// A filament set to cool on its way does so over the rows the next one
/// purges, its hotend off, named by the filament.
#[test]
fn a_hotend_can_cool_on_its_way_over_the_tower() {
    let settings = r#"{"enable_pre_heating": "0",
        "filament_idle_travel_cooling_enabled": ["1", "1"]}"#;
    let (gcode, _) = sliced(2, settings).unwrap();
    // Not on the first layer.
    assert!(gcode.contains("\nM104 I0 S0 N0 C") && gcode.contains("\nM104 I1 S0 N0 C"));
    let lines: Vec<&str> = gcode.lines().collect();
    let mut cooled = 0;
    for at in (0..lines.len()).filter(|at| lines[*at].contains("Wipe tower idle travel")) {
        cooled += 1;
        let rest = lines[at..].iter();
        let moves: Vec<&&str> = rest
            .take_while(|line| !line.starts_with("; NOZZLE_CHANGE_END"))
            .filter(|line| line.starts_with("G1 X"))
            .collect();
        assert!(moves.len() > 4, "{moves:?}");
        assert!(moves.iter().all(|line| !line.contains('E')), "{moves:?}");
    }
    assert_eq!(cooled, 4);
}

/// The end of a purge is laid slower on the layers above the first
/// (`prime_tower_tail_slowdown_volume`, `prime_tower_tail_speed_factor`).
#[test]
fn the_end_of_a_purge_is_slowed() {
    let feeds = |factor: &str| {
        let settings = format!(
            r#"{{"enable_pre_heating": "0", "prime_tower_tail_speed_factor": "{factor}"}}"#
        );
        sliced(2, &settings).unwrap().0
    };
    assert_ne!(feeds("50%"), feeds("100%"));
    assert_ne!(feeds("50%"), feeds("25%"));
}

/// The start G-code asks whether there is a prime tower: not on a plate in
/// one filament, whatever the setting says.
#[test]
fn a_plate_in_one_filament_has_no_tower() {
    let (one, _) = sliced(1, "{}").unwrap();
    let (two, _) = sliced(2, "{}").unwrap();
    let asked = |gcode: &str| {
        (gcode.lines().map(str::trim))
            .find(|line| line.starts_with("M620.35 "))
            .unwrap()
            .to_owned()
    };
    assert_eq!(asked(&one), "M620.35 S0");
    assert_eq!(asked(&two), "M620.35 S1");
    // Bambu Lab's lifts are one arc with arc fitting off, as this process
    // has it.
    assert!(one.contains("\nG17\nG3 Z") && !one.contains("\nG2 "));
}

/// What is not done on such a printer is refused by name, or said.
#[test]
fn what_is_not_done_is_said() {
    for (settings, key) in [
        (r#"{"print_sequence": "by object"}"#, "print_sequence"),
        (
            r#"{"filament_diameter": ["1.75", "2.85"]}"#,
            "filament_diameter",
        ),
        (
            r#"{"nozzle_volume_type": ["Hybrid"]}"#,
            "nozzle_volume_type",
        ),
    ] {
        let said = sliced(2, settings).unwrap_err();
        assert!(
            said.contains(key) && said.contains("no G-code was written"),
            "{said}"
        );
    }
}

/// With `enable_pre_heating`, on in the presets, a hotend cools in the rack
/// and is back at its temperature for its filament's next turn, by lines
/// that name the filament; none is slipped into the change G-code.
#[test]
fn an_idle_hotend_cools_in_the_rack_and_is_heated_ahead() {
    let (gcode, notes) = sliced(2, r#"{"enable_pre_heating": "1"}"#).unwrap();
    let said = notes.iter().any(|note| note.contains("pre_heating"));
    assert!(!said, "{notes:?}");
    let (mut cooled, mut heated, mut changing) = ([0; 2], [0; 2], false);
    for line in gcode.lines() {
        match line {
            "; FilamentChangeGCodeStart" => changing = true,
            "; FilamentChangeGCodeEnd" => changing = false,
            _ => {}
        }
        let Some((words, _)) =
            (line.strip_prefix("M104 I")).and_then(|rest| rest.split_once(" ;Multi extruder pre "))
        else {
            continue;
        };
        assert!(!changing, "{line}");
        let filament = usize::from(words.starts_with('1'));
        match words.ends_with(" N0 C") {
            true => cooled[filament] += 1,
            false => heated[filament] += 1,
        }
    }
    assert!(cooled.iter().all(|times| *times > 1), "{cooled:?}");
    assert!(heated.iter().all(|times| *times > 1), "{heated:?}");
}
