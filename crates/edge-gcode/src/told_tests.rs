//! What the printer is told between the lines, where one part of a layer
//! follows another: pulled back, wiped, lifted, and at which acceleration.

// A list holding one island reads as `&[0..1]`, which is what is meant.
#![allow(clippy::single_range_in_vec_init)]

use edge_geom::Point2;

use crate::tests::{basic, one_layer, wall};
use crate::{Labelling, Layer, ObjectLabel, PrintSettings, TowerVisit, write_tools};

/// A copy labelled for cancelling, a 10 mm square at `x`.
fn copy_at(object: usize, x: f64) -> ObjectLabel {
    ObjectLabel {
        name: format!("part{object}"),
        object,
        copy: 0,
        unique: object,
        identify: 10 + object as u32,
        centre: [x + 5.0, 5.0],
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
