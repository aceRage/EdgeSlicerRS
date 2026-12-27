//! What the printer is told between the lines, where one part of a layer
//! follows another: pulled back, wiped, lifted, and at which acceleration.

// A list holding one island reads as `&[0..1]`, which is what is meant.
#![allow(clippy::single_range_in_vec_init)]

use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::Point2;

use crate::tests::{basic, line, one_layer, print, wall};
use crate::{
    AccelerationForm, Labelling, Layer, ObjectLabel, PrintSettings, Ram, TowerVisit, write_tools,
};

/// A copy labelled for cancelling, a 10 mm square at `x`.
fn copy_at(object: usize, x: f64) -> ObjectLabel {
    ObjectLabel {
        name: format!("part{object}"),
        object,
        copy: 0,
        unique: object,
        identify: 10 + object as u32,
        centre: [x + 5.0, 5.0],
        shift: None,
        hull: [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
        bounds: [x, 0.0, 0.0, x + 10.0, 10.0, 10.0],
    }
}

fn wiping() -> PrintSettings {
    PrintSettings {
        retraction_length: 0.8,
        z_hop: 0.4,
        wipe: true,
        wipe_distance: 2.0,
        ..basic()
    }
}

/// The G-code of several tools as text.
fn tools(layers: &[Layer<'_>], settings: &[PrintSettings]) -> String {
    let mut out = Vec::new();
    write_tools(&mut out, layers, settings).unwrap();
    String::from_utf8(out).unwrap()
}

/// From one copy to the next in the same filament it is the travel there
/// that pulls back, wipes and lifts (GCode.cpp `travel_to`), though a turn
/// of the layer ends between the two, as after what a change is flushed into.
#[test]
fn on_to_the_next_copy_in_a_turn_of_its_own_the_nozzle_is_wiped_and_lifted() {
    let infill = [line((2.0, 5.0), (8.0, 5.0), Role::SparseInfill)];
    let walls = [wall(30.0, 0.0, 10.0, 0)];
    let mut settings = wiping();
    settings.bambu = true;
    settings.labels = Some(Labelling::Bambu);
    settings.plate.labels = vec![copy_at(0, 0.0), copy_at(1, 30.0)];
    let flushed = Layer {
        ahead: true,
        ..one_layer(&[], &[], &infill)[0]
    };
    // With a second filament in the print the blocks are kept neutral: the
    // stop of one that was come to pulled back itself pulls back where
    // nothing did before.
    let other = one_layer(&walls, &[0..1], &[])[0];
    let second = Layer {
        filament: 1,
        ..other
    };
    let layers = [other, flushed, other, second];
    let text = tools(&layers, &[settings.clone(), settings]);
    let laid = text.find("; FEATURE: Sparse infill").expect(&text);
    let next = laid + text[laid..].find("M624 ").expect(&text);
    let block = &text[laid..next];
    assert!(block.contains("; WIPE_START"), "{block}");
    let next = laid + text[laid..].find("G1 X30.000 Y0.000").expect(&text);
    assert!(
        text[laid..next].contains("G1 Z0.600"),
        "{}",
        &text[laid..next]
    );
}

/// Off to Bambu's tower to finish what the old filament lays there, before
/// the change, the nozzle is wiped and goes up first (GCode.cpp `append_tcr`,
/// `is_finish_first`), though the change itself pulls nothing back.
#[test]
fn to_the_tower_before_a_change_the_nozzle_goes_up_first() {
    let mut settings = [wiping(), wiping()];
    for own in &mut settings {
        own.bambu = true;
        own.bambu_tower = true;
        own.prime_tower = true;
        own.retract_length_toolchange = 0.0;
        own.change_filament_gcode = Some("; change\nT[next_extruder]".into());
        own.labels = Some(Labelling::Bambu);
        own.plate.labels = vec![copy_at(0, 0.0), copy_at(1, 30.0)];
    }
    let visit = |finish_first: bool, gcode: &str| TowerVisit {
        gcode: gcode.into(),
        origin: [100.0, 50.0],
        start: Point2::from_mm(108.0, 52.0),
        change_start: Point2::from_mm(108.0, 52.0),
        end: Point2::from_mm(109.0, 52.0),
        tool_change: !finish_first,
        finish_first,
        ..TowerVisit::default()
    };
    let visits = [
        visit(true, "; WIPE_TOWER_START\nG1 X9.000 Y2.000 E0.3000 F2000\n"),
        visit(
            false,
            "; CP TOOLCHANGE START\n[filament_end_gcode]\n[change_filament_gcode]\n\
             [filament_start_gcode]\nG1 X9.000 Y2.000 E0.3000 F2000\n; CP TOOLCHANGE END\n",
        ),
    ];
    let walls = [wall(0.0, 0.0, 10.0, 0)];
    let first = one_layer(&walls, &[0..1], &[])[0];
    let layers = [
        first,
        Layer { z: 0.4, ..first },
        Layer {
            z: 0.4,
            filament: 1,
            visits: &visits,
            ..first
        },
    ];
    let text = tools(&layers, &settings);
    let there = text.find("G1 X108.000 Y52.000").expect(&text);
    let laid = text[..there].rfind(" E0.").expect(&text);
    let between = &text[laid..there];
    assert!(between.contains("; WIPE_START"), "{between}");
    assert!(between.contains("\nG1 Z0.800 "), "{between}");
}

/// With `travel_acceleration` 0 the way off the reference's own tower is
/// gone at what the part was laid at before it (GCode.cpp `append_tcr2`,
/// `prev_print_accel`), not at the tower's.
#[test]
fn off_the_tower_a_travel_is_not_at_the_towers_acceleration() {
    let walls = [wall(0.0, 0.0, 10.0, 0)];
    let tower = [line((60.0, 40.6), (40.0, 40.6), Role::PrimeTower)];
    let settings = PrintSettings {
        acceleration_form: AccelerationForm::Klipper,
        default_acceleration: 4000.0,
        initial_layer_acceleration: 0.0,
        outer_wall_acceleration: 2000.0,
        travel_acceleration: 0.0,
        prime_tower_acceleration: 9000.0,
        prime_tower: true,
        ..basic()
    };
    let layers = [0.2, 0.4].map(|z| Layer {
        z,
        tower: &tower,
        ..one_layer(&walls, &[0..1], &[])[0]
    });
    let text = print(&layers, &settings).0;
    let above = &text[text.rfind(";TYPE:Prime tower").expect(&text)..];
    let (laid, off) = above.split_once(" E0.").expect(&text);
    assert!(laid.lines().count() == 2, "{above}");
    // Set before the first way after the tower's line.
    let set = off.find("SET_VELOCITY_LIMIT ACCEL=2000").expect(above);
    assert!(set < off.find("\nG1 X").expect(above), "{above}");
}

/// The rows of a ram are laid in one go, however far apart they are
/// (WipeTower2.cpp `toolchange_Unload`): the filament is not pulled back
/// between two of them.
#[test]
fn the_rows_of_a_ram_are_laid_without_pulling_the_filament_back() {
    let mut settings = [wiping(), wiping()];
    for own in &mut settings {
        own.prime_tower = true;
        own.change_filament_gcode = Some("; change\nT[next_extruder]".into());
        own.retraction_minimum_travel = 1.0;
    }
    let walls = [wall(0.0, 0.0, 10.0, 0)];
    let rows = [
        line((40.0, 40.0), (50.0, 40.0), Role::PrimeTower),
        line((50.0, 43.0), (40.0, 43.0), Role::PrimeTower),
    ];
    let first = one_layer(&walls, &[0..1], &[])[0];
    let layers = [
        first,
        Layer {
            filament: 1,
            ram: Some(Ram {
                lines: &rows,
                speed: 100.0,
                moves: &[],
                park: Point2::from_mm(40.0, 44.0),
            }),
            ..first
        },
    ];
    let text = tools(&layers, &settings);
    let from = text.find("G1 X50.000 Y40.000 E").expect(&text);
    let to = text.find("G1 X40.000 Y43.000 E").expect(&text);
    let between = &text[from..to];
    assert!(
        !between.contains(" E-") && !between.contains("G1 Z"),
        "{between}"
    );
    assert!(between.contains("G1 X50.000 Y43.000 F7200"), "{between}");
}

/// After a ram the filament is pulled back by what the change asks, over no
/// wipe (WipeTower2.cpp: no wiping on the ramming lines), and the way to the
/// part tops it up to the filament's own (Extruder.cpp `retract`).
#[test]
fn after_a_ram_the_change_pulls_back_no_more_than_it_asks_for() {
    let mut settings = [wiping(), wiping()];
    for own in &mut settings {
        own.prime_tower = true;
        own.change_filament_gcode = Some("; change\nT[next_extruder]".into());
        own.retraction_length = 2.0;
        own.retract_length_toolchange = 0.5;
    }
    let walls = [wall(0.0, 0.0, 10.0, 0)];
    let rows = [line((40.0, 40.0), (50.0, 40.0), Role::PrimeTower)];
    let first = one_layer(&walls, &[0..1], &[])[0];
    let layers = [
        first,
        Layer {
            filament: 1,
            ram: Some(Ram {
                lines: &rows,
                speed: 100.0,
                moves: &[],
                park: Point2::from_mm(40.0, 44.0),
            }),
            ..first
        },
    ];
    let text = tools(&layers, &settings);
    let from = text.find("G1 X50.000 Y40.000 E").expect(&text);
    let (before, after) = text[from..].split_once("; change\n").expect(&text);
    let back = |text: &str| -> f64 {
        (text.split(" E-").skip(1))
            .filter_map(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
            .sum()
    };
    assert!((back(before) - 0.5).abs() < 1e-6, "{before}");
    assert!(!before.contains("WIPE_START"), "{before}");
    let way = &after[..after.find(";TYPE:").expect(after)];
    assert!((back(way) - 1.5).abs() < 1e-6, "{way}");
    assert!(way.contains("G1 E2.00000"), "{way}");
}

/// After a line of a bridge the nozzle is wiped back over it, unless the
/// line hangs on the one before (GCode.cpp `extrude_infill`).
#[test]
fn a_bridge_is_wiped_over_unless_its_lines_hang_on_one_another() {
    let wiped = |part: u32| {
        let lines = [1.0, 31.0].map(|x| ExtrusionPath {
            part,
            ..line((x, 5.0), (x + 8.0, 5.0), Role::BridgeInfill)
        });
        let text = print(&one_layer(&[], &[], &lines), &wiping()).0;
        let laid = text.find("Y5.000 E").expect(&text);
        let next = laid + 1 + text[laid + 1..].find("Y5.000 E").expect(&text);
        text[laid..next].contains(";WIPE_START")
    };
    let kept = 1 | ExtrusionPath::KEPT_WAY;
    assert!(wiped(1));
    assert!(wiped(kept));
    assert!(!wiped(kept | ExtrusionPath::HANGING));
}

/// Where the printer has more tools than heads and picks the head of each at
/// its change (the U1 with multiACE), only the tool in use is given a
/// temperature: another's could go to the head that prints (GCode.cpp
/// `OozePrevention::standby_temperature`, GCodeProcessor.cpp
/// `backtrace_enabled`).
#[test]
fn no_waiting_tool_is_heated_or_cooled_where_the_printer_picks_the_head() {
    let loops = [wall(0.0, 0.0, 40.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let fill = [line((20.0, 0.0), (30.0, 0.0), Role::SolidInfill)];
    let second = Layer {
        filament: 1,
        ..one_layer(&[], &[], &fill)[0]
    };
    let first = one_layer(&loops, &[0..1, 1..2], &[])[0];
    let layers = [
        first,
        second,
        Layer { z: 0.4, ..second },
        Layer { z: 0.4, ..first },
    ];
    let told = |any_head: bool, standby: Option<f64>| {
        let own = PrintSettings {
            change_filament_gcode: Some(
                "; Change\nM109 S[new_filament_temp] T[next_extruder]\nT[next_extruder]".into(),
            ),
            outer_wall_speed: 2.0,
            initial_layer_speed: 2.0,
            nozzle_temperature_initial_layer: 225.0,
            nozzle_temperature: 220.0,
            single_nozzle: false,
            standby_temperature_delta: standby,
            limits: Some(edge_time::Limits {
                flavor: edge_time::Flavor::Klipper,
                max_extruding: 5000.0,
                ..edge_time::Limits::default()
            }),
            any_head,
            ..basic()
        };
        let text = tools(&layers, &[own.clone(), own]);
        // Every temperature given to a tool that is not the one in use.
        let mut tool = "T0".to_owned();
        let mut others = Vec::new();
        for line in text.lines() {
            let line = line.split(';').next().unwrap().trim();
            if line.starts_with('T') {
                tool = line.to_owned();
            } else if line.starts_with("M104") && line.contains(" T") && !line.ends_with(&tool) {
                others.push(line.to_owned());
            }
        }
        others
    };
    for standby in [Some(-150.0), None] {
        assert!(!told(false, standby).is_empty());
        assert_eq!(told(true, standby), Vec::<String>::new());
    }
    let read = |heads: &str| {
        let json = format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4"], "single_extruder_multi_material": "0",
                "physical_extruder_map": [{heads}]}}"#
        );
        let settings = edge_config::Settings::from_json(&json).unwrap();
        PrintSettings::for_filament(&settings, 0).unwrap().any_head
    };
    assert!(read(r#""0", "1", "0""#));
    assert!(!read(r#""0", "1""#));
}
