// A list holding one island reads as `&[0..1]`, which is what is meant.
#![allow(clippy::single_range_in_vec_init)]

use edge_geom::Polygon;

use super::*;

fn flow() -> Flow {
    Flow::new(0.45, 0.2, 0.4).unwrap()
}

/// A square wall with its lower-left corner at `(x, y)`.
pub(crate) fn wall(x: f64, y: f64, side: f64, depth: usize) -> ExtrusionLoop {
    let points = [(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
        .map(|(x, y)| Point2::from_mm(x, y));
    let role = if depth == 0 {
        Role::ExternalPerimeter
    } else {
        Role::Perimeter
    };
    ExtrusionLoop {
        starts: None,
        widths: Vec::new(),
        clockwise: false,
        circle_compensation: false,
        no_seam_gap: false,
        polygon: Polygon {
            points: points.to_vec(),
        },
        role,
        is_hole: false,
        depth,
        flow: flow(),
        brick: Default::default(),
    }
}

pub(crate) fn line(a: (f64, f64), b: (f64, f64), role: Role) -> ExtrusionPath {
    ExtrusionPath {
        points: vec![Point2::from_mm(a.0, a.1), Point2::from_mm(b.0, b.1)],
        role,
        flow: flow(),
        in_turn: false,
        part: 0,
    }
}

/// The reference's defaults, less what would get in the way of reading a
/// small test: walls start at the nearest corner and close fully, lifts go
/// straight up, and layers that take no time at all are not slowed down.
pub(crate) fn basic() -> PrintSettings {
    PrintSettings {
        seam: Seam::Nearest,
        seam_gap: 0.0,
        lift: Lift::Normal,
        slow_down_for_layer_cooling: false,
        ..PrintSettings::default()
    }
}

pub(crate) fn print(layers: &[Layer<'_>], settings: &PrintSettings) -> (String, Summary) {
    let mut out = Vec::new();
    let summary = write(&mut out, layers, settings).unwrap();
    (String::from_utf8(out).unwrap(), summary)
}

/// One layer at z = 0.2 holding these walls (each island a range) and fill.
pub(crate) fn one_layer<'a>(
    loops: &'a [ExtrusionLoop],
    islands: &'a [Range<usize>],
    paths: &'a [ExtrusionPath],
) -> [Layer<'a>; 1] {
    [Layer {
        given: None,
        pass: None,
        region: None,
        z: 0.2,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops,
        islands,
        paths,
        shelter: &[],
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    }]
}

/// The value of `word` (such as `E`) on a G-code line, if it has one.
fn word(line: &str, word: char) -> Option<f64> {
    line.split(' ')
        .find_map(|part| part.strip_prefix(word)?.parse().ok())
}

fn moves(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| line.starts_with("G1 "))
}

fn features(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix(";TYPE:"))
        .collect()
}

#[test]
fn filament_fed_matches_the_plastic_in_the_lines() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [
        line((2.0, 2.0), (8.0, 2.0), Role::SparseInfill),
        line((2.0, 4.0), (8.0, 4.0), Role::SparseInfill),
    ];
    let settings = PrintSettings {
        filament_flow_ratio: 0.98,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&loops, &[0..1], &fill), &settings);

    let volume = (40.0 + 12.0) * flow().mm3_per_mm() * 0.98;
    assert!((summary.filament_mm3 - volume).abs() < 1e-9);
    assert!((summary.filament_mm - volume / (PI * 0.875 * 0.875)).abs() < 1e-9);
    // What the file says agrees with the summary to its printed precision.
    let fed: f64 = moves(&text)
        .filter(|line| line.contains(" X"))
        .filter_map(|line| word(line, 'E'))
        .sum();
    assert!(
        (fed - summary.filament_mm).abs() < 1e-4,
        "file feeds {fed}, summary says {}",
        summary.filament_mm
    );
    assert!(text.contains("M83") && text.contains(";LAYER_CHANGE\n;Z:0.200\n;HEIGHT:0.200"));
    assert!(text.contains("; filament used [mm] = "));
}

#[test]
fn what_the_start_g_code_draws_is_filament_used() {
    let used = |start: &str| {
        let settings = PrintSettings {
            machine_start_gcode: Some(start.into()),
            ..basic()
        };
        let (text, summary) = print(
            &one_layer(&[wall(0.0, 0.0, 10.0, 0)], &[0..1], &[]),
            &settings,
        );
        let said: f64 = (text.lines())
            .find_map(|line| line.strip_prefix("; filament used [mm] = "))
            .unwrap()
            .parse()
            .unwrap();
        (said, summary)
    };
    let (plain, summary) = used("G28\nM83\nG1 E30 F600");
    assert_eq!(summary.templates_mm3, 0.0);
    // One filament and no change of it: the line counts all the same.
    let (drawn, summary) = used("G28\nM83\nG1 E30 F600\nG1 X60 E9 F600");
    assert!((drawn - plain - 9.0).abs() < 0.011, "{plain} {drawn}");
    assert!((summary.templates_mm3 - 9.0 * PI * 0.875 * 0.875).abs() < 1e-3);
}

#[test]
fn a_wall_goes_once_round_and_closes() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let (text, _) = print(&one_layer(&loops, &[0..1], &[]), &basic());
    let extruding: Vec<&str> = moves(&text)
        .filter(|line| line.contains(" E") && line.contains(" X"))
        .collect();
    assert_eq!(extruding.len(), 4);
    assert!(
        extruding[3].starts_with("G1 X0.000 Y0.000 E"),
        "last move was {}",
        extruding[3]
    );
    assert_eq!(features(&text), ["Outer wall"]);
    assert!(text.contains(";WIDTH:0.450"));
}

#[test]
fn long_travels_retract_and_lift_and_short_ones_do_not() {
    let settings = basic();
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let (text, summary) = print(&one_layer(&far, &[0..1, 1..2], &[]), &settings);
    // One retraction between the islands and one at the end of the print.
    assert_eq!(summary.retractions, 2);
    let after_retract: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("G1 E-0.80000"))
        .take(5)
        .collect();
    assert_eq!(after_retract[1], "G1 Z0.600 F7200");
    assert!(after_retract[2].starts_with("G1 X50.000 Y0.000"));
    assert_eq!(after_retract[3], "G1 Z0.200");
    assert_eq!(after_retract[4], "G1 E0.80000 F1800");
    // The first wall ends back at its start, 50 mm from the second.
    assert!((summary.travel_mm - 50.0).abs() < 1e-9);

    // The second island's corner is 1.5 mm from where the first wall
    // ends, under the 2 mm minimum.
    let near = [wall(0.0, 0.0, 10.0, 0), wall(-11.5, 0.0, 10.0, 0)];
    let (text, summary) = print(&one_layer(&near, &[0..1, 1..2], &[]), &settings);
    assert_eq!(summary.retractions, 1);
    // With no retraction the nozzle never rises.
    assert!(!text.contains("Z0.600"));

    let none = PrintSettings {
        retraction_length: 0.0,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&far, &[0..1, 1..2], &[]), &none);
    assert_eq!(summary.retractions, 0);
    assert!(!text.contains("E-"));
}

#[test]
fn a_line_down_the_middle_goes_before_the_wall_round_it() {
    // A thin part a wall goes round, with room for one line more, and
    // beside a wall further in.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(20.0, 0.0, 1.0, 0)];
    let lines = [line((20.5, 0.4), (20.5, 0.6), Role::Perimeter)];
    let islands = [0..1, 1..2];
    let laid = |order: WallOrder| {
        let settings = PrintSettings {
            wall_order: order,
            ..basic()
        };
        let (text, _) = print(&one_layer(&loops, &islands, &lines), &settings);
        features(&text).join(", ")
    };
    // The first island has none to lay first.
    let inner = "Outer wall, Inner wall, Outer wall";
    assert_eq!(laid(WallOrder::InnerOuter), inner);
    let outer = "Outer wall, Inner wall";
    assert_eq!(laid(WallOrder::OuterInner), outer);
}

#[test]
fn walls_follow_the_configured_order_island_by_island() {
    let loops = [
        wall(0.0, 0.0, 10.0, 0),
        wall(0.5, 0.5, 9.0, 1),
        wall(30.0, 0.0, 10.0, 0),
        wall(30.5, 0.5, 9.0, 1),
    ];
    let islands = [0..2, 2..4];
    let (text, _) = print(&one_layer(&loops, &islands, &[]), &basic());
    assert_eq!(
        features(&text),
        ["Inner wall", "Outer wall", "Inner wall", "Outer wall"]
    );

    let outer_first = PrintSettings {
        wall_order: WallOrder::OuterInner,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops, &islands, &[]), &outer_first);
    assert_eq!(
        features(&text),
        ["Outer wall", "Inner wall", "Outer wall", "Inner wall"]
    );

    let fill = [line((2.0, 2.0), (8.0, 2.0), Role::SolidInfill)];
    let infill_first = PrintSettings {
        infill_first: true,
        first_layer_infill_first: true,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops[..2], &[0..2], &fill), &infill_first);
    assert_eq!(
        features(&text),
        ["Internal solid infill", "Inner wall", "Outer wall"]
    );
    // On the bed the walls go first all the same, unless it is asked for
    // there too; the layer above has its fill first.
    let above = PrintSettings {
        first_layer_infill_first: false,
        ..infill_first
    };
    let [bed] = one_layer(&loops[..2], &[0..2], &fill);
    let [mut second] = one_layer(&loops[..2], &[0..2], &fill);
    second.z = 0.4;
    let (text, _) = print(&[bed, second], &above);
    assert_eq!(
        features(&text),
        [
            "Inner wall",
            "Outer wall",
            // Both layers' fill, one after the other.
            "Internal solid infill",
            "Inner wall",
            "Outer wall"
        ]
    );
}

/// Where each stretch of extrusion in `text` begins.
fn extrusion_starts(text: &str) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    let mut at = (0.0, 0.0);
    let mut extruding = false;
    for line in text.lines().filter(|line| line.starts_with("G1 ")) {
        let to = (
            word(line, 'X').unwrap_or(at.0),
            word(line, 'Y').unwrap_or(at.1),
        );
        let extrudes = word(line, 'E').is_some_and(|e| e > 0.0) && to != at;
        if extrudes && !extruding {
            found.push(at);
        }
        if to != at || word(line, 'Z').is_some() {
            extruding = extrudes;
        }
        at = to;
    }
    found
}

/// The reference's own case (test_seam_placer.cpp, OrcaSlicer #17731): a
/// hole with an 8 mm slit into the part, a nanometre wide at its opening,
/// whose tip is its rearmost point and turns the wall straight back.
#[test]
fn an_inner_seam_stays_beside_a_seam_at_a_hairpin() {
    let ring = |points: &[(f64, f64)], depth: usize| {
        let mut ring = wall(0.0, 0.0, 1.0, depth);
        ring.polygon.points = (points.iter())
            .map(|&(x, y)| Point2::from_mm(x, y))
            .collect();
        ring
    };
    let mut hole = ring(
        &[
            (10.0, 14.0),
            (10.000_001, 6.0),
            (14.0, 6.0),
            (14.0, 4.0),
            (6.0, 4.0),
            (6.0, 6.0),
            (10.0, 6.0),
        ],
        0,
    );
    let mut inner = ring(
        &[
            (9.6, 14.4),
            (10.4, 14.4),
            (10.4, 6.4),
            (14.4, 6.4),
            (14.4, 3.6),
            (5.6, 3.6),
            (5.6, 6.4),
            (9.6, 6.4),
        ],
        1,
    );
    (hole.is_hole, inner.is_hole) = (true, true);
    let settings = PrintSettings {
        seam: Seam::Back,
        staggered_inner_seams: true,
        ..basic()
    };
    let loops = [wall(2.0, 2.0, 16.0, 0), hole, inner];
    let (text, _) = print(&one_layer(&loops, &[0..3], &[]), &settings);
    let from_tip: Vec<f64> = extrusion_starts(&text)
        .iter()
        .map(|(x, y)| (x - 10.0).hypot(y - 14.0))
        .collect();
    // The hole's wall at the tip, and the one behind it beside that.
    let beside = from_tip.iter().filter(|off| **off < 1.0).count();
    assert_eq!(beside, 2, "{from_tip:?}");
}

#[test]
fn inner_walls_can_start_further_round_than_the_wall_outside_them() {
    // Three walls nested half a millimetre apart, seams kept in line.
    let loops: Vec<ExtrusionLoop> = (0..3)
        .map(|depth| {
            wall(
                depth as f64 * 0.5,
                depth as f64 * 0.5,
                10.0 - depth as f64,
                depth,
            )
        })
        .collect();
    let aligned = PrintSettings {
        seam: Seam::Aligned,
        ..basic()
    };
    let staggered = PrintSettings {
        staggered_inner_seams: true,
        ..aligned.clone()
    };
    let starts = |settings: &PrintSettings| {
        let (text, _) = print(&one_layer(&loops, &[0..3], &[]), settings);
        extrusion_starts(&text)
    };
    let (plain, moved) = (starts(&aligned), starts(&staggered));
    assert_eq!((plain.len(), moved.len()), (3, 3));
    // Laid innermost first: the outer wall, last, starts where it did.
    assert_eq!(plain[2], moved[2]);
    // Each inner wall starts on along its own side by its width or more,
    // the deeper one further, and still on its own loop.
    let width = flow().width;
    let shift =
        |index: usize| (moved[index].0 - plain[index].0).hypot(moved[index].1 - plain[index].1);
    assert!(
        shift(1) >= width - 1e-3 && shift(1) < 2.0 * width,
        "{}",
        shift(1)
    );
    assert!(
        shift(0) >= shift(1) - 1e-3 && shift(0) < 4.0 * width,
        "{}",
        shift(0)
    );
    for (index, depth) in [(0, 2.0), (1, 1.0)] {
        let (x, y) = moved[index];
        let (low, high) = (depth * 0.5, 10.0 - depth * 0.5);
        let on_side = |v: f64| (v - low).abs() < 1e-3 || (v - high).abs() < 1e-3;
        assert!(on_side(x) || on_side(y), "({x}, {y})");
    }
}

#[test]
fn a_random_seam_starts_each_layer_somewhere_else() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let random = PrintSettings {
        seam: Seam::Random,
        ..basic()
    };
    let layer = one_layer(&loops, &[0..1], &[])[0];
    let layers: Vec<Layer<'_>> = (1..=6)
        .map(|index| Layer {
            z: 0.2 * f64::from(index),
            ..layer
        })
        .collect();
    let (text, _) = print(&layers, &random);
    let mut starts = extrusion_starts(&text);
    assert_eq!(starts.len(), 6);
    starts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    starts.dedup();
    assert!(starts.len() >= 5, "{starts:?}");
    // And the same file again another time.
    assert_eq!(print(&layers, &random).0, text);
}

#[test]
fn a_small_wall_loop_goes_at_its_own_speed() {
    // A wall 40 mm round and one 8 mm round, on the second layer.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(30.0, 0.0, 2.0, 0)];
    let islands = [0..1, 1..2];
    let speeds = |settings: &PrintSettings| -> Vec<f64> {
        let layer = one_layer(&loops, &islands, &[])[0];
        let layers = [layer, Layer { z: 0.4, ..layer }];
        let (text, _) = print(&layers, settings);
        let second = text.split(";LAYER_CHANGE").last().unwrap().to_owned();
        // The feed rate each wall's first extruding move is made at.
        let mut feed = 0.0;
        let mut found = Vec::new();
        let mut fresh = false;
        for line in second.lines() {
            if line.starts_with(";TYPE:") {
                fresh = true;
            }
            if !line.starts_with("G1 ") {
                continue;
            }
            feed = word(line, 'F').unwrap_or(feed);
            let extrudes = word(line, 'E').is_some_and(|e| e > 0.0) && word(line, 'X').is_some();
            if extrudes && fresh {
                found.push(feed / 60.0);
                fresh = false;
            } else if !extrudes && word(line, 'X').is_some() {
                fresh = true;
            }
        }
        // Whichever island is nearer goes first: slowest last here.
        found.sort_by(|a, b| b.total_cmp(a));
        found
    };
    let base = PrintSettings {
        outer_wall_speed: 100.0,
        ..basic()
    };
    assert_eq!(speeds(&base), [100.0, 100.0]);
    // Loops up to a circle of 2 mm radius, 12.6 mm round: the small one.
    let small = PrintSettings {
        small_perimeter_threshold: 2.0,
        small_perimeter_speed: FloatOrPercent::Percent(30.0),
        ..base.clone()
    };
    assert_eq!(speeds(&small), [100.0, 30.0]);
    let fixed = PrintSettings {
        small_perimeter_speed: FloatOrPercent::Value(12.0),
        ..small.clone()
    };
    assert_eq!(speeds(&fixed), [100.0, 12.0]);
    // At nothing, half the outer wall's speed.
    let unset = PrintSettings {
        small_perimeter_speed: FloatOrPercent::Value(0.0),
        ..small.clone()
    };
    assert_eq!(speeds(&unset), [100.0, 50.0]);
}

#[test]
fn outer_wall_speeds_leave_the_resonance_band_the_nearer_way() {
    let band = (70.0, 120.0);
    // Above the band and at its top: kept.
    assert_eq!(out_of_resonance(200.0, band, None), 200.0);
    assert_eq!(out_of_resonance(120.0, band, None), 120.0);
    // Its lower half down to the bottom, its upper half up to the top.
    assert_eq!(out_of_resonance(90.0, band, None), 70.0);
    assert_eq!(out_of_resonance(95.0, band, None), 120.0);
    assert_eq!(out_of_resonance(110.0, band, None), 120.0);
    // Below the band: kept.
    assert_eq!(out_of_resonance(50.0, band, None), 50.0);
    // Up to the top only where the hot end melts that much.
    assert_eq!(out_of_resonance(110.0, band, Some(115.0)), 70.0);
    assert_eq!(out_of_resonance(110.0, band, Some(125.0)), 120.0);

    // Through the writer: the outer wall's own lines, on a layer above
    // the first, the inner wall's not.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(0.5, 0.5, 9.0, 1)];
    let islands = [0..2];
    let feeds = |settings: &PrintSettings| -> Vec<(String, f64)> {
        let layer = one_layer(&loops, &islands, &[])[0];
        let layers = [layer, Layer { z: 0.4, ..layer }];
        let (text, _) = print(&layers, settings);
        let second = text.split(";LAYER_CHANGE").last().unwrap().to_owned();
        let (mut kind, mut feed) = (String::new(), 0.0);
        let mut found = Vec::new();
        for line in second.lines() {
            if let Some(name) = line.strip_prefix(";TYPE:") {
                kind = name.to_owned();
            }
            if line.starts_with("G1 ") {
                feed = word(line, 'F').unwrap_or(feed);
                if word(line, 'E').is_some_and(|e| e > 0.0) && word(line, 'X').is_some() {
                    found.push((kind.clone(), feed / 60.0));
                }
            }
        }
        found.dedup();
        found
    };
    let base = PrintSettings {
        outer_wall_speed: 100.0,
        inner_wall_speed: 100.0,
        ..basic()
    };
    let wall_speeds = |settings: &PrintSettings| {
        let found = feeds(settings);
        ["Outer wall", "Inner wall"].map(|kind| {
            found
                .iter()
                .find(|(name, _)| name == kind)
                .map(|(_, speed)| *speed)
                .unwrap()
        })
    };
    assert_eq!(wall_speeds(&base), [100.0, 100.0]);
    let avoiding = PrintSettings {
        resonance_avoidance: Some(band),
        ..base.clone()
    };
    assert_eq!(wall_speeds(&avoiding), [120.0, 100.0]);
    let lower = PrintSettings {
        outer_wall_speed: 80.0,
        ..avoiding
    };
    assert_eq!(wall_speeds(&lower), [70.0, 100.0]);
}

/// The x each wall in `text` starts at, less the island's own: 0 for the
/// outermost of [`wall`]'s squares nested half a millimetre apart.
fn wall_depths(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = (0.0, 0.0);
    let mut extruding = false;
    for line in text.lines().filter(|line| line.starts_with("G1 ")) {
        let to = (
            word(line, 'X').unwrap_or(at.0),
            word(line, 'Y').unwrap_or(at.1),
        );
        let extrudes = word(line, 'E').is_some_and(|e| e > 0.0) && to != at;
        if extrudes && !extruding {
            found.push((at.0.min(at.1) / 0.5).round() as usize);
        }
        // A wall also begins after a move, or a step up to the next layer.
        if to != at || word(line, 'Z').is_some() {
            extruding = extrudes;
        }
        at = to;
    }
    found
}

#[test]
fn the_outer_wall_can_go_between_the_inner_ones() {
    // Four walls nested half a millimetre apart, and three, and two.
    let nest = |count: usize| -> Vec<ExtrusionLoop> {
        (0..count)
            .map(|depth| {
                wall(
                    depth as f64 * 0.5,
                    depth as f64 * 0.5,
                    10.0 - depth as f64,
                    depth,
                )
            })
            .collect()
    };
    let sandwich = PrintSettings {
        wall_order: WallOrder::InnerOuterInner,
        ..basic()
    };
    let second_layer = |loops: &[ExtrusionLoop]| {
        let islands = [0..loops.len()];
        let layer = one_layer(loops, &islands, &[])[0];
        let layers = [layer, Layer { z: 0.4, ..layer }];
        let (text, _) = print(&layers, &sandwich);
        let depths = wall_depths(&text);
        let (first, second) = depths.split_at(loops.len());
        (first.to_vec(), second.to_vec())
    };
    // The first layer goes inner wall first; above it, the walls behind
    // the first inner wall, innermost first, then the outer, then the
    // first inner one.
    assert_eq!(second_layer(&nest(4)), (vec![3, 2, 1, 0], vec![3, 2, 0, 1]));
    assert_eq!(second_layer(&nest(3)), (vec![2, 1, 0], vec![2, 0, 1]));
    // Two walls have no inner one to go first: outer, then inner.
    assert_eq!(second_layer(&nest(2)), (vec![1, 0], vec![0, 1]));
}

/// `offset_layers`: the raised walls go after the flat ones, half a layer
/// up, with the plastic asked for, and what follows is at the layer again.
#[test]
fn raised_walls_go_last_at_their_own_height() {
    let raised = Brick {
        raise: 0.5,
        flow: 1.5,
    };
    let mut loops: Vec<ExtrusionLoop> = (0..4)
        .map(|depth| {
            let in_by = depth as f64 * 0.5;
            wall(in_by, in_by, 10.0 - depth as f64, depth)
        })
        .collect();
    let flat = loops.clone();
    for wall in loops.iter_mut().filter(|wall| wall.depth % 2 == 1) {
        wall.brick = raised;
    }
    let islands = [0..4];
    let fill = [line((3.0, 3.0), (7.0, 3.0), Role::SparseInfill)];
    // How high and with how much each side of a wall, by its place, and the
    // fill are laid.
    let laid = |loops: &[ExtrusionLoop], order: WallOrder| -> (Vec<usize>, Vec<(f64, f64)>) {
        let layer = one_layer(loops, &islands, &fill)[0];
        let layers = [layer, Layer { z: 0.4, ..layer }];
        let settings = PrintSettings {
            wall_order: order,
            ..basic()
        };
        let (text, _) = print(&layers, &settings);
        let depths = wall_depths(&text);
        let (mut z, mut at, mut found) = (0.0, (0.0, 0.0), Vec::new());
        for line in text.lines().filter(|line| line.starts_with("G1 ")) {
            z = word(line, 'Z').unwrap_or(z);
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            let long = (to.0 - at.0).hypot(to.1 - at.1);
            if let Some(e) = word(line, 'E').filter(|e| *e > 0.0 && long > 0.0) {
                found.push((z, e / long));
            }
            at = to;
        }
        (depths[5..9].to_vec(), found[17..].to_vec())
    };
    let near = |a: f64, b: f64| (a - b).abs() < 2e-3;
    let (order, plain) = laid(&flat, WallOrder::InnerOuterInner);
    assert_eq!(order, [3, 2, 0, 1]);
    for (asked, depths) in [
        (WallOrder::InnerOuterInner, [2, 0, 3, 1]),
        (WallOrder::InnerOuter, [2, 0, 3, 1]),
        (WallOrder::OuterInner, [0, 2, 1, 3]),
    ] {
        let (order, found) = laid(&loops, asked);
        assert_eq!(order, depths, "{asked:?}");
        assert_eq!(found.len(), 17);
        for (at, (z, each)) in found.iter().enumerate() {
            let (high, share) = if (8..16).contains(&at) {
                (0.5, 1.5)
            } else {
                (0.4, 1.0)
            };
            let own = plain[at.min(16)].1;
            assert!(near(*z, high), "move {at} at {z}");
            assert!(near(each / own, share), "move {at}: {each} for {own}");
        }
    }
}

/// For each stretch of extrusion in `text`, whether it runs
/// counter-clockwise: the sign of the area its moves enclose.
fn runs_counter_clockwise(text: &str) -> Vec<bool> {
    let (mut at, mut run, mut found) = ((0.0, 0.0), Vec::new(), Vec::new());
    let mut close = |run: &mut Vec<(f64, f64)>| {
        if run.len() >= 3 {
            let area: f64 = (0..run.len())
                .map(|i| {
                    let (a, b) = (run[i], run[(i + 1) % run.len()]);
                    a.0 * b.1 - b.0 * a.1
                })
                .sum();
            found.push(area > 0.0);
        }
        run.clear();
    };
    for line in text.lines().filter(|line| line.starts_with("G1 ")) {
        let to = (
            word(line, 'X').unwrap_or(at.0),
            word(line, 'Y').unwrap_or(at.1),
        );
        if word(line, 'E').is_some_and(|e| e > 0.0) && to != at {
            if run.is_empty() {
                run.push(at);
            }
            run.push(to);
        } else if to != at {
            close(&mut run);
        }
        at = to;
    }
    close(&mut run);
    found
}

#[test]
fn every_wall_is_laid_the_same_way_round() {
    // A part with a hole in it: the wall round the hole is held
    // clockwise, and laid counter-clockwise like the wall round the part.
    let mut hole = wall(3.0, 3.0, 4.0, 0);
    hole.polygon.points.reverse();
    hole.is_hole = true;
    let loops = [wall(0.0, 0.0, 10.0, 0), hole];
    let (text, _) = print(&one_layer(&loops, &[0..2], &[]), &basic());
    assert_eq!(runs_counter_clockwise(&text), [true, true]);
    let same = PrintSettings {
        wall_direction: WallDirection::CounterClockwise,
        ..basic()
    };
    assert_eq!(print(&one_layer(&loops, &[0..2], &[]), &same).0, text);
    let clockwise = PrintSettings {
        wall_direction: WallDirection::Clockwise,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops, &[0..2], &[]), &clockwise);
    assert_eq!(runs_counter_clockwise(&text), [false, false]);

    // A wall marked to turn about over an overhang does, unless the way
    // round is set outright. The wall round the hole is laid first.
    let mut marked = loops.clone();
    marked[1].clockwise = true;
    let (text, _) = print(&one_layer(&marked, &[0..2], &[]), &basic());
    assert_eq!(runs_counter_clockwise(&text), [false, true]);
    let (text, _) = print(&one_layer(&marked, &[0..2], &[]), &same);
    assert_eq!(runs_counter_clockwise(&text), [true, true]);
}

#[test]
fn walls_over_air_are_laid_ahead_of_their_islands_loops() {
    let loops = [
        wall(0.0, 0.0, 10.0, 0),
        wall(0.5, 0.5, 9.0, 1),
        wall(30.0, 0.0, 10.0, 0),
    ];
    let islands = [0..2, 2..3];
    // Given after the fill, and in the second island's case with it.
    let mut over_air = [
        line((2.0, 3.0), (8.0, 3.0), Role::OverhangPerimeter),
        line((8.0, 3.5), (2.0, 3.5), Role::OverhangPerimeter),
    ];
    over_air[1].in_turn = true;
    let fill = [
        line((2.0, 2.0), (8.0, 2.0), Role::SolidInfill),
        over_air[0].clone(),
        over_air[1].clone(),
        line((32.0, 2.0), (38.0, 2.0), Role::SolidInfill),
    ];
    let (text, _) = print(&one_layer(&loops, &islands, &fill), &basic());
    assert_eq!(
        features(&text),
        [
            "Overhang wall",
            "Inner wall",
            "Outer wall",
            "Internal solid infill",
            "Outer wall",
            "Internal solid infill"
        ]
    );
    // In the order given, from the first one's first point.
    let laid: Vec<(f64, f64)> = starts(&text)
        .into_iter()
        .filter(|(feature, _, _)| *feature == "Overhang wall")
        .map(|(_, x, y)| (x, y))
        .collect();
    assert_eq!(laid, [(2.0, 3.0)]);

    let infill_first = PrintSettings {
        infill_first: true,
        first_layer_infill_first: true,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops[..2], &[0..2], &fill[..3]), &infill_first);
    assert_eq!(
        features(&text),
        [
            "Internal solid infill",
            "Overhang wall",
            "Inner wall",
            "Outer wall"
        ]
    );
}

#[test]
fn speeds_follow_role_layer_and_the_melt_limit() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [line((2.0, 2.0), (8.0, 2.0), Role::SparseInfill)];
    let layers = [
        Layer {
            given: None,
            pass: None,
            region: None,
            z: 0.2,
            height: 0.2,
            filament: 0,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &[],
            tower_z: None,
            tower_first: false,
            time_tower: None,
            visits: &[],
            around: &[],
            support: &[],
            support_own: &[],
            support_of: &[],
            support_islands: &[],
            ahead: false,
            loops: &loops,
            islands: &[0..1],
            paths: &fill,
            shelter: &[],
            below: &[],
            held_by: None,
            slabs: false,
            hanging: &[],
            outline: &[],
            landing: None,
        },
        Layer {
            given: None,
            pass: None,
            region: None,
            z: 0.4,
            height: 0.2,
            filament: 0,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &[],
            tower_z: None,
            tower_first: false,
            time_tower: None,
            visits: &[],
            around: &[],
            support: &[],
            support_own: &[],
            support_of: &[],
            support_islands: &[],
            ahead: false,
            loops: &loops,
            islands: &[0..1],
            paths: &fill,
            shelter: &[],
            below: &[],
            held_by: None,
            slabs: false,
            hanging: &[],
            outline: &[],
            landing: None,
        },
    ];
    let feed_of = |text: &str, layer: usize, feature: &str| -> f64 {
        let layer_text = text.split(";LAYER_CHANGE").nth(layer + 1).unwrap();
        let line = layer_text
            .lines()
            .skip_while(|line| *line != format!(";TYPE:{feature}"))
            .find(|l| l.contains(" E"));
        word(line.unwrap(), 'F').unwrap()
    };
    let (text, _) = print(&layers, &basic());
    assert_eq!(
        (
            feed_of(&text, 0, "Outer wall"),
            feed_of(&text, 0, "Sparse infill")
        ),
        (1800.0, 3600.0)
    );
    assert_eq!(
        (
            feed_of(&text, 1, "Outer wall"),
            feed_of(&text, 1, "Sparse infill")
        ),
        (3600.0, 6000.0)
    );

    // 4 mm³/s through a 0.45 x 0.2 line is about 47.5 mm/s.
    let limited = PrintSettings {
        filament_max_volumetric_speed: 4.0,
        ..basic()
    };
    let (text, _) = print(&layers, &limited);
    let expected = (4.0 / flow().mm3_per_mm() * 60.0).round();
    assert_eq!(feed_of(&text, 1, "Sparse infill"), expected);
    assert_eq!(feed_of(&text, 0, "Outer wall"), 1800.0);

    // Nor faster than the filament is ever printed, the first layer neither.
    let capped = PrintSettings {
        fastest: 25.0,
        ..basic()
    };
    let (text, _) = print(&layers, &capped);
    for (layer, feature) in [(0, "Outer wall"), (1, "Outer wall"), (1, "Sparse infill")] {
        assert_eq!(feed_of(&text, layer, feature), 1500.0);
    }

    // The limit goes by what the line lays with its flow ratios, as the
    // reference holds it (GCode.cpp `_extrude`, `_mm3_per_mm`).
    let ratioed = PrintSettings {
        filament_flow_ratio: 0.98,
        print_flow_ratio: 0.9,
        ..limited
    };
    let (text, _) = print(&layers, &ratioed);
    let expected = (4.0 / (flow().mm3_per_mm() * 0.98 * 0.9) * 60.0).round();
    assert_eq!(feed_of(&text, 1, "Sparse infill"), expected);
}

#[test]
fn temperatures_change_after_the_first_layer() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let layer = |z| Layer {
        given: None,
        pass: None,
        region: None,
        z,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops: &loops,
        islands: &[0..1],
        paths: &[],
        shelter: &[],
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let settings = PrintSettings {
        nozzle_temperature: 210.0,
        nozzle_temperature_initial_layer: 220.0,
        bed_temperature: Some(55.0),
        bed_temperature_initial_layer: Some(60.0),
        filament_density: Some(1.24),
        ..basic()
    };
    let (text, summary) = print(&[layer(0.2), layer(0.4), layer(0.6)], &settings);
    let commands: Vec<&str> = text.lines().filter(|line| line.starts_with('M')).collect();
    assert_eq!(
        commands,
        [
            "M140 S60",
            "M104 S220",
            "M190 S60",
            "M109 S220",
            "M83 ; use relative distances for extrusion",
            "M106 S0",
            // The fan for the second layer is set just ahead of it.
            "M106 S255",
            "M104 S210",
            "M140 S55 ; set bed temperature",
            "M106 S0",
            "M104 S0",
            "M140 S0",
            "M84",
        ]
    );
    let grams = summary.filament_mm3 / 1000.0 * 1.24;
    assert!(text.contains(&format!("; filament used [g] = {grams:.2}")));

    // With no bed type known, the bed is left alone.
    let (text, _) = print(&[layer(0.2)], &basic());
    assert!(!text.contains("M190") && text.contains("M104 S200"));

    // The same bed above the first layer: nothing more is written, but
    // for Klipper, where the start macro heats the bed and the writer has
    // none on record, the line is (GCode.cpp `_do_export`).
    let same = PrintSettings {
        bed_temperature: Some(60.0),
        ..settings.clone()
    };
    let beds = |settings: &PrintSettings| -> Vec<String> {
        let (text, _) = print(&[layer(0.2), layer(0.4)], settings);
        text.lines()
            .filter(|line| line.starts_with("M140 S60 ;"))
            .map(str::to_owned)
            .collect()
    };
    assert!(beds(&same).is_empty());
    let klipper = PrintSettings {
        klipper: true,
        acceleration_form: AccelerationForm::Klipper,
        ..same.clone()
    };
    assert_eq!(beds(&klipper), ["M140 S60 ; set bed temperature"]);
}

#[test]
fn fill_lines_are_taken_nearest_end_first() {
    // Rows given in an order that would zigzag across the part.
    let fill = [
        line((0.0, 0.0), (10.0, 0.0), Role::SolidInfill),
        line((0.0, 2.0), (10.0, 2.0), Role::SolidInfill),
        line((0.0, 1.0), (10.0, 1.0), Role::SolidInfill),
    ];
    let (text, summary) = print(&one_layer(&[], &[], &fill), &basic());
    let rows: Vec<f64> = moves(&text)
        .filter(|l| l.contains(" E"))
        .filter_map(|line| word(line, 'Y'))
        .collect();
    assert_eq!(rows, [0.0, 1.0, 2.0]);
    // Each row starts where the last one ended: two 1 mm hops, no retraction but the last.
    assert!((summary.travel_mm - 2.0).abs() < 1e-9);
    assert_eq!(summary.retractions, 1);
    assert_eq!(print(&one_layer(&[], &[], &fill), &basic()).0, text);
}

#[test]
fn moves_inside_the_shelter_can_skip_retraction() {
    // Two fill lines 6 mm apart, far over the 2 mm minimum.
    let fill = [
        line((1.0, 1.0), (9.0, 1.0), Role::SparseInfill),
        line((9.0, 7.0), (1.0, 7.0), Role::SparseInfill),
    ];
    let block = Polygon {
        points: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
    };
    let area = [ExPolygon {
        contour: block,
        holes: Vec::new(),
    }];
    let layer = [Layer {
        given: None,
        pass: None,
        region: None,
        z: 0.2,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops: &[],
        islands: &[],
        paths: &fill,
        shelter: &area,
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    }];

    let plain = basic();
    assert_eq!(print(&layer, &plain).1.retractions, 2);
    let reduced = PrintSettings {
        reduce_infill_retraction: true,
        ..basic()
    };
    let (text, summary) = print(&layer, &reduced);
    assert_eq!(summary.retractions, 1);
    assert!(!text.contains("Z0.600"));

    // On the way to a wall it retracts whatever it crosses: a wall that is
    // no loop, down the middle of a thin part.
    let wall: Vec<ExtrusionPath> = (fill.iter())
        .map(|path| ExtrusionPath {
            role: Role::Perimeter,
            ..path.clone()
        })
        .collect();
    let thin = [Layer {
        paths: &wall,
        ..layer[0]
    }];
    assert_eq!(print(&thin, &reduced).1.retractions, 2);

    // The same move with a hole in the way retracts as usual.
    let mut gap = Polygon {
        points: [(8.0, 3.0), (10.0, 3.0), (10.0, 5.0), (8.0, 5.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
    };
    gap.points.reverse();
    let holed = [ExPolygon {
        contour: area[0].contour.clone(),
        holes: vec![gap],
    }];
    let layer = [Layer {
        shelter: &holed,
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
        ..layer[0]
    }];
    assert_eq!(print(&layer, &reduced).1.retractions, 2);
}

/// Where each feature's first line starts, in the order printed.
fn starts(text: &str) -> Vec<(&str, f64, f64)> {
    let (mut at, mut found) = ((0.0, 0.0), Vec::new());
    let mut pending = None;
    for line in text.lines() {
        if let Some(kind) = line.strip_prefix(";TYPE:") {
            pending = Some(kind);
        } else if line.starts_with("G1 ") {
            let before = at;
            at = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if word(line, 'E').is_some_and(|e| e > 0.0)
                && at != before
                && let Some(kind) = pending.take()
            {
                found.push((kind, before.0, before.1));
            }
        }
    }
    found
}

#[test]
fn an_island_is_finished_before_the_next_is_begun() {
    // Two squares 30 mm apart, each with a wall, a gap line and fill.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(30.0, 0.0, 10.0, 0)];
    let fill = [
        line((2.0, 3.0), (8.0, 3.0), Role::GapFill),
        line((32.0, 3.0), (38.0, 3.0), Role::GapFill),
        line((2.0, 5.0), (8.0, 5.0), Role::SolidInfill),
        line((32.0, 5.0), (38.0, 5.0), Role::SolidInfill),
    ];
    let (text, _) = print(&one_layer(&loops, &[0..1, 1..2], &fill), &basic());
    let order: Vec<(&str, bool)> = starts(&text)
        .into_iter()
        .map(|(kind, x, _)| (kind, x > 20.0))
        .collect();
    assert_eq!(
        order,
        [
            ("Outer wall", false),
            ("Gap infill", false),
            ("Internal solid infill", false),
            ("Outer wall", true),
            ("Gap infill", true),
            ("Internal solid infill", true),
        ]
    );

    // With the fill first, it still goes island by island.
    let first = PrintSettings {
        infill_first: true,
        first_layer_infill_first: true,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops, &[0..1, 1..2], &fill), &first);
    let sides: Vec<bool> = starts(&text)
        .into_iter()
        .map(|(_, x, _)| x > 20.0)
        .collect();
    assert_eq!(sides, [false, false, false, true, true, true]);

    // A thin part's wall that is not a loop goes with the walls, after
    // the loops, whichever of walls and fill comes first.
    let with_thin = [
        line((2.0, 7.0), (8.0, 7.0), Role::ExternalPerimeter),
        fill[0].clone(),
        fill[2].clone(),
    ];
    for (settings, expected) in [
        (
            basic(),
            [
                "Outer wall",
                "Outer wall",
                "Gap infill",
                "Internal solid infill",
            ],
        ),
        (
            first,
            [
                "Gap infill",
                "Internal solid infill",
                "Outer wall",
                "Outer wall",
            ],
        ),
    ] {
        let (text, _) = print(&one_layer(&loops[..1], &[0..1], &with_thin), &settings);
        let kinds: Vec<&str> = starts(&text).into_iter().map(|(kind, ..)| kind).collect();
        // The loop and the line share a heading where one follows the other.
        let mut wanted = expected.to_vec();
        wanted.dedup();
        assert_eq!(kinds, wanted);
    }
}

#[test]
fn lines_laid_in_turn_keep_their_order_and_direction() {
    // Three rows, given bottom, top, middle, each from left to right.
    let rows = |in_turn: bool| {
        [1.0, 9.0, 5.0].map(|y| ExtrusionPath {
            in_turn: in_turn && y != 1.0,
            part: 0,
            ..line((1.0, y), (9.0, y), Role::TopSolidInfill)
        })
    };
    // (where each row starts, and its height)
    let laid = |fill: &[ExtrusionPath]| -> Vec<(f64, f64)> {
        let (text, _) = print(&one_layer(&[], &[], fill), &basic());
        let mut at = (0.0, 0.0);
        let mut found = Vec::new();
        for line in moves(&text) {
            let before = at;
            at = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if word(line, 'E').is_some_and(|e| e > 0.0) && at != before {
                found.push((before.0, before.1));
            }
        }
        found
    };
    // Free, the nearest end is taken each time: up the rows, to and fro.
    assert_eq!(laid(&rows(false)), [(1.0, 1.0), (9.0, 5.0), (1.0, 9.0)]);
    // In turn, they go down as given.
    assert_eq!(laid(&rows(true)), [(1.0, 1.0), (1.0, 9.0), (1.0, 5.0)]);

    // A run goes to the island its first line lies in, all of it.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(30.0, 0.0, 10.0, 0)];
    let mut fill = rows(true).to_vec();
    fill[2].points = vec![Point2::from_mm(32.0, 5.0), Point2::from_mm(38.0, 5.0)];
    let layer = one_layer(&loops, &[0..1, 1..2], &fill);
    assert_eq!(homes(&layer[0]), [0, 0, 0]);
    fill[2].in_turn = false;
    let layer = one_layer(&loops, &[0..1, 1..2], &fill);
    assert_eq!(homes(&layer[0]), [0, 0, 1]);
}

#[test]
fn a_grids_lines_are_reordered_but_not_turned() {
    // (where each line starts, in the order laid)
    let laid = |fill: &[ExtrusionPath]| -> Vec<(f64, f64)> {
        let (text, _) = print(&one_layer(&[], &[], fill), &basic());
        let mut at = (0.0, 0.0);
        let mut found = Vec::new();
        for line in moves(&text) {
            let before = at;
            at = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if word(line, 'E').is_some_and(|e| e > 0.0) && at != before {
                found.push((before.0, before.1));
            }
        }
        found
    };
    // Three rows of one grid area, each from left to right, given
    // bottom, top, middle: taken nearest first, but each from its left
    // end (Fill.cpp `params.can_reverse = false` for a grid).
    let grid = ExtrusionPath::KEPT_WAY | 1;
    let rows = [1.0, 9.0, 5.0].map(|y| ExtrusionPath {
        part: grid,
        ..line((1.0, y), (9.0, y), Role::SparseInfill)
    });
    assert_eq!(laid(&rows), [(1.0, 1.0), (1.0, 5.0), (1.0, 9.0)]);
    // Coming from the right, the nozzle still goes to the left end of each
    // (changed from the right end, when an area was taken whole and could
    // be begun at its far end): the reference hands each line on by itself
    // (GCode.cpp `Region::append`), and none of a grid's may be turned.
    let fill = [
        ExtrusionPath {
            part: 2,
            ..line((20.0, 3.0), (12.0, 3.0), Role::SolidInfill)
        },
        ExtrusionPath {
            part: grid,
            ..line((1.0, 1.0), (9.0, 1.0), Role::SparseInfill)
        },
        ExtrusionPath {
            part: grid,
            ..line((1.0, 3.0), (9.0, 3.0), Role::SparseInfill)
        },
    ];
    let starts = laid(&fill);
    assert!(
        starts.contains(&(1.0, 1.0)) && starts.contains(&(1.0, 3.0)),
        "{starts:?}"
    );
    let single = [fill[0].clone(), fill[2].clone()];
    assert!(laid(&single).contains(&(1.0, 3.0)));
}

#[test]
fn an_areas_own_gap_fill_is_chained_with_its_lines() {
    // Two bottom lines far apart and, given after them, a gap line of the
    // same area beside the first: it is laid between the two, where it
    // lies, not after both (FillBase.cpp `_create_gap_fill` puts it in the
    // area's collection, which is chained whole).
    let area = [1.0, 30.0].map(|x| ExtrusionPath {
        part: 1,
        ..line((x, 1.0), (x, 9.0), Role::BottomSurface)
    });
    let gap = ExtrusionPath {
        part: 1,
        ..line((2.0, 9.5), (2.0, 1.5), Role::GapFill)
    };
    let fill = [area[0].clone(), area[1].clone(), gap.clone()];
    let (text, _) = print(&one_layer(&[], &[], &fill), &basic());
    assert_eq!(
        features(&text),
        ["Bottom surface", "Gap infill", "Bottom surface"]
    );
    // Of another area (laid in turn, and so a part of its own) it is
    // ordered as an area by itself: after the two lines it is given after.
    let apart = [
        area[0].clone(),
        ExtrusionPath {
            in_turn: true,
            ..area[1].clone()
        },
        ExtrusionPath {
            part: 2,
            ..gap.clone()
        },
    ];
    let (text, _) = print(&one_layer(&[], &[], &apart), &basic());
    assert_eq!(features(&text), ["Bottom surface", "Gap infill"]);
    // A gap line put among the lines of an area laid in turn
    // (`insert_gap_fill`) stays where it was put, and the area's lines
    // after it stay in the area: laid in the order given, as one area:
    // the line after the gap line is not turned as a line by itself.
    let far = |x: f64, role: Role, in_turn: bool| ExtrusionPath {
        part: 1,
        in_turn,
        ..line((x, 1.0), (x, 9.0), role)
    };
    let among = [
        far(50.0, Role::BottomSurface, false),
        far(51.0, Role::GapFill, true),
        far(1.0, Role::BottomSurface, true),
    ];
    let (text, _) = print(&one_layer(&[], &[], &among), &basic());
    assert_eq!(
        features(&text),
        ["Bottom surface", "Gap infill", "Bottom surface"]
    );
    // Each laid the way it was given, the last line too: from y 1 to 9.
    let ends: Vec<(f64, f64)> = moves(&text)
        .filter(|line| word(line, 'E').is_some_and(|e| e > 0.0))
        .filter_map(|line| Some((word(line, 'X')?, word(line, 'Y')?)))
        .collect();
    assert_eq!(ends, [(50.0, 9.0), (51.0, 9.0), (1.0, 9.0)]);
}

#[test]
fn fill_is_chained_line_by_line_whatever_its_area_and_kind() {
    // Three areas in a row: top fill on the left and on the right, solid
    // fill between them, two lines each. Given kind by kind.
    let area = |x: f64, role: Role, part: u32| {
        [1.0, 2.0].map(|y| ExtrusionPath {
            part,
            ..line((x, y), (x + 5.0, y), role)
        })
    };
    let fill: Vec<ExtrusionPath> = [
        area(0.0, Role::TopSolidInfill, 1),
        area(20.0, Role::TopSolidInfill, 2),
        area(10.0, Role::SolidInfill, 3),
    ]
    .concat();
    let (text, _) = print(&one_layer(&[], &[], &fill), &basic());
    // Left to right and back again: the ends of lines of neighbouring areas
    // lie 5 mm apart and those of one area 1 mm, so the lines of an area go
    // together here, and the solid area in its place between the two tops.
    let xs: Vec<f64> = moves(&text)
        .filter(|line| word(line, 'E').is_some_and(|e| e > 0.0))
        .filter_map(|line| word(line, 'X'))
        .map(|x| (x / 10.0).floor())
        .collect();
    assert_eq!(xs, [0.0, 0.0, 1.0, 1.0, 2.0, 2.0]);
    assert_eq!(
        features(&text),
        ["Top surface", "Internal solid infill", "Top surface"]
    );

    // A line of gap fill between walls is an area of its own, chained
    // with the rest, though it is given after them: it goes between the
    // solid area and the top on the right, where it lies (changed from
    // after all the fill, as given, when it was ordered apart from it).
    let gap = line((16.0, 2.0), (18.0, 2.0), Role::GapFill);
    let mut with_gaps = fill.clone();
    with_gaps.push(gap.clone());
    let (text, _) = print(&one_layer(&[], &[], &with_gaps), &basic());
    assert_eq!(
        features(&text),
        [
            "Top surface",
            "Internal solid infill",
            "Gap infill",
            "Top surface"
        ]
    );
    // An area is left and come back to where that travels less: two rows,
    // each half of one area and half of the next. (Changed from an area at
    // a time, where the nozzle went back over the first row.)
    let rows = [
        (0.0, 1.0, Role::TopSolidInfill, 1),
        (0.0, 9.0, Role::TopSolidInfill, 1),
        (6.0, 1.0, Role::SolidInfill, 2),
        (6.0, 9.0, Role::SolidInfill, 2),
    ]
    .map(|(x, y, role, part)| ExtrusionPath {
        part,
        ..line((x, y), (x + 5.0, y), role)
    });
    let (text, _) = print(&one_layer(&[], &[], &rows), &basic());
    assert_eq!(
        features(&text),
        ["Top surface", "Internal solid infill", "Top surface"]
    );
    // Other lines that are no part of an area keep to their kind.
    let mut with_bridge = fill;
    with_bridge.push(ExtrusionPath {
        role: Role::BridgeInfill,
        ..gap
    });
    let (text, _) = print(&one_layer(&[], &[], &with_bridge), &basic());
    assert_eq!(features(&text)[3], "Bridge");
}

#[test]
fn fill_goes_with_the_smallest_island_that_holds_it() {
    // A small square standing in the hole of a large one, and a line
    // outside both.
    let mut hole = wall(10.0, 10.0, 20.0, 0);
    hole.polygon.points.reverse();
    hole.is_hole = true;
    let loops = [wall(0.0, 0.0, 40.0, 0), hole, wall(15.0, 15.0, 10.0, 0)];
    let fill = [
        line((17.0, 20.0), (23.0, 20.0), Role::SolidInfill),
        line((2.0, 5.0), (38.0, 5.0), Role::SolidInfill),
        line((50.0, 5.0), (60.0, 5.0), Role::SolidInfill),
    ];
    let layer = one_layer(&loops, &[0..2, 2..3], &fill);
    assert_eq!(homes(&layer[0]), [1, 0, 2]);
}

#[test]
fn walls_are_laid_from_the_inside_out_each_next_to_its_neighbour() {
    // Two walls round a square and two round the hole in it.
    let ring = |x: f64, side: f64, depth: usize, is_hole: bool| {
        let mut wall = wall(x, x, side, depth);
        if is_hole {
            wall.polygon.points.reverse();
            wall.is_hole = true;
        }
        wall
    };
    let loops = [
        ring(0.0, 40.0, 0, false),
        ring(15.0, 10.0, 0, true),
        ring(0.5, 39.0, 1, false),
        ring(14.5, 11.0, 1, true),
    ];
    let order = |walls: &[ExtrusionLoop], nozzle: Option<Point2>, outward: bool| {
        let begun: Vec<Point2> = walls.iter().map(|wall| wall.polygon.points[0]).collect();
        nested(walls, &begun, nozzle, outward, false)
    };
    // The hole's inner wall and then its outer, and the same for the
    // outline: never the two inner walls one after the other.
    assert_eq!(order(&loops, None, true), [3, 1, 2, 0]);
    // A second hole is finished before the outline is begun.
    let more = [
        loops.to_vec(),
        vec![ring(30.0, 4.0, 0, true), ring(29.5, 5.0, 1, true)],
    ]
    .concat();
    assert_eq!(order(&more, None, true), [3, 1, 5, 4, 2, 0]);
    // The hole nearer the nozzle goes first; and where the order is turned
    // about afterwards, the one nearer the outline's start goes last, to be
    // laid first (the outline's walls start at their corner by the origin).
    let far = Some(Point2::from_mm(40.0, 40.0));
    assert_eq!(order(&more, far, true), [5, 4, 3, 1, 2, 0]);
    assert_eq!(order(&more, far, false), [5, 4, 3, 1, 2, 0]);
    // A wall with nothing round it is still laid.
    assert_eq!(order(&loops[1..2], None, true), [0]);

    let (text, _) = print(&one_layer(&loops, &[0..4], &[]), &basic());
    assert_eq!(
        features(&text),
        ["Inner wall", "Outer wall", "Inner wall", "Outer wall"]
    );
    let outer_first = PrintSettings {
        wall_order: WallOrder::OuterInner,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops, &[0..4], &[]), &outer_first);
    assert_eq!(
        features(&text),
        ["Outer wall", "Inner wall", "Outer wall", "Inner wall"]
    );
}

#[test]
fn a_move_off_an_overhanging_wall_retracts_even_in_the_shelter() {
    let block = Polygon {
        points: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
    };
    let area = [ExPolygon {
        contour: block,
        holes: Vec::new(),
    }];
    let reduced = PrintSettings {
        reduce_infill_retraction: true,
        ..basic()
    };
    let count = |first: Role| {
        let fill = [
            line((1.0, 1.0), (9.0, 1.0), first),
            line((9.0, 7.0), (1.0, 7.0), Role::SparseInfill),
        ];
        let layer = [Layer {
            shelter: &area,
            ..one_layer(&[], &[], &fill)[0]
        }];
        print(&layer, &reduced).1.retractions
    };
    assert_eq!(count(Role::SolidInfill), 1);
    assert_eq!(count(Role::OverhangPerimeter), 2);
}

/// A wall and one fill line on each of `count` layers, 0.2 mm apart.
fn printed(count: usize, settings: &PrintSettings) -> String {
    printed_with_summary(count, settings).0
}

fn printed_with_summary(count: usize, settings: &PrintSettings) -> (String, Summary) {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [line((2.0, 2.0), (8.0, 2.0), Role::SparseInfill)];
    let layers: Vec<Layer<'_>> = (0..count)
        .map(|index| Layer {
            given: None,
            pass: None,
            region: None,
            z: 0.2 * (index + 1) as f64,
            height: 0.2,
            filament: 0,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &[],
            tower_z: None,
            tower_first: false,
            time_tower: None,
            visits: &[],
            around: &[],
            support: &[],
            support_own: &[],
            support_of: &[],
            support_islands: &[],
            ahead: false,
            loops: &loops,
            islands: &[0..1],
            paths: &fill,
            shelter: &[],
            below: &[],
            held_by: None,
            slabs: false,
            hanging: &[],
            outline: &[],
            landing: None,
        })
        .collect();
    print(&layers, settings)
}

/// What each move of a file feeds, with where it goes, whichever way the
/// file counts the filament.
fn fed(text: &str) -> Vec<(String, f64)> {
    let (mut at, mut absolute) = (0.0, false);
    let mut out = Vec::new();
    for line in text.lines() {
        match line.split_whitespace().next() {
            Some("M82") => absolute = true,
            Some("M83") => absolute = false,
            Some("G92") => at = word(line, 'E').unwrap_or(at),
            Some("G1" | "G2" | "G3") => {
                let Some(e) = word(line, 'E') else { continue };
                let by = if absolute { e - at } else { e };
                at = if absolute { e } else { at + e };
                let to = line
                    .split_whitespace()
                    .filter(|word| !word.starts_with('E'));
                out.push((to.collect::<Vec<_>>().join(" "), (by * 1e5).round() / 1e5));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn absolute_extrusion_feeds_what_relative_does() {
    let start = [("start", "G28\nM83\nG1 E5 F300"), ("before", "G92 E0")];
    let relative = profile(&start);
    let absolute = PrintSettings {
        absolute_e: true,
        ..relative.clone()
    };
    let (one, as_one) = printed_with_summary(3, &relative);
    let (other, as_other) = printed_with_summary(3, &absolute);
    assert!(one.contains("\nM83 ; use relative distances for extrusion\n"));
    assert!(other.contains("\nM82 ; use absolute distances for extrusion\nG92 E0\n"));
    assert!(!other.contains("TEMPLATE"));
    // The template's own line as it is written; the count goes up along
    // the wall and starts again once the filament is pulled back.
    assert!(other.contains("\nG1 E5 F300\n"));
    assert_eq!(fed(&one), fed(&other));
    let counted: Vec<f64> = (other.lines())
        .filter(|line| line.starts_with("G1 X"))
        .filter_map(|line| word(line, 'E'))
        .collect();
    // The four sides of the first wall.
    assert!(
        counted[..4].windows(2).all(|pair| pair[1] > pair[0] + 0.1),
        "{counted:?}"
    );
    let mut lines = other.lines();
    while let Some(line) = lines.next() {
        let pulled = line.starts_with("G1 E") && word(line, 'E').is_some_and(|e| e <= 0.0);
        assert!(!pulled || lines.next() == Some("G92 E0"), "{line}");
    }
    // And takes as long.
    assert_eq!(as_one.seconds, as_other.seconds);
    assert_eq!(as_one.retractions, as_other.retractions);
}

#[test]
fn a_travel_off_an_outer_wall_is_retracted_however_short_where_asked() {
    let retracted = |after_wall| {
        let settings = PrintSettings {
            retraction_length: 0.8,
            retraction_minimum_travel: 50.0,
            retract_after_outer_wall: after_wall,
            ..basic()
        };
        printed_with_summary(3, &settings).1.retractions
    };
    // The one at the end alone; and then the one off each wall as well.
    assert_eq!(retracted(true), retracted(false) + 3);
}

#[test]
fn a_travel_off_a_wall_over_support_is_retracted_as_off_an_outer_wall() {
    // Two walls 10 mm across, 5 mm apart, with nothing under either on the
    // second layer but supports.
    let walls = [wall(0.0, 0.0, 10.0, 0), wall(15.0, 0.0, 10.0, 0)];
    let elsewhere = [ExPolygon {
        contour: wall(80.0, 80.0, 5.0, 0).polygon,
        holes: Vec::new(),
    }];
    let landing = Landing::Everywhere;
    let retracted = |after_wall: bool| {
        let settings = PrintSettings {
            over_support_surfaces: true,
            retraction_length: 0.8,
            retraction_minimum_travel: 50.0,
            retract_after_outer_wall: after_wall,
            ..overhanging()
        };
        let layers: Vec<Layer> = (0..2)
            .map(|index| Layer {
                z: 0.2 * f64::from(index + 1),
                below: if index == 0 { &[] } else { &elsewhere },
                held_by: None,
                slabs: false,
                hanging: &[],
                outline: &[],
                landing: Some(&landing),
                ..one_layer(&walls, &[0..1, 1..2], &[])[0]
            })
            .collect();
        let (text, summary) = print(&layers, &settings);
        assert!(text.contains(";TYPE:Wall over support"), "{text}");
        assert!(!text.contains(";TYPE:Overhang wall"), "{text}");
        summary.retractions
    };
    // Off each wall but the last, after which the filament is pulled back
    // either way.
    assert_eq!(retracted(true), retracted(false) + 3);
}

#[test]
fn a_change_of_line_runs_the_printers_filaments_and_processs_own_gcode() {
    let settings = PrintSettings {
        default_acceleration: 1000.0,
        role_gcode: [
            Some("; from {last_extrusion_role} to {extrusion_role}".into()),
            Some("; layer {layer_num} at {layer_z}".into()),
            Some("M204 S77".into()),
        ],
        ..basic()
    };
    let text = printed(2, &settings);
    let said: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("; from "))
        .collect();
    assert_eq!(
        said,
        [
            "; from Mixed to ExternalPerimeter",
            "; from ExternalPerimeter to InternalInfill",
            "; from InternalInfill to ExternalPerimeter",
            "; from ExternalPerimeter to InternalInfill",
        ]
    );
    // One after another, before the line is named; and an acceleration of
    // theirs holds for that path and not the next.
    assert!(text.contains(
        "; from ExternalPerimeter to InternalInfill\n; layer 2 at 0.4\nM204 S77\n;TYPE:Sparse infill\n"
    ));
    let sets = |line: &&str| line.starts_with("M204");
    let set: Vec<&str> = text.lines().filter(sets).collect();
    let theirs = set.iter().filter(|line| **line == "M204 S77").count();
    assert_eq!(theirs, 4, "{set:?}");
    assert!(
        set.windows(2)
            .all(|pair| pair[0] != "M204 S77" || pair[1] != "M204 S77"),
        "{set:?}"
    );
}

#[test]
fn the_file_starts_and_says_what_the_printer_asks() {
    let usual = PrintSettings {
        config: vec![("layer_height".into(), "0.2".into())],
        ..profile(&[("start", "G28")])
    };
    let text = printed(3, &usual);
    assert!(text.contains("\nM73 P100 R0\n") && text.contains("; layer_height = 0.2\n"));
    let bare = PrintSettings {
        file_start_gcode: Some("; for {total_layer_count} layers".into()),
        progress: false,
        config_block: false,
        ..usual
    };
    let text = printed(3, &bare);
    assert!(text.starts_with("; for 3 layers\n; HEADER_BLOCK_START\n"));
    assert!(!text.contains("M73") && !text.contains("CONFIG_BLOCK"));
    assert!(text.contains("; total layers count = 3"));
}

#[test]
fn figures_known_only_at_the_end_are_filled_in() {
    let settings = PrintSettings {
        file_start_gcode: Some(
            ";TIME:{print_time_total_sec} {print_time_hour}:{print_time_minute}:{print_time_sec} \
             {print_time}\n;Filament used:{used_filament_length}m {used_filament}m {total_weight}g"
                .into(),
        ),
        filament_density: Some(1.24),
        ..profile(&[("start", "G28\nM117 {print_time}")])
    };
    let (text, summary) = printed_with_summary(40, &settings);
    let seconds = summary.seconds;
    let (minutes, rest) = (seconds as u64 / 60, seconds as u64 % 60);
    let length: f64 = (text.lines())
        .find_map(|line| line.strip_prefix("; filament used [mm] = "))
        .unwrap()
        .parse()
        .unwrap();
    let grams: f64 = length * std::f64::consts::PI * 0.875 * 0.875 / 1000.0 * 1.24;
    let said = short_time([0, 0, minutes, rest]);
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        format!(";TIME:{seconds:.2} 0:{minutes}:{rest} {said}")
    );
    let metres = length / 1000.0;
    assert_eq!(
        lines.next().unwrap(),
        format!(";Filament used:{metres:.2}m {metres:.2}m {grams:.2}g")
    );
    assert!(text.contains(&format!("\nM117 {said}\n")));
    assert!(!text.contains("_LATE_"));
    assert_eq!(short_time([0, 1, 59, 30]), "2h0m");
    assert_eq!(short_time([0, 23, 59, 31]), "1d0h0m");
    // One that is not worked out here is refused, not left blank.
    let costs = PrintSettings {
        file_start_gcode: Some("; {total_cost}".into()),
        ..basic()
    };
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let refused = write(&mut Vec::new(), &one_layer(&loops, &[0..1], &[]), &costs);
    assert!(refused.unwrap_err().to_string().contains("total_cost"));
}

#[test]
fn a_change_of_rate_is_smoothed_and_its_time_counts_towards_the_cooling() {
    // A slow outer wall and a fast inner one beside it, three layers.
    let loops = [wall(0.0, 0.0, 30.0, 0), wall(0.5, 0.5, 29.0, 1)];
    let islands: [Range<usize>; 1] = [0..2];
    let layer = |z: f64| {
        let [mut layer] = one_layer(&loops, &islands, &[]);
        layer.z = z;
        layer
    };
    let layers = [layer(0.2), layer(0.4), layer(0.6)];
    let plain = PrintSettings {
        outer_wall_speed: 30.0,
        inner_wall_speed: 200.0,
        ..basic()
    };
    let smooth = PrintSettings {
        rate_smoothing: Some(RateSmoothing {
            slope: 20.0,
            piece: 2.0,
            outer_only: false,
        }),
        ..plain.clone()
    };
    let (rough, before) = print(&layers, &plain);
    let (text, after) = print(&layers, &smooth);
    assert!(!text.contains("_RATE"), "a mark was left in the file");
    let moves = |text: &str| text.lines().filter(|line| line.starts_with("G1 X")).count();
    assert!(moves(&text) > moves(&rough) + 20);
    // As much plastic, and longer about it.
    let total = |text: &str| -> f64 { fed(text).iter().map(|(_, by)| by).sum() };
    assert!((total(&rough) - total(&text)).abs() < 1e-9);
    assert!(after.seconds > before.seconds + 0.5);

    // Layers slowed to 12 s take 12 s, the smoothing included: speeds are
    // whole mm/s once smoothed, which moves it by a little.
    let cooled = PrintSettings {
        slow_down_for_layer_cooling: true,
        slow_down_layer_time: 12.0,
        slow_down_min_speed: 5.0,
        ..smooth
    };
    let (_, summary) = print(&layers, &cooled);
    assert_eq!(summary.slowed_layers, 3);
    assert!(
        (summary.seconds - 36.0).abs() < 1.0,
        "{} s",
        summary.seconds
    );
}

#[test]
fn layer_times_are_evened_out_over_the_whole_print() {
    let small = [wall(0.0, 0.0, 10.0, 1)];
    let large = [wall(0.0, 0.0, 40.0, 1)];
    let layers: Vec<Layer<'_>> = (0..6)
        .map(|index| {
            let loops = if index == 3 { &large } else { &small };
            let [mut layer] = one_layer(loops, &[0..1], &[]);
            layer.z = 0.2 * (index + 1) as f64;
            layer
        })
        .collect();
    let plain = PrintSettings {
        inner_wall_speed: 50.0,
        ..profile(&[("layer", ";layer {layer_num}")])
    };
    let even = PrintSettings {
        layer_times: Some(LayerTimes {
            mode: LayerTimeMode::SpeedUpAll,
            variation: 0.25,
            speedup: 1.0,
            slowdown: 2.0,
            increase: 0.2,
        }),
        slow_down_layers: 0,
        ..plain.clone()
    };
    let (rough, before) = print(&layers, &plain);
    let (text, after) = print(&layers, &even);
    let said: Vec<&str> = (text.lines())
        .filter(|line| line.starts_with("; LAYER_TIME_SPEED_SMOOTH mode=speed_up_all"))
        .collect();
    assert_eq!(said.len(), 6, "{said:?}");
    let sped = |line: &str| line.contains("factor=2.000");
    assert_eq!(said.iter().filter(|line| sped(line)).count(), 1);
    assert!(sped(said[3]), "{said:?}");
    // 160 mm of wall at 100 mm/s rather than 50, and nothing else.
    let shorter = before.seconds - after.seconds;
    assert!((shorter - 1.6).abs() < 0.05, "{shorter} s");
    let bare = |text: &str| -> Vec<String> {
        (text.lines())
            .filter(|line| !line.starts_with("; ") && !line.starts_with("M73"))
            .map(|line| line.split(" F").next().unwrap().to_owned())
            .collect()
    };
    assert_eq!(bare(&rough), bare(&text));
}

fn profile(templates: &[(&str, &str)]) -> PrintSettings {
    let mut settings = PrintSettings {
        retract_when_changing_layer: true,
        ..basic()
    };
    for (name, text) in templates {
        let slot = match *name {
            "start" => &mut settings.machine_start_gcode,
            "end" => &mut settings.machine_end_gcode,
            "before" => &mut settings.before_layer_change_gcode,
            "after" => &mut settings.layer_change_gcode,
            "filament_start" => &mut settings.filament_start_gcode,
            _ => &mut settings.filament_end_gcode,
        };
        *slot = Some((*text).to_owned());
    }
    settings
}

#[test]
fn the_profiles_templates_replace_the_generic_preamble() {
    let mut settings = profile(&[
        (
            "start",
            "PRINT_START TOTAL={total_layer_count}\nG1 X185 E15 F360",
        ),
        ("filament_start", "; filament start"),
        ("before", ";BEFORE [layer_z]\nG92 E0"),
        ("after", ";AFTER {layer_num+1} of {total_layer_count}"),
        ("filament_end", "; filament end\n"),
        (
            "end",
            "{if max_layer_z > 0.5}G1 Z{max_layer_z+2}{endif}\nPRINT_END",
        ),
    ]);
    // Its start macro sets the temperatures.
    settings.klipper = true;
    let text = printed(3, &settings);
    // What the printer is given to run before the first layer.
    let start: Vec<&str> = text
        .lines()
        .skip_while(|line| *line != "; EXECUTABLE_BLOCK_START")
        .take_while(|line| *line != ";LAYER_CHANGE")
        .collect();
    assert_eq!(
        start[1..],
        [
            "M73 P0 R0",
            ";TYPE:Custom",
            "PRINT_START TOTAL=3",
            "G1 X185 E15 F360",
            "G90",
            "G21",
            "M83 ; use relative distances for extrusion",
            "; filament start",
            "M106 S0",
        ]
    );
    // A project set up with more than one filament names the tool it
    // starts with, even when it prints in the first alone.
    let two = PrintSettings {
        filaments: 2,
        single_nozzle: false,
        ..settings.clone()
    };
    let text_for_two = printed(3, &two);
    let before_layers = text_for_two.split(";LAYER_CHANGE").next().unwrap();
    assert!(before_layers.lines().any(|line| line == "T0"));
    // Before the filament's own start G-code, whose temperature then
    // stands, and on one nozzle with the temperature set again between.
    assert!(
        before_layers.contains("\nT0\n; filament start\n"),
        "{before_layers}"
    );
    let one_nozzle = PrintSettings {
        single_nozzle: true,
        ..two.clone()
    };
    let text_for_one = printed(3, &one_nozzle);
    assert!(
        text_for_one.contains(&format!(
            "\nT0\nM104 S{:.0} ; set nozzle temperature\n; filament start\n",
            one_nozzle.nozzle_temperature_initial_layer
        )),
        "{text_for_one}"
    );
    // A Bambu Lab printer is told of no tool.
    let bambu = PrintSettings { bambu: true, ..two };
    assert!(!printed(3, &bambu).lines().any(|line| line == "T0"));
    assert!(!text.contains("NOT PRINTER-READY") && !text.contains("G28"));

    // Each layer: the profile's own lines, a retraction between them, then the rise.
    let second: Vec<&str> = text
        .split(";LAYER_CHANGE\n")
        .nth(2)
        .unwrap()
        .lines()
        .take(7)
        .collect();
    assert_eq!(
        second[..4],
        [";Z:0.400", ";HEIGHT:0.200", ";BEFORE 0.4", "G92 E0"]
    );
    assert_eq!(second[4], "G1 E-0.80000 F1800");
    assert_eq!(second[5], ";AFTER 2 of 3");
    let end: Vec<&str> = text
        .lines()
        .take_while(|line| *line != "; EXECUTABLE_BLOCK_END")
        .filter(|line| !line.starts_with("M73"))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(3)
        .collect();
    // The top layer is at 0.6 mm, so the end G-code lifts to 2.6.
    assert_eq!((end[0], end[2]), ("PRINT_END", "; filament end"));
    let lift: f64 = end[1].strip_prefix("G1 Z").unwrap().parse().unwrap();
    assert!((lift - 2.6).abs() < 1e-9, "{}", end[1]);
}

#[test]
fn start_gcode_leaves_the_nozzle_primed_so_the_first_move_retracts() {
    let with = printed(1, &profile(&[("start", "PRINT_START")]));
    let after_change: Vec<&str> = with
        .split(";HEIGHT:0.200\n")
        .nth(1)
        .unwrap()
        .lines()
        .take(4)
        .collect();
    // Retract, cross at the height the start G-code left the nozzle at,
    // then to just above the layer and down onto it.
    assert_eq!(after_change[0], "G1 E-0.80000 F1800");
    assert!(after_change[1].starts_with("G1 X"));
    assert_eq!(after_change[2..], ["G1 Z0.600", "G1 Z0.200"]);
    // With no start G-code nothing has been extruded yet, so nothing is retracted.
    let without = printed(1, &basic());
    assert!(!without.split(";TYPE:").next().unwrap().contains("E-"));
}

#[test]
fn a_bad_template_names_the_setting_and_line() {
    let settings = profile(&[("start", "G28\nM140 S{bed_temp}")]);
    let error = write(&mut Vec::new(), &[], &settings).unwrap_err();
    assert_eq!(
        error.to_string(),
        "machine_start_gcode, line 2: unknown variable \"bed_temp\""
    );
}

#[test]
fn fan_runs_faster_on_layers_that_take_less_time() {
    let fan = |settings: &PrintSettings| -> Vec<String> {
        printed(3, settings)
            .lines()
            .filter(|line| line.starts_with("M106"))
            .map(str::to_owned)
            .collect()
    };
    // The layer takes under a second, far below the 5 s that calls for full speed.
    assert_eq!(fan(&basic()), ["M106 S0", "M106 S255", "M106 S0"]);
    // Made to count as a long layer, the fan stops, or keeps to its
    // minimum when the profile would rather it did not stop and start.
    let long = PrintSettings {
        fan_cooling_layer_time: 0.1,
        slow_down_layer_time: 0.05,
        ..basic()
    };
    assert_eq!(fan(&long), ["M106 S0", "M106 S0"]);
    let patient = PrintSettings {
        reduce_fan_stop_start_freq: true,
        fan_cooling_layer_time: 0.1,
        slow_down_layer_time: 0.05,
        fan_min_speed: 40.0,
        ..basic()
    };
    assert_eq!(fan(&patient), ["M106 S0", "M106 S102", "M106 S0"]);
    // In between, the speed is scaled.
    let scaled = PrintSettings {
        fan_cooling_layer_time: 1.5,
        slow_down_layer_time: 0.5,
        fan_min_speed: 0.0,
        ..basic()
    };
    let speed: u32 = fan(&scaled)[1]
        .strip_prefix("M106 S")
        .unwrap()
        .parse()
        .unwrap();
    assert!(speed > 0 && speed < 255, "fan at {speed}");
    let never = PrintSettings {
        close_fan_the_first_x_layers: 9,
        ..basic()
    };
    assert_eq!(fan(&never), ["M106 S0", "M106 S0"]);
}

#[test]
fn a_feature_s_acceleration_is_set_before_its_kind_is_said() {
    // GCode.cpp `_extrude`: the acceleration (and jerk) are set after the
    // travel and the unretraction and before the `;TYPE:` and `;WIDTH:`
    // tags, so no acceleration line comes between a feature's tag and its
    // first move.
    for form in [AccelerationForm::Klipper, AccelerationForm::PrintTravel] {
        let settings = PrintSettings {
            acceleration_form: form,
            default_acceleration: 10000.0,
            outer_wall_acceleration: 5000.0,
            sparse_infill_acceleration: FloatOrPercent::Value(2000.0),
            travel_acceleration: 12000.0,
            ..basic()
        };
        let text = printed(2, &settings);
        let second = text.split(";LAYER_CHANGE").last().unwrap();
        let mut tagged = false;
        let mut before_tags = Vec::new();
        for line in second.lines() {
            if line.starts_with(";TYPE:") {
                tagged = true;
            } else if line.starts_with("G1 ") {
                tagged = false;
            } else if line.starts_with("SET_VELOCITY_LIMIT") || line.starts_with("M204 P") {
                assert!(!tagged, "{form:?}: {line} after a feature's tag:\n{second}");
                before_tags.push(line.to_owned());
            }
        }
        // The outer wall's and the infill's were both set, before their tags.
        assert!(
            before_tags.iter().any(|line| line.contains("5000"))
                && before_tags.iter().any(|line| line.contains("2000")),
            "{form:?}: {before_tags:?}"
        );
    }
}

/// GCode.cpp `_extrude`: the solid fill's acceleration is that of lines laid
/// as solid fill, so that a bottom surface on a raft, and a bridge where
/// bridges have none, go with the whole print's; and where the print has
/// none, no line is given one. On the U1 1056 mm of bottom surface on a raft
/// go at 10000 mm/s2 in the reference and went at 3000 here.
#[test]
fn a_bottom_surface_has_not_the_acceleration_of_solid_fill() {
    let settings = PrintSettings {
        acceleration_form: AccelerationForm::PrintTravel,
        default_acceleration: 10000.0,
        internal_solid_infill_acceleration: FloatOrPercent::Percent(30.0),
        outer_wall_acceleration: 5000.0,
        ..basic()
    };
    let given = |role: Role, settings: &PrintSettings| -> Vec<String> {
        let fill = [line((0.0, 0.0), (10.0, 0.0), role)];
        let (text, _) = print(&one_layer(&[], &[], &fill), settings);
        (text.lines())
            .filter_map(|line| line.strip_prefix("M204 P"))
            .map(str::to_owned)
            .collect()
    };
    let bridges_none = PrintSettings {
        bridge_acceleration: FloatOrPercent::Value(0.0),
        ..settings.clone()
    };
    assert_eq!(given(Role::SolidInfill, &settings), ["3000"]);
    assert_eq!(given(Role::BottomSurface, &settings), ["10000"]);
    assert_eq!(given(Role::BridgeInfill, &bridges_none), ["10000"]);
    let none = PrintSettings {
        default_acceleration: 0.0,
        internal_solid_infill_acceleration: FloatOrPercent::Value(3000.0),
        ..settings
    };
    assert!(given(Role::SolidInfill, &none).is_empty());
}

#[test]
fn marlin_2_is_told_printing_and_travel_accelerations_apart() {
    let limits = |settings: &PrintSettings| -> Vec<String> {
        let text = printed(2, settings);
        text.lines()
            .filter(|line| {
                ["SET_VELOCITY", "M204", "M201", "M202"]
                    .iter()
                    .any(|start| line.starts_with(start))
            })
            .map(str::to_owned)
            .collect()
    };
    let marlin2 = PrintSettings {
        acceleration_form: AccelerationForm::PrintTravel,
        default_acceleration: 10000.0,
        outer_wall_acceleration: 5000.0,
        initial_layer_acceleration: 500.0,
        travel_acceleration: 12000.0,
        ..basic()
    };
    // GCodeWriter.cpp `set_acceleration_internal`: `M204 P` for printing,
    // `M204 T` for travel, each said again only when it changes, so the
    // travel after the outer wall needs no line of its own. The printing
    // one is set as each of the first two layers starts, before its
    // first travel (GCode.cpp `process_layer`).
    assert_eq!(
        limits(&marlin2),
        [
            "M204 P500",
            "M204 T500",
            "M204 P10000",
            "M204 T12000",
            "M204 P5000",
            "M204 P10000",
        ]
    );
    // Held to the machine's limits: printing to the extruding one, travel
    // to the travel one.
    let held = PrintSettings {
        max_print_acceleration: 8000.0,
        max_travel_acceleration: 9000.0,
        ..marlin2.clone()
    };
    assert_eq!(
        limits(&held)[2..],
        ["M204 P8000", "M204 T9000", "M204 P5000", "M204 P8000"]
    );
    // Repetier says them with M201 and M202; Marlin before 2 with one
    // `M204 S`, printing and travel alike.
    let repetier = PrintSettings {
        acceleration_form: AccelerationForm::Repetier,
        ..marlin2.clone()
    };
    assert_eq!(
        limits(&repetier)[..3],
        ["M201 X500 Y500", "M202 X500 Y500", "M201 X10000 Y10000"]
    );
    let marlin = PrintSettings {
        acceleration_form: AccelerationForm::Single,
        ..marlin2.clone()
    };
    assert_eq!(
        limits(&marlin)[..3],
        ["M204 S500", "M204 S10000", "M204 S12000"]
    );
}

/// GCode.cpp `travel_to`: on the first layer a travel goes at that layer's
/// travel acceleration, or else at its lines'; with neither set none is
/// said, not the travels' of the layers above.
#[test]
fn a_first_layer_with_no_acceleration_of_its_own_sets_none_for_its_travels() {
    let travels = |first: f64, travel: f64| -> Vec<Vec<String>> {
        let settings = PrintSettings {
            acceleration_form: AccelerationForm::PrintTravel,
            default_acceleration: 10000.0,
            outer_wall_acceleration: 5000.0,
            initial_layer_acceleration: first,
            first_layer_travel_acceleration: travel,
            travel_acceleration: 12000.0,
            ..basic()
        };
        let text = printed(2, &settings);
        (text.split(";LAYER_CHANGE").skip(1))
            .map(|layer| {
                (layer.lines())
                    .filter(|line| line.starts_with("M204 T"))
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    };
    assert_eq!(travels(0.0, 0.0), [vec![], vec!["M204 T12000"]]);
    assert_eq!(
        travels(0.0, 3000.0),
        [vec!["M204 T3000"], vec!["M204 T12000"]]
    );
    assert_eq!(
        travels(500.0, 0.0),
        [vec!["M204 T500"], vec!["M204 T12000"]]
    );
}

#[test]
fn acceleration_forms_and_limits_follow_the_flavor() {
    use edge_config::Settings;
    for (flavor, form) in [
        (Some("klipper"), AccelerationForm::Klipper),
        (Some("marlin2"), AccelerationForm::PrintTravel),
        (Some("reprapfirmware"), AccelerationForm::PrintTravel),
        (Some("repetier"), AccelerationForm::Repetier),
        (Some("marlin"), AccelerationForm::Single),
        (Some("reprap"), AccelerationForm::Single),
        (None, AccelerationForm::Single),
    ] {
        assert_eq!(AccelerationForm::of(flavor), form, "{flavor:?}");
    }
    let limits = |flavor: &str| {
        let json = format!(
            r#"{{"gcode_flavor": "{flavor}", "machine_max_acceleration_extruding": ["20000"],
                "machine_max_acceleration_travel": ["9000.5"], "machine_max_acceleration_x": ["15000"],
                "machine_max_acceleration_y": ["16000"]}}"#
        );
        let settings = Settings::from_json(&json).unwrap();
        let s = PrintSettings::from_settings(&settings).unwrap();
        (s.max_print_acceleration, s.max_travel_acceleration)
    };
    assert_eq!(limits("marlin2"), (20000.0, 9001.0));
    assert_eq!(limits("reprapfirmware"), (20000.0, 9001.0));
    // Klipper's one limit covers every move: the least of the three.
    assert_eq!(limits("klipper"), (15000.0, 15000.0));
    assert_eq!(limits("marlin"), (20000.0, 0.0));
    assert_eq!(limits("repetier"), (0.0, 0.0));
}

#[test]
fn the_exhaust_fan_runs_as_the_filaments_ask() {
    use edge_config::Settings;
    let read = |json: &str, index: usize| {
        PrintSettings::for_filament(&Settings::from_json(json).unwrap(), index)
            .unwrap()
            .exhaust_fan
    };
    // Off unless asked; asked, at the reference's 60 % and 80 %.
    assert_eq!(read("{}", 0), [None, None]);
    assert_eq!(
        read(r#"{"activate_air_filtration": ["1"]}"#, 0),
        [Some(60), Some(80)]
    );
    // Each filament its own; either half switched off on its own.
    let two = r#"{"activate_air_filtration": ["0", "1"],
        "activate_air_filtration_during_print": ["1", "1"],
        "activate_air_filtration_on_completion": ["1", "0"],
        "during_print_exhaust_fan_speed": ["90", "70"],
        "complete_print_exhaust_fan_speed": ["100", "50"]}"#;
    assert_eq!(read(two, 0), [None, None]);
    assert_eq!(read(two, 1), [Some(70), None]);
    // The highest any filament asks; 70 % is 178.5, cut to 178.
    assert_eq!(
        settings::exhaust_fan_command([[Some(70), None], [Some(40), Some(30)]], 0).as_deref(),
        Some("M106 P3 S178\n")
    );
    assert_eq!(
        settings::exhaust_fan_command([[Some(70), None], [Some(40), Some(30)]], 1).as_deref(),
        Some("M106 P3 S76\n")
    );
    assert_eq!(settings::exhaust_fan_command([[None, None]], 0), None);
    // In the file: after the start G-code, before the moves are set up,
    // and after the end G-code (GCode.cpp `_do_export`).
    let settings = PrintSettings {
        machine_start_gcode: Some("M109 S200 ; start".into()),
        machine_end_gcode: Some("; end".into()),
        exhaust_fan: [Some(70), Some(70)],
        ..basic()
    };
    let text = printed(1, &settings);
    assert_eq!(text.matches("M106 P3 S178\n").count(), 2, "{text}");
    assert!(text.contains("; start\nM106 P3 S178\nG90\nG21\n"), "{text}");
    assert!(
        text.contains("; end\nM106 P3 S178\nM73 P100 R0\n"),
        "{text}"
    );
    assert!(!printed(1, &basic()).contains("M106 P3"));
}

#[test]
fn acceleration_follows_the_feature_and_the_first_layer() {
    let limits = |settings: &PrintSettings| -> Vec<String> {
        let text = printed(2, settings);
        text.lines()
            .filter(|line| line.starts_with("SET_VELOCITY") || line.starts_with("M204"))
            .map(str::to_owned)
            .collect()
    };
    let klipper = PrintSettings {
        klipper: true,
        acceleration_form: AccelerationForm::Klipper,
        accel_to_decel_factor: Some(0.5),
        default_acceleration: 10000.0,
        outer_wall_acceleration: 5000.0,
        initial_layer_acceleration: 500.0,
        ..basic()
    };
    assert_eq!(
        limits(&klipper),
        [
            // The whole first layer, travel included, is gentle.
            "SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250 MINIMUM_CRUISE_RATIO=0.5",
            // Second layer: the default as it starts (GCode.cpp
            // `process_layer`, "Reset acceleration at second layer"), the
            // outer wall, then fill at the default. With no travel
            // acceleration set, travel keeps whatever is set (GCode.cpp
            // `travel_to`).
            "SET_VELOCITY_LIMIT ACCEL=10000 ACCEL_TO_DECEL=5000 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=5000 ACCEL_TO_DECEL=2500 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=10000 ACCEL_TO_DECEL=5000 MINIMUM_CRUISE_RATIO=0.5",
        ]
    );
    // With one, every travel is at it, short hops too, and from before
    // the retraction: up to the second layer, to the fill after the
    // wall, and from the fill to the next layer.
    let travelling = PrintSettings {
        travel_acceleration: 12000.0,
        ..klipper.clone()
    };
    assert_eq!(
        limits(&travelling)[1..],
        [
            "SET_VELOCITY_LIMIT ACCEL=10000 ACCEL_TO_DECEL=5000 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=12000 ACCEL_TO_DECEL=6000 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=5000 ACCEL_TO_DECEL=2500 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=12000 ACCEL_TO_DECEL=6000 MINIMUM_CRUISE_RATIO=0.5",
            "SET_VELOCITY_LIMIT ACCEL=10000 ACCEL_TO_DECEL=5000 MINIMUM_CRUISE_RATIO=0.5",
        ]
    );
    let marlin = PrintSettings {
        klipper: false,
        acceleration_form: AccelerationForm::Single,
        accel_to_decel_factor: None,
        ..klipper.clone()
    };
    assert_eq!(limits(&marlin)[..2], ["M204 S500", "M204 S10000"]);
    // With no accelerations set, the printer's own are left alone.
    assert!(limits(&basic()).is_empty());
}

#[test]
fn pressure_advance_is_set_once_before_the_first_layer() {
    let klipper = PrintSettings {
        klipper: true,
        acceleration_form: AccelerationForm::Klipper,
        pressure_advance: Some(0.02),
        ..basic()
    };
    let text = printed(1, &klipper);
    assert_eq!(
        text.matches("SET_PRESSURE_ADVANCE ADVANCE=0.02 ; Override pressure advance value")
            .count(),
        1
    );
    assert!(text.find("SET_PRESSURE_ADVANCE").unwrap() < text.find(";LAYER_CHANGE").unwrap());
    let marlin = PrintSettings {
        pressure_advance: Some(0.05),
        ..basic()
    };
    assert!(printed(1, &marlin).contains("M900 K0.05"));
    assert!(!printed(1, &basic()).contains("M900"));
}

/// The lines from the first that starts with `marker`, as far as `count`.
fn from<'a>(text: &'a str, marker: &str, count: usize) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| !line.starts_with(marker))
        .take(count)
        .collect()
}

/// The feedrate of the first line extruded for a feature.
fn feed_of(text: &str, feature: &str) -> Option<f64> {
    let line = text
        .lines()
        .skip_while(|line| *line != format!(";TYPE:{feature}"))
        .find(|line| line.contains(" E"))?;
    word(line, 'F')
}

#[test]
fn a_wall_stops_short_of_its_start_by_the_seam_gap() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let settings = PrintSettings {
        seam_gap: 0.25,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&loops, &[0..1], &[]), &settings);
    let last = moves(&text)
        .filter(|line| line.contains(" E") && line.contains(" X"))
        .last();
    assert!(last.unwrap().starts_with("G1 X0.000 Y0.250 E"), "{last:?}");
    let volume = (40.0 - 0.25) * flow().mm3_per_mm();
    assert!((summary.filament_mm3 - volume).abs() < 1e-9);
}

#[test]
fn inner_walls_start_alongside_the_outer_walls_seam() {
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(0.5, 0.5, 9.0, 1)];
    let settings = PrintSettings {
        seam: Seam::Back,
        ..basic()
    };
    let (text, _) = print(&one_layer(&loops, &[0..2], &[]), &settings);
    let starts: Vec<&str> = text
        .lines()
        .zip(text.lines().skip(1))
        .filter(|(_, next)| next.starts_with("G1 Z0.200") || next.starts_with(";TYPE:"))
        .map(|(line, _)| line)
        .filter(|line| line.starts_with("G1 X"))
        .collect();
    // The inner wall is printed first, from the point nearest the outer
    // wall's seam at the back corner.
    assert!(starts[0].starts_with("G1 X9.500 Y9.500"), "{starts:?}");
    assert!(starts[1].starts_with("G1 X10.000 Y10.000"), "{starts:?}");
}

#[test]
fn a_retraction_wipes_the_nozzle_over_what_it_just_printed() {
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let wiping = PrintSettings {
        wipe: true,
        wipe_distance: 2.0,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&far, &[0..1, 1..2], &[]), &wiping);
    // Fully retracted first, then on round the start of the loop at the
    // speed the wall was printed at.
    assert_eq!(
        from(&text, "G1 E-", 5),
        [
            // No feedrate: the wall was printed at the speed of the retraction.
            "G1 E-0.80000",
            ";WIPE_START",
            "G1 F1800",
            "G1 X2.000 Y0.000",
            ";WIPE_END"
        ]
    );
    // The wipe moves the nozzle 2 mm nearer the second wall, and the last
    // retraction of the print wipes too.
    assert!(
        (summary.travel_mm - (2.0 + 48.0 + 2.0)).abs() < 1e-9,
        "{}",
        summary.travel_mm
    );

    // With part of the retraction left for the wipe, it happens on the move.
    let during = PrintSettings {
        retract_before_wipe: 0.7,
        ..wiping.clone()
    };
    let (text, _) = print(&one_layer(&far, &[0..1, 1..2], &[]), &during);
    let lines = from(&text, "G1 E-", 4);
    assert_eq!(
        (lines[0], lines[3]),
        ("G1 E-0.56000", "G1 X2.000 Y0.000 E-0.24000")
    );

    // A line of fill is wiped back the way it came.
    let fill = [
        line((0.0, 0.0), (10.0, 0.0), Role::SolidInfill),
        line((0.0, 20.0), (10.0, 20.0), Role::SolidInfill),
    ];
    let (text, _) = print(&one_layer(&[], &[], &fill), &wiping);
    assert_eq!(from(&text, ";WIPE_START", 3)[2], "G1 X8.000 Y0.000");
}

#[test]
fn a_ramped_lift_climbs_along_the_start_of_the_travel() {
    let settings = PrintSettings {
        lift: Lift::Slope,
        ..basic()
    };
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let (text, summary) = print(&one_layer(&far, &[0..1, 1..2], &[]), &settings);
    // 0.4 mm up a 3 degree ramp takes 7.632 mm.
    assert_eq!(
        from(&text, "G1 E-", 5)[1..],
        [
            "G1 X7.632 Y0.000 Z0.600 F7200",
            "G1 X50.000 Y0.000 Z0.600",
            "G1 Z0.200",
            "G1 E0.80000 F1800"
        ]
    );
    assert!((summary.travel_mm - 50.0).abs() < 1e-6);

    // A travel shorter than the ramp climbs all the way along it.
    let near = [wall(0.0, 0.0, 10.0, 0), wall(-13.0, 0.0, 10.0, 0)];
    let (text, _) = print(&one_layer(&near, &[0..1, 1..2], &[]), &settings);
    assert_eq!(from(&text, "G1 E-", 2)[1], "G1 X-3.000 Y0.000 Z0.600 F7200");

    // The Z axis sets the pace when it is the slower one.
    let slow_z = PrintSettings {
        z_limit: Some(2.0),
        first_layer_z_speed: 2.0,
        ..settings
    };
    let (text, _) = print(&one_layer(&far, &[0..1, 1..2], &[]), &slow_z);
    let climb = from(&text, "G1 E-", 2)[1];
    let expected = (2.0 * 7.632_f64.hypot(0.4) / 0.4 * 60.0_f64).round();
    assert!(
        (word(climb, 'F').unwrap() - expected).abs() <= 2.0,
        "{climb}"
    );
}

#[test]
fn a_spiral_lift_turns_once_and_needs_to_know_the_bed() {
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let settings = PrintSettings {
        lift: Lift::Spiral,
        bed: Some([-20.0, -20.0, 100.0, 100.0]),
        ..basic()
    };
    let (text, _) = print(&one_layer(&far, &[0..1, 1..2], &[]), &settings);
    let turn: Vec<&str> = from(&text, "G1 E-", 200)[1..]
        .iter()
        .copied()
        .take_while(|line| !line.starts_with("G1 X50.000"))
        .collect();
    assert!(turn.len() >= 8 && turn.len() <= 128, "{} steps", turn.len());
    // Rising all the way round, back to where it started.
    let heights: Vec<f64> = turn.iter().map(|line| word(line, 'Z').unwrap()).collect();
    assert!(heights.windows(2).all(|pair| pair[1] > pair[0]));
    assert!(turn.last().unwrap().starts_with("G1 X0.000 Y0.000 Z0.600"));
    // The circle lies to the left of the travel and is 1.217 mm in radius.
    let furthest = turn
        .iter()
        .map(|line| word(line, 'Y').unwrap())
        .fold(0.0, f64::max);
    assert!((furthest - 2.0 * 1.217).abs() < 0.05, "reached Y{furthest}");

    // Off the edge of the bed, or with no bed known, it goes straight up.
    for bed in [Some([-1.0, -1.0, 100.0, 100.0]), None] {
        let (text, _) = print(
            &one_layer(&far, &[0..1, 1..2], &[]),
            &PrintSettings {
                bed,
                ..settings.clone()
            },
        );
        assert_eq!(from(&text, "G1 E-", 2)[1], "G1 Z0.600 F7200");
    }

    // Left to choose, the lift is a spiral between layers and a ramp within one.
    let auto = PrintSettings {
        lift: Lift::Auto,
        retract_when_changing_layer: true,
        ..settings
    };
    let text = printed(2, &auto);
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let spiral = from(second, "G1 X", 1)[0];
    assert!(word(spiral, 'Z').unwrap() < 0.45, "{spiral}");
    let within = from(second, ";WIPE_END", 1);
    assert!(within.is_empty());
    let ramp = second
        .lines()
        .skip_while(|line| !line.starts_with(";TYPE:Outer wall"))
        .skip_while(|line| !line.starts_with("G1 E-"))
        .nth(1)
        .unwrap();
    assert!(ramp.ends_with("Z0.800 F7200"), "{ramp}");
}

/// GCode.cpp `needs_retraction`, `is_through_overhang`: the ramp of a lift
/// of 0.4 mm at 3 degrees is 7.63 mm long, and an overhang within that on
/// the layer or on one no more than 0.4 mm under it is gone over from a
/// lift on the spot. On the X1C a block that widens by 45 degrees has 55 of
/// its 55 lifts so in the reference; 28 of them were here.
#[test]
fn a_lift_left_to_the_slicer_turns_on_the_spot_before_an_overhang() {
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let settings = PrintSettings {
        lift: Lift::Auto,
        bed: Some([-20.0, -20.0, 100.0, 100.0]),
        ..basic()
    };
    let strip = |x: f64| {
        vec![ExPolygon {
            contour: Polygon {
                points: [(x, -5.0), (x + 1.0, -5.0), (x + 1.0, 5.0), (x, 5.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }]
    };
    let islands = [0..1, 1..2];
    // How the last of five layers is lifted, with the strip on one of them.
    let turns = |over: &[ExPolygon], on: usize| {
        let layers: Vec<Layer<'_>> = (0..5)
            .map(|index| Layer {
                loops: &far,
                islands: &islands,
                hanging: if index == on { over } else { &[] },
                ..Layer::empty(0.2 * (index + 1) as f64, 0.2)
            })
            .collect();
        let (text, _) = print(&layers, &settings);
        let last = text.split(";LAYER_CHANGE").last().unwrap();
        let up = last.lines().skip_while(|line| !line.starts_with("G1 E-"));
        let up = up.skip(1).find(|line| line.contains(" Z")).unwrap();
        // The first step of a turn, or the whole of a ramp.
        word(up, 'Z').unwrap() < 1.35
    };
    // The last layer's travel starts at x 10.
    let near = strip(16.0);
    assert!(turns(&near, 4));
    assert!(turns(&near, 3));
    assert!(!turns(&near, 1));
    assert!(!turns(&strip(18.0), 4));
    assert!(!turns(&[], 4));
}

/// GCodeWriter.cpp `_spiral_travel_to_z`, `xyz_travel_speed`: the limit of
/// the Z axis holds for the steps as they are written, of 17 and 18 um,
/// and the turn keeps one speed.
#[test]
fn a_spiral_lift_keeps_within_the_z_axis_as_written() {
    let far = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let settings = PrintSettings {
        lift: Lift::Spiral,
        bed: Some([-20.0, -20.0, 100.0, 100.0]),
        travel_speed: 500.0,
        first_layer_travel_speed: 500.0,
        z_limit: Some(20.0),
        ..basic()
    };
    let turn = |settings: &PrintSettings| -> Vec<[f64; 4]> {
        let (text, _) = print(&one_layer(&far, &[0..1, 1..2], &[]), settings);
        let mut feed = 0.0;
        (from(&text, "G1 E-", 200)[1..].iter())
            .take_while(|line| !line.starts_with("G1 X50.000"))
            .map(|line| {
                feed = word(line, 'F').unwrap_or(feed);
                let [x, y, z] = ['X', 'Y', 'Z'].map(|axis| word(line, axis).unwrap());
                [x, y, z, feed]
            })
            .collect()
    };
    let steps = turn(&settings);
    let mut last = [0.0, 0.0, 0.2];
    let mut most = f64::INFINITY;
    for step in &steps {
        let by = [0, 1, 2].map(|axis| step[axis] - last[axis]);
        let length = by[0].hypot(by[1]).hypot(by[2]);
        most = most.min(20.0 * length / by[2] * 60.0);
        last = [step[0], step[1], step[2]];
    }
    assert!(most < 500.0 * 60.0, "{most}");
    let feeds: Vec<f64> = steps.iter().map(|step| step[3]).collect();
    assert!(
        feeds.iter().all(|feed| *feed <= most && *feed > most - 2.0),
        "{most} {feeds:?}"
    );
    // At `travel_speed_z` where that is less than the axis allows.
    let slow = PrintSettings {
        spiral_speed: Some(12.0),
        ..settings
    };
    assert!(turn(&slow).iter().all(|step| step[3] == 720.0));
}

#[test]
fn short_layers_are_slowed_to_give_them_time_to_cool() {
    // 120 mm of wall at the first layer's 30 mm/s takes 4 s; the layer is
    // to take 5.
    let loops = [wall(0.0, 0.0, 30.0, 0)];
    let settings = PrintSettings {
        slow_down_for_layer_cooling: true,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&loops, &[0..1], &[]), &settings);
    let feed = feed_of(&text, "Outer wall").unwrap();
    assert_eq!(feed, (120.0 / 5.005 * 60.0_f64).round());
    assert_eq!(summary.slowed_layers, 1);
    // The time asked for, the move up to the layer in it, and the
    // retraction that ends the print.
    let seconds = 5.005 + 0.8 / 30.0;
    assert!(
        (summary.seconds - seconds).abs() < 3e-3,
        "{}",
        summary.seconds
    );

    // A layer long enough is left alone.
    let big = [wall(0.0, 0.0, 50.0, 0)];
    let (text, summary) = print(&one_layer(&big, &[0..1], &[]), &settings);
    assert_eq!(feed_of(&text, "Outer wall"), Some(1800.0));
    assert_eq!(summary.slowed_layers, 0);

    // A tiny one goes no slower than the slowest speed allowed.
    let tiny = [wall(0.0, 0.0, 5.0, 0)];
    let (text, _) = print(&one_layer(&tiny, &[0..1], &[]), &settings);
    assert_eq!(feed_of(&text, "Outer wall"), Some(600.0));

    // Outer walls can be kept at full speed; here that leaves nothing to slow.
    let held = PrintSettings {
        dont_slow_down_outer_wall: true,
        ..settings.clone()
    };
    let (text, summary) = print(&one_layer(&loops, &[0..1], &[]), &held);
    assert_eq!(feed_of(&text, "Outer wall"), Some(1800.0));
    assert_eq!(summary.slowed_layers, 0);

    // Slowed or not, the same plastic goes down.
    let (_, plain) = print(&one_layer(&loops, &[0..1], &[]), &basic());
    let (_, slowed) = print(&one_layer(&loops, &[0..1], &[]), &settings);
    assert_eq!(plain.filament_mm, slowed.filament_mm);
}

fn auxiliary_fan(speed: i32) -> crate::AuxiliaryFan {
    crate::AuxiliaryFan {
        index: 2,
        speed,
        first_speed: 0,
        first_layers: 1,
        full_speed_layer: 0,
    }
}

#[test]
fn the_auxiliary_fan_comes_on_after_the_first_layers() {
    let settings = PrintSettings {
        auxiliary_fans: vec![auxiliary_fan(50)],
        ..basic()
    };
    let text = printed(3, &settings);
    let fans: Vec<&str> = text.lines().filter(|l| l.starts_with("M106")).collect();
    assert_eq!(
        fans,
        [
            // Before the start G-code, then again ahead of the first layer.
            "M106 S0",
            "M106 P2 S0",
            "M106 S0",
            "M106 P2 S0",
            "M106 S255",
            "M106 P2 S127",
            "M106 S0",
            "M106 P2 S0",
        ]
    );
    assert!(!printed(3, &basic()).contains("P2"));
}

#[test]
fn skirt_and_brim_go_down_before_the_part() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let mut around = [wall(-3.0, -3.0, 16.0, 0), wall(-0.5, -0.5, 11.0, 0)];
    around[0].role = Role::Skirt;
    around[1].role = Role::Brim;
    let layer = [Layer {
        around: &around,
        support: &[],
        ..one_layer(&part, &[0..1], &[])[0]
    }];
    let settings = PrintSettings {
        initial_layer_speed: 25.0,
        ..basic()
    };
    let (text, _) = print(&layer, &settings);
    assert_eq!(features(&text), ["Skirt", "Brim", "Outer wall"]);
    let feed = |feature: &str| feed_of(&text, feature);
    // The skirt has its own speed; the brim goes at the first layer's.
    assert_eq!((feed("Skirt"), feed("Brim")), (Some(3000.0), Some(1500.0)));
}

#[test]
fn a_shield_without_a_speed_of_its_own_goes_at_the_supports() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let mut shield = [wall(-3.0, -3.0, 16.0, 0)];
    shield[0].role = Role::Skirt;
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            around: &shield,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let speeds = |skirt_speed| {
        let settings = PrintSettings {
            skirt_speed,
            support_speed: 90.0,
            outer_wall_speed: 130.0,
            initial_layer_infill_speed: 40.0,
            ..basic()
        };
        let mut speeds = speeds_in(&print(&layers, &settings).0, "Skirt");
        speeds.iter_mut().for_each(|speed| *speed = speed.round());
        speeds.dedup();
        speeds
    };
    assert_eq!(speeds(0.0), [40.0, 90.0]);
    assert_eq!(speeds(60.0), [60.0]);
}

#[test]
fn supports_go_down_before_the_part_at_their_own_speeds() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let support = [
        line((20.0, 0.0), (30.0, 0.0), Role::Support),
        line((20.0, 3.0), (30.0, 3.0), Role::Support),
        line((20.0, 6.0), (30.0, 6.0), Role::SupportInterface),
    ];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            support: &support,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let settings = PrintSettings {
        support_speed: 150.0,
        support_interface_speed: 40.0,
        ..basic()
    };
    let (text, summary) = print(&layers, &settings);
    assert_eq!(
        features(&text),
        [
            "Support",
            "Support interface",
            "Outer wall",
            // Chained together, whatever they are: the dense line lies
            // nearer where the wall ended. (Changed from each kind by
            // itself; GCode.cpp `extrude_support` with `erMixed`.)
            "Support interface",
            "Support",
            "Outer wall"
        ]
    );
    // On the first layer supports go at the walls' careful speed; above it
    // at their own.
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    assert_eq!(feed_of(&text, "Support"), Some(1800.0));
    assert_eq!(feed_of(second, "Support"), Some(9000.0));
    assert_eq!(feed_of(second, "Support interface"), Some(2400.0));
    // Their plastic is counted with the rest.
    let volume = 2.0 * (40.0 + 30.0) * flow().mm3_per_mm();
    assert!((summary.filament_mm3 - volume).abs() < 1e-9);
}

/// Two filaments' settings for a printer with a nozzle for each whose
/// profile has a tool-change template, and keeps an idle tool 150 °C
/// cooler.
fn two_tools(change: Option<&str>) -> [PrintSettings; 2] {
    let tool = |temperature: f64, flow_ratio: f64| PrintSettings {
        machine_start_gcode: Some("PRINT_START\nT0".into()),
        change_filament_gcode: change.map(str::to_owned),
        filament_start_gcode: Some("; filament start".into()),
        filament_end_gcode: Some("; filament end".into()),
        nozzle_temperature: temperature,
        nozzle_temperature_initial_layer: temperature + 10.0,
        filament_flow_ratio: flow_ratio,
        retract_length_toolchange: 10.0,
        standby_temperature_delta: Some(-150.0),
        tool_change_temperature_wait: false,
        preheat_time: 30.0,
        tools: 2,
        single_nozzle: false,
        ..basic()
    };
    [tool(210.0, 1.0), tool(240.0, 0.9)]
}

/// Layers 0.2 mm apart, each printed by the filaments named, in order: a
/// wall for the first of them and one fill line for each of the others.
fn in_filaments(layers: &[&[usize]], settings: &[PrintSettings]) -> (String, Summary) {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [line((20.0, 0.0), (30.0, 0.0), Role::SolidInfill)];
    let plan: Vec<Layer<'_>> = layers
        .iter()
        .enumerate()
        .flat_map(|(index, filaments)| {
            let (loops, fill) = (&loops, &fill);
            filaments
                .iter()
                .enumerate()
                .map(move |(turn, filament)| Layer {
                    z: 0.2 * (index + 1) as f64,
                    filament: *filament,
                    loops: if turn == 0 { loops } else { &[] },
                    islands: if turn == 0 { &[0..1] } else { &[] },
                    paths: if turn == 0 { &[] } else { fill },
                    ..one_layer(&[], &[], &[])[0]
                })
        })
        .collect();
    let mut out = Vec::new();
    let summary = write_tools(&mut out, &plan, settings).unwrap();
    (String::from_utf8(out).unwrap(), summary)
}

const CHANGE: &str = "; Change Tool[previous_extruder] -> Tool[next_extruder] (layer [layer_num])\n{\n\"M109 S\" + new_filament_temp + \" T\" + next_extruder + \"\n\";\n\"T\" + next_extruder + \"\n\";\n}";

#[test]
fn a_start_gcode_is_told_of_the_prints_tool_changes() {
    // The Guider 3 Ultra's, which primes one nozzle or both by it.
    let started = |layers: &[&[usize]]| {
        let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
            machine_start_gcode: Some(
                "{if total_toolchanges < 1}\n; one\n{else}\n; [total_toolchanges]\n{endif}\n; {has_wipe_tower}"
                    .into(),
            ),
            ..tool
        });
        let text = in_filaments(layers, &settings).0;
        let at = text.lines().position(|line| line == "; false").unwrap();
        text.lines().nth(at - 2).unwrap().to_owned()
    };
    assert_eq!(started(&[&[0, 1], &[1, 0]]), "; 2");
    assert_eq!(started(&[&[0], &[0]]), "; one");
    // With a tower.
    let settings = PrintSettings {
        machine_start_gcode: Some("; {has_wipe_tower}".into()),
        ..basic()
    };
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let tower = [line((20.0, 0.0), (30.0, 0.0), Role::PrimeTower)];
    let layer = Layer {
        tower: &tower,
        ..one_layer(&part, &[0..1], &[])[0]
    };
    assert!(print(&[layer], &settings).0.contains("\n; true\n"));
}

/// Where the print starts with a filament made for support, the start
/// G-code loads and purges with the first that is not
/// (`initial_no_support_extruder`), and the first layer's is changed to
/// after it, from that one.
#[test]
fn a_print_starting_with_support_is_primed_with_the_models_filament() {
    let settings = |support: &[&str]| {
        let [first, other] = two_tools(Some(
            "; Change {previous_extruder} -> {next_extruder}\nT{next_extruder}",
        ));
        [first, other.clone(), other].map(|mut tool| {
            tool.machine_start_gcode = Some(
                "; start {initial_extruder} {initial_no_support_tool}\n\
                 T{initial_no_support_extruder}"
                    .into(),
            );
            let flags = support.iter().map(|flag| Value::text(*flag)).collect();
            tool.variables.set_list("filament_is_support", flags);
            tool
        })
    };
    let said = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| line.starts_with("; start") || line.starts_with("; Change"))
            .take(2)
            .map(str::to_owned)
            .collect()
    };
    // Filament 1 is on the model from the second layer, filament 0 from the
    // third: the first of them, not the last.
    let layers: &[&[usize]] = &[&[2], &[2, 1], &[1, 0]];
    let started = |support: &[&str]| said(&in_filaments(layers, &settings(support)).0);
    assert_eq!(
        started(&["0", "0", "1"]),
        ["; start 2 1", "; Change 1 -> 2"]
    );
    // Starting with a filament of the model, or with none on the plate, as
    // it is; a list too short goes by its first.
    assert_eq!(
        started(&["0", "1", "0"]),
        ["; start 2 2", "; Change 2 -> 2"]
    );
    assert_eq!(
        started(&["1", "1", "1"]),
        ["; start 2 2", "; Change 2 -> 2"]
    );
    assert_eq!(started(&["1", "0"]), ["; start 2 1", "; Change 1 -> 2"]);
    // One copy after another: the first copy's alone.
    let copies = copies_in_filaments(&[2, 1], 2, &settings(&["0", "0", "1"]));
    assert_eq!(said(&copies)[0], "; start 2 2");
}

#[test]
fn a_tool_change_goes_through_the_printers_own_gcode() {
    let (text, summary) = in_filaments(&[&[0, 1], &[1, 0]], &two_tools(Some(CHANGE)));
    assert_eq!(summary.tool_changes, 2);
    // The print opens with the template for its first tool, from the tool
    // the start G-code chose, before the first layer.
    let opening = from(&text, "; custom gcode start", 8);
    assert_eq!(
        opening[..7],
        [
            "; custom gcode start",
            "; Change Tool0 -> Tool0 (layer -1)",
            "M109 S220 T0",
            "T0",
            "; custom gcode end",
            ";_FORCE_RESUME_FAN_SPEED",
            "; filament start",
        ]
    );
    assert_eq!(opening[7], "M104 S220 T0 ; set nozzle temperature");

    // The change on the first layer: pull the filament right back, end the
    // old filament, cool its tool, run the template, set the fan back to
    // the layer's speed, start the new one.
    let first = text.split(";LAYER_CHANGE").nth(1).unwrap();
    let change: Vec<&str> = first
        .lines()
        .skip_while(|line| *line != "; filament end")
        .take(10)
        .collect();
    assert_eq!(
        change,
        [
            "; filament end",
            "M104 S70 T0 ; set nozzle temperature ;cooldown",
            "; custom gcode start",
            "; Change Tool0 -> Tool1 (layer 0)",
            "M109 S250 T1",
            "T1",
            "; custom gcode end",
            "M106 S0",
            "; filament start",
            "M104 S250 T1 ; set nozzle temperature",
        ]
    );
    let pulled: f64 = first
        .lines()
        .skip_while(|line| *line != ";TYPE:Outer wall")
        .take_while(|line| *line != "; filament end")
        .filter(|line| line.starts_with("G1 E-"))
        .filter_map(|line| word(line, 'E'))
        .sum();
    assert!((pulled + 10.0).abs() < 1e-9, "pulled back {pulled}");
    // The template names the tool, so it is not named again.
    assert_eq!(text.lines().filter(|line| *line == "T1").count(), 1);

    // On the second layer tool 0 comes back: what was pulled out of it is
    // pushed back in, and it prints at its own temperature and flow.
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    assert!(second.contains("; Change Tool1 -> Tool0 (layer 1)"));
    assert!(second.contains("M104 S210 T0 ; set nozzle temperature"));
    let back = second
        .lines()
        .skip_while(|line| *line != "M104 S210 T0 ; set nozzle temperature")
        .find(|line| line.starts_with("G1 E") && !line.starts_with("G1 E-"));
    assert_eq!(word(back.unwrap(), 'E'), Some(10.0), "{back:?}");
    // Tool 1 lays 10% less plastic for the same line.
    let fed = |part: &str, y: f64| -> f64 {
        part.lines()
            .filter(|line| line.starts_with("G1 X30.000") && word(line, 'Y') == Some(y))
            .filter_map(|line| word(line, 'E'))
            .sum()
    };
    let (thin, full) = (fed(first, 0.0), fed(second, 0.0));
    assert!((thin / full - 0.9).abs() < 1e-3, "{thin} against {full}");
    // Tool 1 is not needed again after the second layer, so it is switched off.
    assert!(second.contains("M104 S0 T1 ; set nozzle temperature ;cooldown"));
}

#[test]
fn the_tool_is_named_when_the_profile_does_not() {
    let silent = "; swapping\n";
    let (text, _) = in_filaments(&[&[0, 1]], &two_tools(Some(silent)));
    let layer = text.split(";LAYER_CHANGE").nth(1).unwrap();
    // After the fan is set back, as the reference writes the tool's
    // command after its `;_FORCE_RESUME_FAN_SPEED` (GCode.cpp
    // `set_extruder`).
    let after: Vec<&str> = from(layer, "; swapping", 4);
    assert_eq!(after[..2], ["; swapping", "; custom gcode end"]);
    assert!(after[2].starts_with("M106 S"), "{after:?}");
    assert_eq!(after[3], "T1");
    // With no template at all, the tool is simply selected.
    let (text, summary) = in_filaments(&[&[0, 1]], &two_tools(None));
    assert_eq!(summary.tool_changes, 1);
    assert!(text.lines().any(|line| line == "T1") && !text.contains("custom gcode"));
    // A template that needs something unknown stops the export.
    let broken = two_tools(Some("{no_such_thing}"));
    let error = write_tools(&mut Vec::new(), &[], &broken);
    assert!(error.is_ok(), "nothing to print, nothing to expand");
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let plan = [
        one_layer(&loops, &[0..1], &[])[0],
        Layer {
            filament: 1,
            ..one_layer(&loops, &[0..1], &[])[0]
        },
    ];
    let error = write_tools(&mut Vec::new(), &plan, &broken).unwrap_err();
    assert!(
        error.to_string().contains("change_filament_gcode"),
        "{error}"
    );
}

#[test]
fn a_template_move_to_where_the_head_already_is_is_kept() {
    // The H2D's tool-change G-code moves to its wipe-avoid spot and, in
    // its resume branch (M622 J1), moves there again with the same
    // feedrate: a line of no length. The reference's CoolingBuffer once
    // dropped such a line whole when its F was the one already set
    // (EdgeSlicer PR #973 now keeps it, minus the F). This engine writes
    // a template as it is expanded and never reads it back for cooling,
    // so the line stays, F and all; so does the F-only line, which the
    // reference may drop. Checked between printed moves on layers that
    // are slowed for cooling.
    const RESUME: &str =
        "G1 X200 Y20 F30000\nM622 J1\nG1 X200 F30000\nM623\nG1 F30000\nT[next_extruder]";
    let settings = two_tools(Some(RESUME)).map(|tool| PrintSettings {
        slow_down_for_layer_cooling: true,
        slow_down_layer_time: 60.0,
        slow_down_min_speed: 1.0,
        ..tool
    });
    let (text, summary) = in_filaments(&[&[0, 1], &[1, 0]], &settings);
    assert_eq!(summary.slowed_layers, 2);
    for layer in 1..=2 {
        let part = text.split(";LAYER_CHANGE").nth(layer).unwrap();
        let lines: Vec<&str> = part.lines().collect();
        let start = lines
            .iter()
            .position(|line| *line == "; custom gcode start")
            .unwrap();
        // Printed moves on both sides of the change.
        let printed =
            |line: &&str| line.starts_with("G1 X") && word(line, 'E').is_some_and(|e| e > 0.0);
        assert!(lines[..start].iter().any(printed), "layer {layer}");
        assert!(lines[start..].iter().any(printed), "layer {layer}");
        assert_eq!(
            lines[start + 1..start + 7],
            [
                "G1 X200 Y20 F30000",
                "M622 J1",
                "G1 X200 F30000",
                "M623",
                "G1 F30000",
                if layer == 1 { "T1" } else { "T0" },
            ],
            "layer {layer}"
        );
    }
}

#[test]
fn a_layer_laid_again_slower_tells_its_gcodes_the_same() {
    // A slowed layer is laid twice; the second time its change G-code was
    // told that the filament the layer ends with is the one in hand, so one
    // that asks (Qidi's, which cut and unload `[current_extruder]`) did
    // nothing. A count a G-code keeps for itself goes on by one a change.
    const ASKS: &str = "{if current_extruder != next_extruder}\n\
        ; unload [current_extruder] load [next_extruder] at {layer_num}\nT[next_extruder]\n{endif}\n\
        {if toolchange_count == 1}{global changes = 0}{else}{changes = changes + 1}{endif}; count {changes}";
    let said = |time: f64| -> (Vec<String>, usize) {
        let settings = two_tools(Some(ASKS)).map(|tool| PrintSettings {
            slow_down_for_layer_cooling: true,
            slow_down_layer_time: time,
            slow_down_min_speed: 1.0,
            ..tool
        });
        let (text, summary) = in_filaments(&[&[0, 1], &[1, 0], &[0, 1]], &settings);
        let lines = text
            .lines()
            .filter(|line| line.starts_with("; unload") || line.starts_with("; count"));
        (lines.map(str::to_owned).collect(), summary.slowed_layers)
    };
    let (once, none) = said(0.0);
    let (twice, all) = said(60.0);
    assert_eq!((none, all), (0, 3));
    assert_eq!(
        once.iter()
            .filter(|line| line.starts_with("; unload"))
            .count(),
        3
    );
    assert_eq!(twice, once);
}

#[test]
fn a_change_after_a_timelapse_is_told_where_the_head_was() {
    // The picture's template moves the head, and a change right after it was
    // told to go back to X0 Y0 (GCode.cpp `set_extruder`,
    // `x_after_toolchange`).
    const BACK: &str = "T[next_extruder]\n; back to X[x_after_toolchange] Y[y_after_toolchange]";
    let said = |picture: Option<&str>| -> Vec<String> {
        let settings = two_tools(Some(BACK)).map(|tool| PrintSettings {
            time_lapse: picture
                .map(|template| (template.to_owned(), Timelapse::LayerStart { bambu: true })),
            ..tool
        });
        let (text, _) = in_filaments(&[&[0, 1], &[0, 1], &[0, 1]], &settings);
        let lines = text.lines().filter(|line| line.starts_with("; back to"));
        lines.map(str::to_owned).collect()
    };
    let plain = said(None);
    // The second layer's change comes after what the second tool laid.
    assert_eq!(plain[2], "; back to X30 Y0", "{plain:?}");
    assert_eq!(said(Some("G1 X-48.2 F30000\nM971 S11")), plain);
}

#[test]
fn each_filament_s_lines_are_slowed_by_its_own_settings() {
    // CoolingBuffer.cpp `PerExtruderAdjustments`: the second filament asks
    // for a minute, out of reach, and goes down to its own slowest speed;
    // the first asks for nothing the layer does not have already.
    let mut settings = two_tools(None).map(|tool| PrintSettings {
        slow_down_for_layer_cooling: true,
        slow_down_layer_time: 0.1,
        slow_down_min_speed: 5.0,
        ..tool
    });
    let slowest = |text: &str, tool: usize| -> f64 {
        let layer = text.split(";LAYER_CHANGE").nth(2).unwrap();
        // The second layer starts with the tool the first ended with.
        let (one, other) = layer.split_once("\nT0\n").unwrap();
        let mut feed = 0.0;
        let mut slowest = f64::INFINITY;
        for line in [other, one][tool].lines() {
            feed = word(line, 'F').unwrap_or(feed);
            if line.starts_with("G1 X") && word(line, 'E').is_some_and(|e| e > 0.0) {
                slowest = slowest.min(feed);
            }
        }
        slowest
    };
    let asked: [&[usize]; 2] = [&[0, 1], &[1, 0]];
    let (plain, summary) = in_filaments(&asked, &settings);
    assert_eq!(summary.slowed_layers, 0);
    settings[1].slow_down_layer_time = 60.0;
    settings[1].slow_down_min_speed = 7.0;
    let (slowed, summary) = in_filaments(&asked, &settings);
    assert_eq!(summary.slowed_layers, 2);
    assert_eq!(slowest(&slowed, 0), slowest(&plain, 0));
    assert_eq!(slowest(&slowed, 1), 420.0);
    // Whichever of them the layer starts with.
    settings.swap(0, 1);
    settings[0].slow_down_for_layer_cooling = true;
    let (slowed, _) = in_filaments(&asked, &settings);
    assert_eq!(slowest(&slowed, 0), 420.0);
    assert!(slowest(&slowed, 1) > 420.0);
}

#[test]
fn after_a_change_the_fan_is_set_back_to_the_layer_s_speed() {
    // The fan is off on the first layer and on from the second, where the
    // change is made after the first filament's wall.
    let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        close_fan_the_first_x_layers: 1,
        fan_min_speed: 100.0,
        fan_max_speed: 100.0,
        ..tool
    });
    let (text, _) = in_filaments(&[&[0], &[0, 1]], &settings);
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let fans: Vec<&str> = (second.lines())
        .skip_while(|line| !line.starts_with("; Change Tool0 -> Tool1"))
        .take_while(|line| !line.starts_with(";TYPE:"))
        .filter(|line| line.starts_with("M106"))
        .collect();
    // The layer's speed after the change, not the first layer's that was
    // in force when the layer began.
    assert_eq!(fans, ["M106 S255"], "{second}");
}

#[test]
fn a_tool_wanted_again_soon_is_not_cooled() {
    // Filament 1, 2 and 1 again on one layer, timed as a printer runs it:
    // tool 0 is wanted again within its 30 s preheat, after walls that
    // take 20 s a layer.
    let timed = |settings: PrintSettings| PrintSettings {
        outer_wall_speed: 2.0,
        initial_layer_speed: 2.0,
        limits: Some(edge_time::Limits {
            flavor: edge_time::Flavor::Klipper,
            max_extruding: 5000.0,
            ..edge_time::Limits::default()
        }),
        ..settings
    };
    let settings = two_tools(Some(CHANGE)).map(timed);
    let (text, _) = in_filaments(&[&[0], &[0, 1, 0]], &settings);
    let lines: Vec<&str> = text.lines().collect();
    let at = |wanted: &str| lines.iter().position(|line| line.starts_with(wanted));
    let away = at("; Change Tool0 -> Tool1").unwrap();
    let back = at("; Change Tool1 -> Tool0").unwrap();
    // Its cooldown is taken out, as the reference's post-processor takes
    // it out, and it is told its temperature before it is put away.
    assert!(
        !text.contains("T0 ; set nozzle temperature ;cooldown"),
        "{text}"
    );
    assert!(lines[..back].contains(&"; removed M104"));
    let preheat = at("M104 S210 T0 ; preheat T0").unwrap_or_else(|| panic!("{text}"));
    assert!(preheat < away, "{text}");
}

#[test]
fn the_next_tool_is_warmed_ahead_of_its_turn() {
    // One tool prints for a long time before the other is wanted: a slow
    // wall, 160 mm at 2 mm/s.
    // The file is timed as a printer runs it, which takes knowing the printer.
    let slow = |settings: PrintSettings| PrintSettings {
        outer_wall_speed: 2.0,
        initial_layer_speed: 2.0,
        limits: Some(edge_time::Limits {
            flavor: edge_time::Flavor::Klipper,
            max_extruding: 5000.0,
            ..edge_time::Limits::default()
        }),
        ..settings
    };
    let [a, b] = two_tools(Some(CHANGE));
    let settings = [slow(a), slow(b)];
    let loops = [wall(0.0, 0.0, 40.0, 0), wall(50.0, 0.0, 10.0, 0)];
    let fill = [line((20.0, 0.0), (30.0, 0.0), Role::SolidInfill)];
    let plan = [
        one_layer(&loops, &[0..1, 1..2], &[])[0],
        Layer {
            filament: 1,
            ..one_layer(&[], &[], &fill)[0]
        },
    ];
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let preheat = text
        .lines()
        .position(|line| line.starts_with("M104 S250 T1 ; preheat T1 time:"))
        .expect("no preheat line");
    let change = text
        .lines()
        .position(|line| line.starts_with("; Change Tool0 -> Tool1"))
        .unwrap();
    // By as many degrees more or less as asked for (`delta_temperature`);
    // the change is told what it prints at.
    let less = settings.clone().map(|settings| PrintSettings {
        preheat_delta: -30.0,
        ..settings
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &less).unwrap();
    let cooler = String::from_utf8(out).unwrap();
    assert!(
        cooler.contains("\nM104 S220 T1 ; preheat T1 time:"),
        "{cooler}"
    );
    assert!(cooler.contains("\nM109 S250 T1\n"), "{cooler}");
    // Before the change, and after the long wall has started.
    let wall_start = text
        .lines()
        .position(|line| line == ";TYPE:Outer wall")
        .unwrap();
    assert!(wall_start < preheat && preheat < change);
    // No preheating when idle tools are not cooled in the first place.
    let warm = settings.map(|settings| PrintSettings {
        standby_temperature_delta: None,
        ..settings
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &warm).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("preheat") && !text.contains("cooldown"));
    // A filament's own idle temperature counts as cooling its tool: it is
    // preheated again, and only it (GCode.cpp `OozePrevention`,
    // GCodeProcessor.cpp: the preheat goes by `ooze_prevention`).
    let [a, b] = warm;
    let idle = [
        a,
        PrintSettings {
            idle_temperature: Some(150.0),
            ..b
        },
    ];
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &idle).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("; preheat T1") && !text.contains("cooldown"),
        "{text}"
    );
}

#[test]
fn an_idle_tool_waits_at_its_filaments_idle_temperature() {
    // Tool 0 waits at its filament's 170 °C, not 150 below its own; tool 1
    // has none and waits 150 below; the delta need not be set at all.
    let [a, b] = two_tools(Some(CHANGE));
    let settings = [
        PrintSettings {
            idle_temperature: Some(170.0),
            standby_temperature_delta: None,
            ..a
        },
        b,
    ];
    let (text, _) = in_filaments(&[&[0, 1], &[1, 0], &[0, 1]], &settings);
    let first = text.split(";LAYER_CHANGE").nth(1).unwrap();
    assert!(
        first.contains("M104 S170 T0 ; set nozzle temperature ;cooldown"),
        "{first}"
    );
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    assert!(second.contains("M104 S90 T1 ; set nozzle temperature ;cooldown"));
}

#[test]
fn the_prime_tower_is_printed_first_and_its_first_line_slowly() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let mut slow = line((40.0, 40.0), (60.0, 40.0), Role::PrimeLine);
    slow.flow = Flow::new(0.5, 0.2, 0.4).unwrap();
    let tower = [slow, line((60.0, 40.6), (40.0, 40.6), Role::PrimeTower)];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            ram: None,
            enter: &[],
            before: None,
            wipe: None,
            tower: &tower,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let (text, _) = print(&layers, &basic());
    // Named once though it has two roles, and ahead of the part.
    assert_eq!(
        features(&text),
        ["Prime tower", "Outer wall", "Prime tower", "Outer wall"]
    );
    // A third of the speed for the first line: of the first layer's 30 mm/s,
    // then of the 90 mm/s the tower is held to.
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let feeds: Vec<f64> = second
        .lines()
        .filter(|line| line.contains(" Y40.") && line.contains(" E"))
        .filter_map(|line| word(line, 'F'))
        .collect();
    assert_eq!(feeds, [(0.33 * 90.0 * 60.0_f64).round(), 5400.0]);
    assert_eq!(
        feed_of(&text, "Prime tower"),
        Some((0.33 * 30.0 * 60.0_f64).round())
    );
}

#[test]
fn the_tower_is_laid_at_its_own_acceleration_above_the_first_layer() {
    // GCode.cpp `append_tcr2`, `tower_acceleration`.
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let tower = [line((60.0, 40.6), (40.0, 40.6), Role::PrimeTower)];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            tower: &tower,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let at = |own: f64, default: f64| -> Vec<Option<String>> {
        let settings = PrintSettings {
            acceleration_form: AccelerationForm::PrintTravel,
            default_acceleration: default,
            initial_layer_acceleration: 500.0,
            outer_wall_acceleration: 5000.0,
            travel_acceleration: 12000.0,
            prime_tower_acceleration: own,
            ..basic()
        };
        let (text, _) = print(&layers, &settings);
        text.split(";LAYER_CHANGE")
            .skip(1)
            .map(|layer| {
                let tower = layer.split(";TYPE:Prime tower").next().unwrap();
                (tower.lines().rev())
                    .find(|line| line.starts_with("M204 P"))
                    .map(str::to_owned)
            })
            .collect()
    };
    let said = |value: &str| Some(format!("M204 P{value}"));
    assert_eq!(at(7000.0, 10000.0)[1], said("7000"));
    assert_eq!(at(0.0, 10000.0)[1], said("10000"));
    // Never where the accelerations are the printer's own.
    assert!(at(7000.0, 0.0)[1].as_deref() != Some("M204 P7000"));
}

#[test]
fn the_tower_s_own_lines_are_joined_without_pulling_the_filament_back() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    // A frame, a line across it, and a wall, or a loop of the brim, cut by a
    // gap into two pieces; and two lines of the brim that are not one loop.
    for (parts, crossed) in [
        ([ExtrusionPath::TOWER_WALL; 2], 1),
        ([ExtrusionPath::TOWER_BRIM, ExtrusionPath::TOWER_BRIM_ON], 1),
        ([ExtrusionPath::TOWER_BRIM; 2], 0),
    ] {
        let frame = ExtrusionPath {
            points: [
                (40.0, 40.0),
                (60.0, 40.0),
                (60.0, 50.0),
                (40.0, 50.0),
                (40.0, 40.0),
            ]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
            ..line((0.0, 0.0), (1.0, 0.0), Role::PrimeTower)
        };
        let across = line((45.0, 42.0), (45.0, 48.0), Role::PrimeTower);
        let piece = |part: u32, from: (f64, f64), to: (f64, f64)| ExtrusionPath {
            part,
            ..line(from, to, Role::PrimeTower)
        };
        let tower = [
            frame,
            across,
            piece(parts[0], (39.0, 39.0), (61.0, 39.0)),
            piece(parts[1], (61.0, 41.0), (61.0, 51.0)),
        ];
        let layers: Vec<Layer<'_>> = [0.2, 0.4]
            .into_iter()
            .map(|z| Layer {
                z,
                ram: None,
                enter: &[],
                before: None,
                wipe: None,
                tower: &tower,
                ..one_layer(&part, &[0..1], &[])[0]
            })
            .collect();
        let (text, _) = print(&layers, &basic());
        let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
        let on_tower: Vec<&str> = second
            .lines()
            .skip_while(|line| *line != ";TYPE:Prime tower")
            .take_while(|line| *line != ";TYPE:Outer wall")
            .collect();
        // Up to the last of its lines, before the travel back to the part.
        let last = on_tower
            .iter()
            .rposition(|line| line.contains(" X") && line.contains(" E0."))
            .unwrap();
        let on_tower = &on_tower[..=last];
        // Pulled back once only, to cross the gap, at 10 mm/s.
        let pulls: Vec<usize> = (on_tower.iter().enumerate())
            .filter(|(_, line)| line.starts_with("G1 E-"))
            .map(|(at, _)| at)
            .collect();
        assert_eq!(pulls.len(), crossed, "{on_tower:#?}");
        for pull in pulls {
            assert!(on_tower[pull + 1].ends_with(" F600"), "{on_tower:#?}");
        }
        // Not lifted between its lines either.
        assert!(
            !on_tower.iter().any(|line| line.contains(" Z")),
            "{on_tower:#?}"
        );
    }
}

#[test]
fn a_new_nozzle_lays_its_block_on_the_tower_move_by_move() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let strokes = [
        TowerStroke::Lay(at(43.0, 40.0), 29.7),
        TowerStroke::Retract,
        TowerStroke::Move(at(38.5, 40.0), Some(10.0)),
        TowerStroke::Move(at(40.0, 40.0), None),
        TowerStroke::Unretract,
        TowerStroke::Lay(at(60.0, 40.0), 29.7),
        TowerStroke::Lay(at(60.0, 40.6), 29.7),
        TowerStroke::Lay(at(40.0, 40.6), 33.75),
    ];
    let flow = Flow::new(0.5, 0.2, 0.4).unwrap();
    let layer = Layer {
        wipe: Some(TowerWipe {
            cool: None,
            start: at(40.0, 40.0),
            load: &[],
            strokes: &strokes,
            flow,
            wipe_path: &[],
            sides: None,
        }),
        ..one_layer(&part, &[0..1], &[])[0]
    };
    let settings = PrintSettings {
        retraction_length: 0.8,
        retraction_speed: 30.0,
        filament_flow_ratio: 0.95,
        ..basic()
    };
    let (text, _) = print(&[layer], &settings);
    let lines: Vec<&str> = text.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.starts_with("G1 X43.000 Y40.000 E"))
        .unwrap();
    // Each line at its own speed, with as much plastic as its own
    // cross-section holds: no flow ratio, as the reference's tower writes it.
    let area = std::f64::consts::PI * 1.75 * 1.75 / 4.0;
    let e = word(lines[first], 'E').unwrap();
    assert!(
        (e - 3.0 * flow.mm3_per_mm() / area).abs() < 1e-5,
        "{}",
        lines[first]
    );
    assert_eq!(word(lines[first], 'F'), Some(1782.0));
    // The filament pulled back and pushed on by its retraction length at
    // its speed, with the moves between at theirs and nothing else.
    assert_eq!(
        lines[first + 1..first + 6],
        [
            "G1 E-0.80000 F1800",
            "G1 X38.500 Y40.000 F600",
            &format!("G1 X40.000 Y40.000 F{:.0}", settings.travel_speed * 60.0),
            "G1 E0.80000 F1800",
            "G1 X60.000 Y40.000 E0.76013 F1782",
        ]
    );
    assert_eq!(word(lines[first + 6], 'F'), None);
    assert_eq!(word(lines[first + 7], 'F'), Some(2025.0));
}

#[test]
fn a_tree_branch_s_wall_is_laid_hook_first() {
    // A support line that ends at (10, 0), then a branch's wall whose
    // hook starts at (14, 0) and whose far end, at (12, 0), is the nearer.
    let before = line((0.0, 0.0), (10.0, 0.0), Role::Support);
    let mut hooked = line((14.0, 0.0), (14.0, 1.0), Role::Support);
    hooked.points.extend(
        [(20.0, 1.0), (20.0, -1.0), (12.0, -1.0), (12.0, 0.0)].map(|(x, y)| Point2::from_mm(x, y)),
    );
    let supports = [before, hooked];
    let part = [wall(50.0, 50.0, 10.0, 0)];
    let layer = Layer {
        support: &supports,
        ..one_layer(&part, &[0..1], &[])[0]
    };
    let (text, _) = print(&[layer], &basic());
    let at = |wanted: &str| {
        text.lines()
            .position(|line| line.starts_with(wanted))
            .unwrap_or_else(|| panic!("no line starting {wanted}"))
    };
    // It is gone to at its hook and ends at its far end.
    let hook = at("G1 X14.000 Y0.000");
    let end = at("G1 X12.000 Y0.000 E");
    assert!(hook < end);
    assert!(!text.lines().nth(hook).unwrap().contains(" E"));

    // A plain support line with its ends far apart is still taken from
    // whichever end is nearer.
    let supports = [
        line((0.0, 0.0), (10.0, 0.0), Role::Support),
        line((40.0, 0.0), (12.0, 0.0), Role::Support),
    ];
    let layer = Layer {
        support: &supports,
        ..one_layer(&part, &[0..1], &[])[0]
    };
    let (text, _) = print(&[layer], &basic());
    assert!(text.contains("G1 X40.000 Y0.000 E"));
}

/// `extrude_support` lays a body's walls before what is in them, whatever
/// is nearer (`no_sort`), though walls may begin anywhere and lines not.
#[test]
fn a_support_s_walls_go_down_before_what_is_in_them() {
    let mut ring = line((30.0, 10.0), (20.0, 10.0), Role::Support);
    ring.points
        .extend([(20.0, 0.0), (30.0, 0.0), (30.0, 10.0)].map(|(x, y)| Point2::from_mm(x, y)));
    ring.part = ExtrusionPath::ROUND;
    // Beside the nozzle, which comes from the left.
    let mut within = line((11.0, 5.0), (29.0, 5.0), Role::Support);
    let order = |within: &ExtrusionPath| {
        let supports = [
            line((0.0, 5.0), (10.0, 5.0), Role::Support),
            ring.clone(),
            within.clone(),
        ];
        let part = [wall(50.0, 50.0, 10.0, 0)];
        let layer = Layer {
            support: &supports,
            ..one_layer(&part, &[0..1], &[])[0]
        };
        let (text, _) = print(&[layer], &basic());
        let at = |start: &str| {
            text.find(start)
                .unwrap_or_else(|| panic!("{start} in {text}"))
        };
        at("G1 X20.000 Y0.000 E") < at("G1 X29.000 Y5.000 E")
    };
    assert!(!order(&within));
    within.in_turn = true;
    assert!(order(&within));
}

/// Gap fill all round between two walls is a loop (VariableWidth.cpp
/// `variable_width`), begun where the nozzle is nearest and stopped short by
/// the seam gap (`GCode::extrude_loop`), wherever its line begins. A gap line
/// that ends elsewhere has an end to begin at.
#[test]
fn gap_fill_all_round_begins_where_the_nozzle_is() {
    let before = line((0.0, 5.0), (10.0, 5.0), Role::GapFill);
    let mut ring = line((30.0, 10.0), (20.0, 10.0), Role::GapFill);
    (ring.points)
        .extend([(20.0, 0.0), (30.0, 0.0), (30.0, 10.0)].map(|(x, y)| Point2::from_mm(x, y)));
    let laid = |ring: &ExtrusionPath| -> Vec<String> {
        let gaps = [before.clone(), ring.clone()];
        let settings = PrintSettings {
            seam_gap: 0.25,
            ..basic()
        };
        let (text, _) = print(&one_layer(&[], &[], &gaps), &settings);
        (moves(&text).filter(|line| line.starts_with("G1 X2") || line.starts_with("G1 X3")))
            .map(str::to_owned)
            .collect()
    };
    let all_round = laid(&ring);
    assert!(
        all_round[0].starts_with("G1 X20.000 Y5.000"),
        "{all_round:?}"
    );
    assert!(!all_round[0].contains(" E"), "{all_round:?}");
    assert!(
        all_round[5].starts_with("G1 X20.000 Y5.250 E"),
        "{all_round:?}"
    );
    ring.points.pop();
    let open = laid(&ring);
    assert!(
        open[0].starts_with("G1 X30.000 Y") && !open[0].contains(" E"),
        "{open:?}"
    );
}

/// `GCode::extrude_loop`: the walls of the older trees' branches are loops,
/// begun where the nozzle is nearest and stopped short by the seam gap.
#[test]
fn a_support_s_loop_begins_nearest_and_stops_short() {
    let before = line((0.0, 5.0), (10.0, 5.0), Role::Support);
    let mut ring = line((30.0, 10.0), (20.0, 10.0), Role::Support);
    ring.points
        .extend([(20.0, 0.0), (30.0, 0.0), (30.0, 10.0)].map(|(x, y)| Point2::from_mm(x, y)));
    ring.part = ExtrusionPath::ROUND;
    let with = |ring: &ExtrusionPath, arc_fitting: bool| {
        let supports = [before.clone(), ring.clone()];
        let part = [wall(50.0, 50.0, 10.0, 0)];
        let layer = Layer {
            support: &supports,
            ..one_layer(&part, &[0..1], &[])[0]
        };
        let settings = PrintSettings {
            seam_gap: 0.25,
            arc_fitting,
            ..basic()
        };
        print(&[layer], &settings)
    };
    let (text, summary) = with(&ring, false);
    let laid: Vec<&str> = moves(&text)
        .filter(|line| line.starts_with("G1 X2") || line.starts_with("G1 X3"))
        .collect();
    assert!(laid[0].starts_with("G1 X20.000 Y5.000"), "{laid:?}");
    assert!(!laid[0].contains(" E"), "{laid:?}");
    assert!(laid[5].starts_with("G1 X20.000 Y5.250 E"), "{laid:?}");
    let part = 40.0 - 0.25;
    let volume = (10.0 + 40.0 - 0.25 + part) * flow().mm3_per_mm();
    assert!((summary.filament_mm3 - volume).abs() < 1e-9);

    // A round one is laid as arcs from there, as far.
    let corner = |step: i32| {
        let turn = f64::from(step) * std::f64::consts::TAU / 100.0;
        Point2::from_mm(25.0 + 5.0 * turn.cos(), 5.0 + 5.0 * turn.sin())
    };
    ring.points = (0..=100).map(corner).collect();
    let (straight, arced) = (with(&ring, false), with(&ring, true));
    assert!(!straight.0.contains("G3 X") && arced.0.contains("G3 X"));
    let apart = straight.1.filament_mm3 - arced.1.filament_mm3;
    assert!(apart.abs() < 0.01 * flow().mm3_per_mm(), "{apart}");
}

#[test]
fn a_tool_changed_where_it_is_goes_round_the_tower_to_its_gap() {
    // A tower from 40 x 40 to 60 x 60, its gap on the left at y 50.
    let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        tower_envelope: Some([40.0, 40.0, 60.0, 60.0]),
        bed: Some([0.0, 0.0, 200.0, 200.0]),
        ..tool
    });
    let loops = [wall(100.0, 100.0, 10.0, 0)];
    let fill = [line((100.0, 30.0), (110.0, 30.0), Role::SolidInfill)];
    let tower = [line((42.0, 50.0), (58.0, 50.0), Role::PrimeTower)];
    let enter = [Point2::from_mm(38.5, 50.0), Point2::from_mm(40.25, 50.0)];
    let layer = one_layer(&loops, &[0..1], &[])[0];
    let plan = [
        layer,
        Layer {
            z: 0.4,
            paths: &fill,
            ..layer
        },
        Layer {
            z: 0.4,
            filament: 1,
            enter: &enter,
            before: None,
            tower: &tower,
            loops: &[],
            islands: &[],
            ..layer
        },
    ];
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let after: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("; Change Tool0 -> Tool1"))
        .take_while(|line| !line.starts_with("G1 X38.500 Y50.000"))
        .filter(|line| line.starts_with("G1 X"))
        .collect();
    // From the fill, below and right of the tower, round its box grown by
    // 2 mm the shorter way: to its right side, down to the corner, along
    // its foot, up its left side to level with the gap, then in.
    let ends: Vec<(f64, f64)> = after
        .iter()
        .map(|line| (word(line, 'X').unwrap(), word(line, 'Y').unwrap()))
        .collect();
    assert_eq!(ends.len(), 4, "{after:#?}");
    assert!((ends[0].0 - 62.0).abs() < 1e-3, "{after:#?}");
    assert_eq!(
        ends[1..],
        [(62.0, 38.0), (38.0, 38.0), (38.0, 50.0)],
        "{after:#?}"
    );

    // As high as the change left it all the way in: up 1.5 mm from the
    // layer's 0.4, which the move after G91 says and not a height of 1.5.
    let lifting = format!("{CHANGE}\nG91\nG1 Z1.5 F1800\nG90");
    let settings = settings.map(|tool| PrintSettings {
        change_filament_gcode: Some(lifting.clone()),
        ..tool
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let heights: Vec<f64> = text
        .lines()
        .skip_while(|line| !line.starts_with("; Change Tool0 -> Tool1"))
        .skip_while(|line| *line != "G90")
        .take_while(|line| !line.starts_with("G1 X58.000 Y50.000 E"))
        .filter_map(|line| word(line, 'Z'))
        .collect();
    let (down, held) = heights.split_last().unwrap();
    assert_eq!(*down, 0.4, "{heights:?}");
    assert!(
        !held.is_empty() && held.iter().all(|z| (z - 1.9).abs() < 1e-9),
        "{heights:?}"
    );
}

#[test]
fn what_the_tool_in_use_lays_on_the_tower_first_comes_before_its_change() {
    let settings = |minimum: f64| {
        two_tools(Some(CHANGE)).map(|tool| PrintSettings {
            prime_tower: true,
            z_hop: 0.4,
            retraction_minimum_travel: minimum,
            retraction_length: 0.8,
            retraction_speed: 30.0,
            ..tool
        })
    };
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let part = |part: u32, from, to| ExtrusionPath {
        part,
        ..line(from, to, Role::PrimeTower)
    };
    let fill = part(ExtrusionPath::TOWER_FILL, (41.0, 45.0), (55.0, 45.0));
    let wall_line = part(ExtrusionPath::TOWER_WALL, (40.0, 40.0), (60.0, 40.0));
    let ram = [line((42.0, 50.0), (50.0, 50.0), Role::PrimeTower)];
    let enter = [Point2::from_mm(41.5, 47.0), Point2::from_mm(41.0, 49.0)];
    let text_of = |before: &[ExtrusionPath], own_way: bool, minimum: f64| {
        let plan = [
            one_layer(&loops, &[0..1], &[])[0],
            Layer {
                filament: 1,
                ram: Some(Ram {
                    lines: &ram,
                    speed: 50.0,
                    moves: &[],
                    park: Point2::from_mm(50.0, 51.0),
                }),
                enter: &enter,
                before: Some(crate::TowerBefore {
                    lines: before,
                    first_speed: false,
                    own_way,
                }),
                ..one_layer(&loops, &[0..1], &[])[0]
            },
        ];
        let mut out = Vec::new();
        write_tools(&mut out, &plan, &settings(minimum)).unwrap();
        String::from_utf8(out).unwrap()
    };
    let at = |text: &str, wanted: &str| {
        text.lines()
            .position(|line| line.starts_with(wanted))
            .unwrap_or_else(|| panic!("no line starting {wanted}"))
    };
    // In through the gap, the fill, on to the block's corner at 120 mm/s,
    // the ram, and then the change.
    let first = std::slice::from_ref(&fill);
    let near = text_of(first, false, 50.0);
    let order = [
        at(&near, "G1 X41.500 Y47.000"),
        at(&near, "G1 X55.000 Y45.000 E"),
        at(&near, "G1 X41.000 Y49.000 F7200"),
        at(&near, "G1 X50.000 Y50.000 E"),
        at(&near, "; Change Tool0 -> Tool1"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    // No longer a way than a travel may be without: as it is.
    assert_eq!(order[2], order[1] + 1);
    // Else as for any travel, straight up before it sets off and down where
    // it arrives.
    let after = |text: &str, laid: &str, count: usize| -> Vec<String> {
        let laid = at(text, laid);
        (text.lines().skip(laid + 1).take(count))
            .map(str::to_owned)
            .collect()
    };
    let begins = |lines: &[String], wanted: &[&str]| {
        assert!(
            (lines.iter().zip(wanted)).all(|(line, wanted)| line.starts_with(wanted)),
            "{lines:?}"
        );
    };
    begins(
        &after(&text_of(first, false, 2.0), "G1 X55.000 Y45.000 E", 5),
        &[
            "G1 E-0.8",
            "G1 Z0.6",
            "G1 X41.000 Y49.000",
            "G1 Z0.2",
            "G1 E0.8",
        ],
    );
    // A banded tower's own way off its wall is only pulled back for, however
    // short it is.
    let walled = [fill, wall_line];
    begins(
        &after(&text_of(&walled, true, 50.0), "G1 X60.000 Y40.000 E", 3),
        &["G1 E-0.8", "G1 X41.000 Y49.000", "G1 E0.8"],
    );
    // From the corner to where the ram starts, 1.4 mm on, is the tower's own
    // move too: the filament is pushed on already, and nothing is lifted
    // (WipeTower2.cpp `toolchange_Unload`).
    for own_way in [true, false] {
        let text = text_of(&walled, own_way, 1.0);
        let corner = at(&text, "G1 X41.000 Y49.000");
        let then: Vec<&str> = text.lines().skip(corner + 1).collect();
        let pushed = then.iter().position(|line| line.starts_with("G1 E0.8"));
        let next = &then[pushed.unwrap() + 1..];
        assert!(next[0].starts_with("G1 X42.000 Y50.000"), "{next:?}");
        assert!(!next[0].contains(['Z', 'E']), "{next:?}");
        assert!(next[1].starts_with("G1 X50.000 Y50.000 E"), "{next:?}");
    }
}

#[test]
fn a_rammed_filament_is_laid_by_the_tool_being_put_away() {
    let [a, b] = two_tools(Some(CHANGE));
    let settings = [a, b].map(|tool| PrintSettings {
        prime_tower: true,
        ..tool
    });
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    // A ramming line 1 mm wide and 2.6 mm long on the tower, at 104 mm/s.
    let mut rammed = line((40.75, 40.85), (43.35, 40.85), Role::PrimeTower);
    rammed.flow = Flow::new(1.0, 0.2, 0.4).unwrap();
    let ram = [rammed];
    let mut slow = line((43.35, 41.1), (60.0, 41.1), Role::PrimeLine);
    slow.flow = Flow::new(0.5, 0.2, 0.4).unwrap();
    let tower = [slow];
    // In through the gap to a point inside, then to the block's corner.
    let enter = [Point2::from_mm(40.25, 41.45), Point2::from_mm(39.75, 40.25)];
    let plan = [
        one_layer(&loops, &[0..1], &[])[0],
        Layer {
            filament: 1,
            ram: Some(Ram {
                lines: &ram,
                speed: 104.0,
                moves: &[],
                park: Point2::from_mm(43.35, 41.85),
            }),
            enter: &enter,
            before: None,
            wipe: None,
            tower: &tower,
            ..one_layer(&loops, &[0..1], &[])[0]
        },
    ];
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let at = |wanted: &str| {
        text.lines()
            .position(|line| line.starts_with(wanted))
            .unwrap_or_else(|| panic!("no line starting {wanted}"))
    };
    let change = at("; Change Tool0 -> Tool1");
    // The ram comes before the change, so the old tool lays it: at its
    // own width and speed, and with as much plastic as the line holds.
    let laid = at("G1 X43.350 Y40.850 E");
    assert!(laid < change);
    // It comes in through the gap and by the block's corner to the ram's
    // start (WipeTower2.cpp `toolchange_Unload`).
    let (gap, corner, start) = (
        at("G1 X40.250 Y41.450"),
        at("G1 X39.750 Y40.250"),
        at("G1 X40.750 Y40.850"),
    );
    assert!(gap < corner && corner < start && start < laid);
    let rammed = text.lines().nth(laid).unwrap();
    assert_eq!(word(rammed, 'F'), Some(104.0 * 60.0));
    let volume = 2.6 * 0.2 * (1.0 - 0.2 * (1.0 - std::f64::consts::FRAC_PI_4));
    let area = std::f64::consts::PI * 1.75 * 1.75 / 4.0;
    assert!(
        (word(rammed, 'E').unwrap() - volume / area).abs() < 1e-4,
        "{rammed}"
    );
    assert!(text.lines().take(laid).any(|line| line == ";WIDTH:1.000"));
    // The tool then moves clear of it, slowly, and is put away there.
    let parked = at("G1 X43.350 Y41.850");
    assert!(laid < parked && parked < change);
    assert_eq!(word(text.lines().nth(parked).unwrap(), 'F'), Some(2400.0));
    // And the planner's queue is let run empty before the change, as the
    // reference's unload ends (`G4 S0`; `M400` on Klipper, since
    // aceRage/EdgeSlicer#875).
    let synced = at("G4 S0");
    assert!(parked < synced && synced < change);
    // Changed over the tower, the new tool starts where the ram stopped,
    // without going out of the tower to come in again through the gap
    // in its wall: the reference's block goes on from there (GCode.cpp
    // `append_tcr2` routes only a tool changed where it was).
    let first = at("G1 X60.000 Y41.100 E");
    assert!(change < first);
    assert_eq!(text.matches("G1 X40.250 Y41.450").count(), 1);
    // The old tool's count has the ram in it.
    let (_, summary) = (0, write_tools(&mut Vec::new(), &plan, &settings).unwrap());
    assert!(summary.filament_mm3 > volume);

    // With nothing rammed the old tool goes to where the new one starts.
    let plain = [
        plan[0],
        Layer {
            ram: None,
            ..plan[1]
        },
    ];
    let mut out = Vec::new();
    write_tools(&mut out, &plain, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("G1 X43.350 Y40.850 E") && !text.contains(";WIDTH:1.000"));

    // Asked to, the ram is pushed out at the ramming pressure advance, set
    // once the nozzle is at its start, in the firmware's own words to four
    // places, and the filament's own is set back once the ram is done
    // (WipeTower2.cpp `toolchange_Unload`, `disable_linear_advance_value`).
    for (klipper, reprap, wanted, back) in [
        (
            true,
            false,
            "SET_PRESSURE_ADVANCE ADVANCE=0.0200",
            "SET_PRESSURE_ADVANCE ADVANCE=0.0450",
        ),
        (false, true, "M572 D0 S0.0200", "M572 D0 S0.0450"),
        (false, false, "M900 K0.0200", "M900 K0.0450"),
    ] {
        let advanced = settings.clone().map(|tool| PrintSettings {
            ram_advance: Some(0.02),
            pressure_advance: Some(0.045),
            klipper,
            reprap,
            ..tool
        });
        let mut out = Vec::new();
        write_tools(&mut out, &plan, &advanced).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let set = lines.iter().position(|line| *line == wanted).unwrap();
        assert!(lines[set - 1].starts_with("G1 X40.750 Y40.850"));
        // Before the ram, after the nozzle has come down to it.
        let ram = (lines.iter())
            .position(|line| line.starts_with("G1 X43.350 Y40.850 E"))
            .unwrap();
        assert!(set < ram, "{:?}", &lines[set..=ram]);
        assert!(lines[set + 1..ram].iter().all(|line| !line.contains(" X")));
        assert_eq!(lines.iter().filter(|line| **line == wanted).count(), 1);
        // And back to the filament's own straight after the ram.
        let restored = lines.iter().position(|line| *line == back).unwrap();
        assert!(restored > ram, "{:?}", &lines[ram..=restored]);
        assert_eq!(lines.iter().filter(|line| **line == back).count(), 1);
    }
    // Where the filament's start G-code sets pressure advance, the ram's
    // is sent and that G-code is left to set it back.
    let scripted = settings.clone().map(|tool| PrintSettings {
        ram_advance: Some(0.02),
        pressure_advance: None,
        klipper: true,
        acceleration_form: AccelerationForm::Klipper,
        filament_start_gcode: Some("SET_PRESSURE_ADVANCE ADVANCE=0.03".into()),
        ..tool
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &scripted).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("SET_PRESSURE_ADVANCE ADVANCE=0.0200\n"));
    // Where nothing in the file sets it, the printer's own is left alone:
    // a Snapmaker U1's is found by its flow calibration and no profile
    // carries it, so a value sent for the ram would stay for good.
    let calibrated = settings.clone().map(|tool| PrintSettings {
        ram_advance: Some(0.02),
        pressure_advance: None,
        klipper: true,
        acceleration_form: AccelerationForm::Klipper,
        ..tool
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &calibrated).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("PRESSURE_ADVANCE") && !text.contains("M900"));
    assert!(
        text.contains("G1 X43.350 Y40.850 E"),
        "the ram itself stays"
    );
    // Not where the profile does not ask.
    let left = settings.clone().map(|tool| PrintSettings {
        ram_advance: None,
        ..tool
    });
    let mut out = Vec::new();
    write_tools(&mut out, &plan, &left).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("PRESSURE_ADVANCE") && !text.contains("M900"));
}

/// A 10 mm plate with a 20 mm wall on the layer above it: the wall is over
/// the plate along two sides near the corner at the origin and over air
/// along the rest.
fn wall_over_a_smaller_plate(settings: &PrintSettings, measured: bool) -> String {
    let beneath = square(0.0, 0.0, 10.0);
    wall_over(settings, if measured { &beneath } else { &[] }, None)
}

fn square(x: f64, y: f64, side: f64) -> [ExPolygon; 1] {
    [ExPolygon {
        contour: wall(x, y, side, 0).polygon,
        holes: Vec::new(),
    }]
}

/// The same wall over `beneath`, of which `held_by` holds it up.
fn wall_over(
    settings: &PrintSettings,
    beneath: &[ExPolygon],
    held_by: Option<&[ExPolygon]>,
) -> String {
    let plate = [wall(0.0, 0.0, 10.0, 0)];
    // The wall's middle is 0.225 mm inside the part's edge.
    let above = [wall(0.225, 0.225, 19.55, 0)];
    let layer = |z: f64, loops, below, held_by| Layer {
        given: None,
        pass: None,
        region: None,
        z,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops,
        islands: &[0..1],
        paths: &[],
        shelter: &[],
        below,
        held_by,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let layers = [
        layer(0.2, &plate[..], &[][..], None),
        layer(0.4, &above[..], beneath, held_by),
    ];
    let (text, _) = print(&layers, settings);
    // The second layer, without the end of the print, which stops the fan.
    let layer = text.split(";Z:0.400").nth(1).unwrap();
    layer.split("M106 S0").next().unwrap().to_string()
}

fn overhanging() -> PrintSettings {
    PrintSettings {
        outer_wall_speed: 200.0,
        bridge_speed: 25.0,
        bridge_flow: 0.8,
        overhang_speeds: [
            FloatOrPercent::Value(0.0),
            FloatOrPercent::Value(50.0),
            FloatOrPercent::Value(30.0),
            FloatOrPercent::Value(10.0),
        ],
        overhang_fan: Some(OverhangFan {
            speed: 100.0,
            at: Some(0.5),
        }),
        // A layer fan that is the same however long the layer takes.
        fan_min_speed: 20.0,
        fan_max_speed: 20.0,
        reduce_fan_stop_start_freq: true,
        close_fan_the_first_x_layers: 0,
        full_fan_speed_layer: 0,
        ..basic()
    }
}

/// The speeds lines are laid at in features named `kind`, in mm/s.
fn speeds_in(text: &str, kind: &str) -> Vec<f64> {
    let (mut on, mut speed, mut found) = (false, 0.0, Vec::new());
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            on = name == kind;
        } else if line.starts_with("G1 ") {
            speed = word(line, 'F').map_or(speed, |set| set / 60.0);
            if on && word(line, 'X').is_some() && word(line, 'E').is_some_and(|fed| fed > 0.0) {
                found.push(speed);
            }
        }
    }
    found
}

#[test]
fn a_wall_thinner_than_the_narrowest_line_goes_at_a_speed_of_its_own() {
    let wide = |y: f64, width: f64| ExtrusionPath {
        flow: Flow::new(width, 0.2, 0.4).unwrap(),
        ..line((0.0, y), (20.0, y), Role::ExternalPerimeter)
    };
    // The narrowest line of a 0.4 nozzle on this layer is 0.383 mm wide.
    let lines = [wide(0.0, 0.45), wide(2.0, 0.3), wide(4.0, 0.385)];
    let speeds = |fine_detail| {
        let settings = PrintSettings {
            initial_layer_speed: 100.0,
            fine_detail,
            ..basic()
        };
        let (text, _) = print(&one_layer(&[], &[], &lines), &settings);
        speeds_in(&text, "Outer wall")
    };
    assert_eq!(speeds(None), [100.0; 3]);
    assert_eq!(speeds(Some((0.34, 50.0))), [100.0, 50.0, 100.0]);
    assert_eq!(speeds(Some((0.34, 120.0))), [100.0; 3]);
    // Out of a resonance band the thin wall goes down, not up past its own.
    let settings = PrintSettings {
        initial_layer_speed: 200.0,
        fine_detail: Some((0.34, 100.0)),
        resonance_avoidance: Some((70.0, 120.0)),
        ..basic()
    };
    let (text, _) = print(&one_layer(&[], &[], &lines), &settings);
    assert_eq!(speeds_in(&text, "Outer wall"), [200.0, 70.0, 200.0]);
    // Fill as thin as that is no wall.
    let fill = [ExtrusionPath {
        role: Role::GapFill,
        ..wide(2.0, 0.3)
    }];
    let settings = PrintSettings {
        initial_layer_infill_speed: 100.0,
        fine_detail: Some((0.34, 50.0)),
        ..basic()
    };
    let (text, _) = print(&one_layer(&[], &[], &fill), &settings);
    assert_eq!(speeds_in(&text, "Gap infill"), [100.0]);
}

/// What was too thin to be printed of the layer beneath does not hold the
/// wall up, but its speed still goes by how far it is over the whole of it.
#[test]
fn a_wall_over_what_was_not_printed_hangs_over_air() {
    let (whole, part) = (square(0.0, 0.0, 20.0), square(0.0, 0.0, 10.0));
    let settings = PrintSettings {
        enable_overhang_speed: true,
        ..overhanging()
    };
    let text = |held_by| wall_over(&settings, &whole, held_by);
    // It goes on as the outer wall the layer beneath ended with.
    assert!(features(&text(None)).is_empty());
    let held = text(Some(&part[..]));
    assert_eq!(features(&held), ["Overhang wall", "Outer wall"]);
    // Nothing of it holds the wall up.
    assert_eq!(features(&text(Some(&[]))), ["Overhang wall"]);
    // As far as over a layer beneath that ends there.
    let over_part = wall_over(&settings, &part, None);
    assert!(over_air_mm(&held) > 50.0, "{}", over_air_mm(&held));
    assert!((over_air_mm(&held) - over_air_mm(&over_part)).abs() < 0.01);
}

/// How long the overhang walls of a print are, in mm.
fn over_air_mm(text: &str) -> f64 {
    let (mut on, mut at, mut length) = (false, (0.0, 0.0), 0.0);
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            on = name == "Overhang wall";
        } else if line.starts_with("G1 ") {
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if on && word(line, 'E').is_some_and(|fed| fed > 0.0) {
                length += (to.0 - at.0).hypot(to.1 - at.1);
            }
            at = to;
        }
    }
    length
}

/// How fast the overhang walls of a wall 20 mm square over `beneath` go.
fn speeds_over(settings: &PrintSettings, beneath: &[ExPolygon]) -> Vec<f64> {
    let mut speeds = speeds_in(&wall_over(settings, beneath, None), "Overhang wall");
    assert!(!speeds.is_empty());
    speeds.sort_by(f64::total_cmp);
    speeds.dedup();
    speeds
}

/// Two bars with a gap between them that a wall goes straight across.
fn bars() -> Vec<ExPolygon> {
    let bar = |x: f64| {
        let mut bar = square(x, -1.0, 22.0);
        let middle = scaled(x + 1.0);
        for point in &mut bar[0].contour.points {
            point.x = if point.x < middle {
                scaled(x)
            } else {
                scaled(x + 7.0)
            };
        }
        bar
    };
    [bar(-1.0), bar(14.0)].concat()
}

#[test]
fn a_curve_over_air_goes_at_its_own_speed_and_a_straight_line_at_the_bridges() {
    let own = |speed: FloatOrPercent| PrintSettings {
        enable_overhang_speed: true,
        inner_wall_speed: 100.0,
        curve_speed: Some(speed),
        ..overhanging()
    };
    let without = PrintSettings {
        curve_speed: None,
        ..own(FloatOrPercent::Value(1.0))
    };
    let corner = square(0.0, 0.0, 10.0);
    // Round a corner over air.
    assert_eq!(speeds_over(&without, &corner), [25.0]);
    assert_eq!(
        speeds_over(&own(FloatOrPercent::Value(12.0)), &corner),
        [12.0]
    );
    // A share of the inner walls' speed, which it is never above.
    assert_eq!(
        speeds_over(&own(FloatOrPercent::Percent(40.0)), &corner),
        [40.0]
    );
    assert_eq!(
        speeds_over(&own(FloatOrPercent::Value(150.0)), &corner),
        [100.0]
    );
    // From bar to bar it is held at both ends, though its seam is there.
    assert_eq!(
        speeds_over(&own(FloatOrPercent::Value(12.0)), &bars()),
        [25.0]
    );
    // With walls slowed over curled edges, at most the last of the
    // overhang speeds (10 mm/s).
    let curled = PrintSettings {
        slowdown_for_curled_perimeters: true,
        ..own(FloatOrPercent::Value(12.0))
    };
    assert_eq!(speeds_over(&curled, &corner), [10.0]);
    // The filament's own for it goes before it.
    let filament = PrintSettings {
        unsupported_speed: Some(7.0),
        ..own(FloatOrPercent::Value(12.0))
    };
    assert_eq!(
        speeds_over(&filament, &corner),
        speeds_over(
            &PrintSettings {
                curve_speed: None,
                ..filament.clone()
            },
            &corner
        )
    );
    // The fan is on all along, as it is without it.
    let text = wall_over(&own(FloatOrPercent::Value(12.0)), &corner, None);
    assert!(text.contains("M106 S255"));
}

#[test]
fn a_wall_over_air_is_as_thin_as_the_line_it_is_part_of() {
    // A wall 0.45 mm wide; over air its plastic makes a line of 0.36.
    let fastest = |narrowest: f64| {
        let settings = PrintSettings {
            bridge_speed: 90.0,
            fine_detail: Some((narrowest, 20.0)),
            ..overhanging()
        };
        let text = wall_over_a_smaller_plate(&settings, true);
        let speeds = speeds_in(&text, "Overhang wall");
        assert!(!speeds.is_empty());
        speeds.into_iter().fold(0.0, f64::max)
    };
    assert_eq!(fastest(0.34), 90.0);
    assert_eq!(fastest(0.45), 20.0);
}

#[test]
fn a_wall_over_air_is_bridged_and_cooled() {
    let text = wall_over_a_smaller_plate(&overhanging(), true);
    // It starts over the plate as the outer wall the layer below ended
    // with, so that kind is not named again until it comes back to it.
    assert_eq!(features(&text), ["Overhang wall", "Outer wall"]);
    assert!(!text.contains(";_FAN"), "no marker is left in the output");

    // The fan goes to full for the stretch over air and back to the
    // layer's 20% after it.
    let fans: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("M106"))
        .collect();
    assert_eq!(fans, ["M106 S255", "M106 S51"]);
    let at = |needle: &str| text.find(needle).unwrap();
    assert!(at("M106 S255") < at(";TYPE:Overhang wall"));
    assert!(at(";TYPE:Overhang wall") < at("M106 S51"));

    // Over the plate the wall goes at its own speed, over air at the
    // bridge's, with four fifths of the plastic.
    let mut kind = "";
    let (mut over_plate, mut over_air) = (Vec::new(), Vec::new());
    let (mut speed, mut at_point) = (0.0, None::<(f64, f64)>);
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        }
        if !line.starts_with("G1 ") {
            continue;
        }
        speed = word(line, 'F').unwrap_or(speed);
        let to = word(line, 'X').zip(word(line, 'Y'));
        if let (Some(feed), Some(from), Some(to)) = (word(line, 'E'), at_point, to)
            && feed > 0.0
        {
            let length = (to.0 - from.0).hypot(to.1 - from.1);
            let entry = (speed / 60.0, feed / length);
            if kind == "Overhang wall" {
                over_air.push(entry);
            } else {
                over_plate.push(entry);
            }
        }
        at_point = to.or(at_point);
    }
    assert!(over_air.iter().all(|(speed, _)| *speed <= 25.0));
    assert!(over_plate.iter().any(|(speed, _)| *speed == 200.0));
    let (plain, bridged) = (over_plate[0].1, over_air[0].1);
    assert!(
        (bridged / plain - 0.8).abs() < 1e-3,
        "{bridged} against {plain}"
    );
    // Between the two, where the wall is only part supported, it slows.
    assert!(
        over_plate
            .iter()
            .any(|(speed, _)| *speed < 200.0 && *speed >= 10.0),
        "{over_plate:?}"
    );
}

#[test]
fn overhangs_are_left_alone_when_asked_or_when_nothing_is_known() {
    // With nothing known of the layer beneath, the wall is as it was.
    let unmeasured = wall_over_a_smaller_plate(&overhanging(), false);
    assert!(features(&unmeasured).is_empty());
    assert!(!unmeasured.contains("M106"));

    // Every part of it switched off.
    let off = PrintSettings {
        detect_overhang_wall: false,
        enable_overhang_speed: false,
        overhang_fan: None,
        ..overhanging()
    };
    assert_eq!(wall_over_a_smaller_plate(&off, true), unmeasured);

    // Slowed but not bridged: one kind of line, more than one speed.
    let slowed = PrintSettings {
        detect_overhang_wall: false,
        overhang_fan: None,
        ..overhanging()
    };
    let text = wall_over_a_smaller_plate(&slowed, true);
    assert!(features(&text).is_empty());
    assert!(
        text.contains("F1500"),
        "over air it goes at the bridge's speed"
    );

    // A layer fan already at the overhang's speed is not touched.
    let windy = PrintSettings {
        fan_min_speed: 100.0,
        fan_max_speed: 100.0,
        ..overhanging()
    };
    let text = wall_over_a_smaller_plate(&windy, true);
    assert!(!text.contains("M106") && !text.contains(";_FAN"));
    assert!(text.contains(";TYPE:Overhang wall"));
}

#[test]
fn solid_over_infill_goes_at_its_own_bridge_speed() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [line((2.0, 2.0), (8.0, 2.0), Role::InternalBridge)];
    let settings = PrintSettings {
        bridge_speed: 40.0,
        internal_bridge_speed: FloatOrPercent::Percent(150.0),
        ..basic()
    };
    let second = |settings: &PrintSettings| {
        let layer = |z: f64| Layer {
            z,
            ..one_layer(&loops, &[0..1], &fill)[0]
        };
        let (text, _) = print(&[layer(0.2), layer(0.4)], settings);
        text.split(";Z:0.400").nth(1).unwrap().to_string()
    };
    let text = second(&settings);
    assert_eq!(features(&text), ["Outer wall", "Internal Bridge"]);
    let bridge = text.split(";TYPE:Internal Bridge").nth(1).unwrap();
    let speed = moves(bridge).find_map(|line| word(line, 'F')).unwrap();
    assert_eq!(speed, 60.0 * 60.0);
    // A speed given outright is used as it is.
    let fixed = PrintSettings {
        internal_bridge_speed: FloatOrPercent::Value(70.0),
        ..settings
    };
    let text = second(&fixed);
    let bridge = text.split(";TYPE:Internal Bridge").nth(1).unwrap();
    assert_eq!(
        moves(bridge).find_map(|line| word(line, 'F')),
        Some(70.0 * 60.0)
    );
}

#[test]
fn a_filaments_figures_are_found_by_its_place() {
    // The second of four filaments prints: a line is 5 mm³ a gram at
    // these figures, whatever it weighs the shares are its own.
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let layers = [0.2, 0.4, 0.6, 0.8].map(|z| Layer {
        z,
        filament: 1,
        ..one_layer(&loops, &[0..1], &[])[0]
    });
    let settings = PrintSettings {
        filament_density: Some(1250.0),
        filament_cost: 20.0,
        filaments: 4,
        config: vec![
            ("filament_cost".into(), "20,20,20,20".into()),
            ("filament_type".into(), "PLA;PLA;PLA;PLA".into()),
            ("time_cost".into(), "3".into()),
        ],
        ..basic()
    };
    let written = |settings: PrintSettings| {
        let mut out = Vec::new();
        write_tools(&mut out, &layers, &[settings.clone(), settings]).unwrap();
        String::from_utf8(out).unwrap()
    };
    let text = written(settings.clone());
    let figures = |start: &str| -> Vec<f64> {
        (text.lines().find_map(|line| line.strip_prefix(start)))
            .unwrap_or_else(|| panic!("no line starting {start:?}"))
            .split(", ")
            .map(|figure| figure.parse().unwrap())
            .collect()
    };
    let grams = figures("; filament used [g] = ");
    assert!(grams[1] > 1.0, "{grams:?}");
    assert_eq!(grams, [0.0, grams[1], 0.0, 0.0]);
    for start in ["; filament used [mm] = ", "; filament used [cm3] = "] {
        let used = figures(start);
        assert_eq!((used.len(), used[0], used[3]), (4, 0.0, 0.0));
        assert!(used[1] > 0.0);
    }
    // At 20 a kilogram.
    let cost = figures("; filament cost = ");
    assert!((cost[1] - grams[1] * 0.02).abs() < 0.006, "{cost:?}");
    assert_eq!(cost, [0.0, cost[1], 0.0, 0.0]);
    assert_eq!(figures("; total filament cost = "), [cost[1]]);
    // The layers' times stand ahead of them, first and last left out.
    let at = |needle: &str| text.find(needle).unwrap();
    let spread = at("\n; layer time spread: layers 2-3 of 4 (2 counted), min ");
    assert!(at("; EXECUTABLE_BLOCK_END") < spread && spread < at("; filament used [mm]"));
    assert!(!text.contains(";_"), "a mark was left in the file");

    // Not a price in a file that is not to have them, and nothing else gone.
    let mut quiet = settings;
    quiet.without_prices();
    let without = written(quiet);
    let priced = |line: &&str| !line.contains("cost");
    assert!(without.lines().all(|line| priced(&line)));
    assert!(without.lines().eq(text.lines().filter(priced)));
}

#[test]
fn the_file_is_laid_out_as_printers_expect() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let layer = |z: f64, filament: usize| Layer {
        z,
        filament,
        ..one_layer(&loops, &[0..1], &[])[0]
    };
    let settings = |density: f64| PrintSettings {
        filament_density: Some(density),
        nozzle_temperature_initial_layer: 215.0,
        bed_temperature_initial_layer: Some(65.0),
        config: vec![
            ("filament_density".into(), "1.24,1.27".into()),
            ("filament_type".into(), "PLA;PETG".into()),
            ("printable_area".into(), "0x0,270x0,270x270,0x270".into()),
        ],
        produced_at: Some("2026-11-10 at 07:21:37".into()),
        ..basic()
    };
    let mut out = Vec::new();
    write_tools(
        &mut out,
        &[layer(0.2, 0), layer(0.4, 0), layer(0.4, 1)],
        &[settings(1.24), settings(1.27)],
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();

    // The U1's host takes a file only from a slicer it knows by name.
    let produced = format!(
        "; generated by {} (EdgeSlicerRS {}) on 2026-11-10 at 07:21:37",
        edge_config::reference_producer(),
        env!("CARGO_PKG_VERSION")
    );
    assert!(produced.starts_with("; generated by OrcaSlicer "));
    let head: Vec<&str> = text.lines().take(9).collect();
    assert_eq!(
        head,
        [
            "; HEADER_BLOCK_START",
            produced.as_str(),
            "; total layer number: 2",
            "; filament_density: 1.24,1.27",
            "; max_z_height: 0.40",
            "; filament: 1,2",
            "; support_material_on_wipe_tower: 0",
            "; HEADER_BLOCK_END",
            "",
        ]
    );
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("no {needle:?} in the file"))
    };
    // Everything the printer runs lies between the two markers.
    assert!(at("; EXECUTABLE_BLOCK_START") < at("G1 "));
    assert!(text.rfind("G1 ").unwrap() < at("; EXECUTABLE_BLOCK_END"));
    // After it: what each filament used, the settings, and the totals.
    let tail = &text[at("; EXECUTABLE_BLOCK_END")..];
    let line = |start: &str| {
        tail.lines()
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("no line starting {start:?}"))
    };
    let used: Vec<f64> = line("; filament used [mm] = ")["; filament used [mm] = ".len()..]
        .split(", ")
        .map(|length| length.parse().unwrap())
        .collect();
    assert_eq!(used.len(), 2);
    assert!((used[0] - 2.0 * used[1]).abs() < 0.02, "{used:?}");
    assert!(line("; filament used [g] = ").contains(", "));
    let order = [
        "; CONFIG_BLOCK_START",
        "; filament_type = PLA;PETG",
        "; first_layer_bed_temperature = 65",
        "; bed_shape = 0x0,270x0,270x270,0x270",
        "; first_layer_temperature = 215",
        "; first_layer_height = 0.200",
        "; CONFIG_BLOCK_END",
        "; total filament used [g] = ",
        "; total filament change = 1",
        "; total layers count = 2",
        "; estimated printing time (normal mode) = ",
        "; estimated first layer printing time (normal mode) = ",
    ];
    let places: Vec<usize> = order.iter().map(|needle| at(needle)).collect();
    assert!(
        places.windows(2).all(|pair| pair[0] < pair[1]),
        "{places:?}"
    );

    // With no time given, none is made up.
    let (text, _) = print(&one_layer(&loops, &[0..1], &[]), &basic());
    let first = text.lines().nth(1).unwrap();
    assert!(first.ends_with(')') && !first.contains(" on "), "{first}");
    // Nor is a printer with no profile told its progress.
    assert!(!text.contains("M73"));
    assert!(!text.contains("CONFIG_BLOCK"));
}

#[test]
fn times_are_written_as_the_reference_writes_them() {
    assert_eq!(days_hours_minutes_seconds(19.4), "19s");
    assert_eq!(days_hours_minutes_seconds(632.0), "10m 32s");
    assert_eq!(days_hours_minutes_seconds(3_723.0), "1h 2m 3s");
    assert_eq!(days_hours_minutes_seconds(90_061.0), "1d 1h 1m 1s");
}

#[test]
fn progress_is_said_at_the_start_and_as_layers_go_by() {
    // Ten layers, each a 40 mm wall at 2 mm/s: twenty seconds a layer
    // and more, so the print is some minutes long.
    let settings = PrintSettings {
        outer_wall_speed: 2.0,
        initial_layer_speed: 2.0,
        ..profile(&[("start", "PRINT_START"), ("end", "PRINT_END")])
    };
    let text = printed(10, &settings);
    let said: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|line| line.strip_prefix("M73 P"))
        .map(|rest| {
            let (percent, minutes) = rest.split_once(" R").unwrap();
            (percent.parse().unwrap(), minutes.parse().unwrap())
        })
        .collect();
    assert!(said[0].0 == 0 && said[0].1 >= 3, "{said:?}");
    assert_eq!(said.last(), Some(&(100, 0)));
    assert!(said.len() >= 10, "{said:?}");
    assert!(
        said.windows(2)
            .all(|pair| pair[1].0 >= pair[0].0 && pair[1].1 <= pair[0].1),
        "{said:?}"
    );
    // The first comes before anything the printer is told to do, and
    // every other one before a layer.
    let lines: Vec<&str> = text.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.starts_with("M73"))
        .unwrap();
    assert_eq!(lines[first - 1], "; EXECUTABLE_BLOCK_START");
    assert_eq!(
        lines[lines.len()
            - 1
            - lines
                .iter()
                .rev()
                .position(|line| line.starts_with("M73"))
                .unwrap()
            + 1],
        "; EXECUTABLE_BLOCK_END"
    );
}

#[test]
fn a_wall_with_nothing_under_it_follows_the_curled_edge_setting() {
    // As the profile has it, a wall over air goes at the bridge's speed.
    let at_bridge_speed = wall_over_a_smaller_plate(&overhanging(), true);
    let speeds_of = |feature: &str, text: &str| -> Vec<f64> {
        let mut speeds = Vec::new();
        let (mut kind, mut speed) = ("", 0.0);
        for line in text.lines() {
            if let Some(name) = line.strip_prefix(";TYPE:") {
                kind = name;
            }
            if line.starts_with("G1 ") {
                speed = word(line, 'F').unwrap_or(speed);
                if kind == feature && word(line, 'E').is_some_and(|feed| feed > 0.0) {
                    speeds.push(speed / 60.0);
                }
            }
        }
        speeds
    };
    let over_air = |text: &str| speeds_of("Overhang wall", text);
    let speeds = over_air(&at_bridge_speed);
    assert!(speeds.contains(&25.0), "{speeds:?}");
    // With the setting on, at the last of the overhang speeds.
    let careful = PrintSettings {
        slowdown_for_curled_perimeters: true,
        ..overhanging()
    };
    let speeds = over_air(&wall_over_a_smaller_plate(&careful, true));
    assert!(
        !speeds.is_empty() && speeds.iter().all(|speed| *speed <= 10.0),
        "{speeds:?}"
    );
    // Not on the first layer over a raft, where nothing is measured and the
    // wall goes at the first layer's speed.
    let raft = PrintSettings {
        over_raft: vec![[0.4, 0.6].into()],
        ..careful
    };
    let text = wall_over_a_smaller_plate(&raft, true);
    assert!(over_air(&text).is_empty());
    // An outer wall as the one before, so its kind is not said again.
    let speeds = speeds_of("", &text);
    let first = raft.initial_layer_speed;
    assert!(
        first > 10.0 && !speeds.is_empty() && speeds.iter().all(|speed| *speed == first),
        "{speeds:?}"
    );
}

#[test]
fn a_wall_added_over_air_is_measured_like_any_other() {
    // Laid from the edge of the layer beneath out into the air
    // (`extra_perimeters_on_overhangs`).
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let added = [line((9.0, 5.0), (30.0, 5.0), Role::OverhangPerimeter)];
    let beneath = [ExPolygon {
        contour: wall(0.0, 0.0, 10.0, 0).polygon,
        holes: Vec::new(),
    }];
    let islands = [0..1];
    let under = one_layer(&loops, &islands, &[])[0];
    let layers = [
        under,
        Layer {
            z: 0.4,
            paths: &added,
            below: &beneath,
            ..under
        },
    ];
    let lengths = |curled: bool| {
        let settings = PrintSettings {
            slowdown_for_curled_perimeters: curled,
            ..overhanging()
        };
        let laid = laid_at(&print(&layers, &settings).0, "Overhang wall");
        let whole: f64 = laid.iter().map(|(_, length)| length).sum();
        assert!((whole - 21.0).abs() < 0.01, "{laid:?}");
        let at = |wanted: f64| -> f64 {
            (laid.iter().filter(|(speed, _)| *speed == wanted))
                .map(|(_, length)| length)
                .sum()
        };
        (at(25.0), at(10.0))
    };
    // At the bridge's speed, or with the setting on at the last of the
    // overhang speeds once it is clear of the layer beneath.
    assert!(lengths(false).0 > 19.0);
    let (bridge, slow) = lengths(true);
    assert!(slow > 19.0 && bridge < 2.0, "{bridge} {slow}");
}

/// The speeds and lengths of the lines laid in a feature.
fn laid_at(text: &str, feature: &str) -> Vec<(f64, f64)> {
    let (mut kind, mut speed, mut at) = ("", 0.0, (0.0, 0.0));
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        }
        if line.starts_with("G1 ") {
            speed = word(line, 'F').unwrap_or(speed);
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            let length = (to.0 - at.0).hypot(to.1 - at.1);
            if kind == feature && length > 0.0 && word(line, 'E').is_some_and(|feed| feed > 0.0) {
                found.push(((speed / 60.0).round(), length));
            }
            at = to;
        }
    }
    found
}

#[test]
fn a_wall_that_lands_on_support_is_laid_as_a_wall() {
    // A square wall 30 mm across; the layer beneath reaches under its first
    // 20 mm from the left, and 10 mm of it hang over air: 30 mm of wall with
    // the 0.2 mm under it at both ends that rest on half the nozzle's width.
    let walls = [wall(0.0, 0.0, 30.0, 0)];
    let square = |from: f64, side: f64| ExPolygon {
        contour: wall(from, from, side, 0).polygon,
        holes: Vec::new(),
    };
    let whole = square(-5.0, 40.0);
    let cut = |x: f64, width: f64| {
        let mut part = whole.clone();
        for point in &mut part.contour.points {
            point.x = scaled(if point.x < scaled(0.0) { x } else { x + width });
        }
        vec![part]
    };
    let beneath = cut(-5.0, 25.0);
    let lengths = |landing: Landing, on: bool, left_out: f64| {
        let settings = PrintSettings {
            over_support_surfaces: on,
            over_support_speed: 37.0,
            over_support_flow: 0.5,
            bridges_left_out: left_out,
            detect_overhang_wall: true,
            ..overhanging()
        };
        let layers: Vec<Layer> = (0..2)
            .map(|index| Layer {
                z: 0.2 * f64::from(index + 1),
                below: if index == 0 { &[] } else { &beneath },
                held_by: None,
                slabs: false,
                hanging: &[],
                outline: &[],
                landing: Some(&landing),
                ..one_layer(&walls, &[0..1], &[])[0]
            })
            .collect();
        let (text, _) = print(&layers, &settings);
        let of = |name: &str| -> f64 {
            (laid_at(&text, name).iter())
                .map(|(_, length)| length)
                .sum::<f64>()
                .round()
        };
        (of("Overhang wall"), of("Wall over support"), text)
    };
    let is = |found: (f64, f64, String), over_air: f64, on_support: f64| {
        assert_eq!((found.0, found.1), (over_air, on_support));
        found.2
    };
    let own = is(lengths(Landing::Nowhere, true, 0.0), 50.0, 0.0);
    // Off, where the support is does not matter.
    assert_eq!(own, is(lengths(Landing::Everywhere, false, 0.0), 50.0, 0.0));
    let landed = is(lengths(Landing::Everywhere, true, 0.0), 0.0, 50.0);
    assert!(
        (laid_at(&landed, "Wall over support").iter()).all(|(speed, _)| *speed == 37.0),
        "{landed}"
    );
    // Half of what the outer wall lays for each mm.
    let rate = |feature: &str| {
        let (mut kind, mut at, mut fed, mut long) = ("", (0.0, 0.0), 0.0, 0.0);
        for line in landed.lines() {
            kind = line.strip_prefix(";TYPE:").unwrap_or(kind);
            if line.starts_with("G1 ") {
                let to = (
                    word(line, 'X').unwrap_or(at.0),
                    word(line, 'Y').unwrap_or(at.1),
                );
                let length = f64::hypot(to.0 - at.0, to.1 - at.1);
                if let Some(feed) = word(line, 'E')
                    && kind == feature
                    && length > 1.0
                {
                    (fed, long) = (fed + feed, long + length);
                }
                at = to;
            }
        }
        fed / long
    };
    let share = rate("Wall over support") / rate("Outer wall");
    assert!((share - 0.5).abs() < 0.01, "{share}");
    // Only the right 5 mm held up: that side and 5 mm of each beside it.
    let right = || cut(25.0, 30.0);
    is(lengths(Landing::On(right()), true, 0.0), 10.0, 40.0);
    is(lengths(Landing::Off(right()), true, 0.0), 40.0, 10.0);
    // It turns two corners, so it is no bridge however long one may be.
    is(lengths(Landing::Everywhere, true, 100.0), 0.0, 50.0);
}

#[test]
fn a_straight_wall_short_enough_for_no_support_stays_a_bridge() {
    // The layer beneath with a slot 8 mm wide across it.
    let side = |x0: f64, x1: f64| ExPolygon {
        contour: Polygon {
            points: [(x0, -5.0), (x1, -5.0), (x1, 35.0), (x0, 35.0)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        },
        holes: Vec::new(),
    };
    let below = overhang::Below::new(&[side(-5.0, 10.0), side(18.0, 35.0)], 1.0).unwrap();
    let ground = overhang::Ground::new(&Landing::Everywhere).unwrap();
    let points = [Point2::from_mm(10.2, 0.0), Point2::from_mm(17.8, 0.0)];
    // 7.6 mm, and a line's width of 0.42 mm at each end: 8.44 mm.
    let landed = |points: &[Point2], bridgeable: f64| {
        let parts = ground.split(&below, points, 0.42, bridgeable);
        assert_eq!(parts.len(), 1);
        parts[0].1
    };
    assert!(landed(&points, 0.0));
    assert!(landed(&points, 8.4));
    assert!(!landed(&points, 8.5));
    // Nothing under one of its ends, or bent on the way: no bridge.
    assert!(landed(
        &[Point2::from_mm(10.2, 0.0), Point2::from_mm(15.0, 0.0)],
        8.5
    ));
    let bent = [points[0], Point2::from_mm(14.0, 0.3), points[1]];
    assert!(landed(&bent, 8.5));
}

#[test]
fn pressure_advance_goes_by_the_speed_and_flow_of_each_wall() {
    // 0.05 at no flow, a thousandth less for each mm³/s, 0.03 at 20.
    let model = AdvanceModel::read("0.05,0.0501,100\n0.03,20.0501,100").unwrap();
    let walls = [wall(1.0, 1.0, 18.0, 1), wall(0.0, 0.0, 20.0, 0)];
    let advances = |adaptive: bool, ratio: f64| -> Vec<f64> {
        let settings = PrintSettings {
            klipper: true,
            pressure_advance: Some(0.02),
            adaptive_advance: adaptive.then(|| AdaptiveAdvance {
                model: Some(model.clone()),
                bridges: 0.0,
                within: false,
            }),
            filament_flow_ratio: ratio,
            inner_wall_speed: 150.0,
            outer_wall_speed: 60.0,
            initial_layer_speed: 25.0,
            ..basic()
        };
        let layers: Vec<Layer> = (0..3)
            .map(|index| Layer {
                z: 0.2 * f64::from(index + 1),
                ..one_layer(&walls, &[0..2], &[])[0]
            })
            .collect();
        let (text, _) = print(&layers, &settings);
        assert!(!text.contains(";_ADVANCE"), "{text}");
        (text.lines())
            .filter_map(|line| line.strip_prefix("SET_PRESSURE_ADVANCE ADVANCE="))
            .map(|rest| rest.split(" ;").next().unwrap().parse().unwrap())
            .collect()
    };
    assert_eq!(advances(false, 1.0), [0.02]);
    // What a wall lays each second, by the model's straight line.
    let at = |speed: f64, ratio: f64| {
        let flow = speed * ratio * walls[0].flow.mm3_per_mm();
        ((0.05 - (flow - 0.0501) * 0.001) * 1000.0).round() / 1000.0
    };
    for ratio in [1.0, 0.8] {
        let (inner, outer, first) = (at(150.0, ratio), at(60.0, ratio), at(25.0, ratio));
        assert_eq!(
            advances(true, ratio),
            [0.02, first, inner, outer, inner, outer]
        );
    }
}

/// A print object by object, one square wall a copy: each in the filament
/// named, on `count` layers of its own.
fn copies_in_filaments(filaments: &[usize], count: usize, settings: &[PrintSettings]) -> String {
    let walls: Vec<ExtrusionLoop> = (0..filaments.len())
        .map(|at| wall(30.0 * at as f64, 0.0, 10.0, 0))
        .collect();
    let layers: Vec<Layer<'_>> = (filaments.iter().zip(&walls))
        .flat_map(|(filament, wall)| {
            (1..=count).map(move |number| Layer {
                z: 0.2 * number as f64,
                filament: *filament,
                loops: std::slice::from_ref(wall),
                islands: std::slice::from_ref(&(0..1)),
                ..one_layer(&[], &[], &[])[0]
            })
        })
        .collect();
    let mut settings = settings.to_vec();
    for own in &mut settings {
        own.plate.labels = (0..filaments.len())
            .map(|at| copy_at("a", at, at as u32 + 1, 30.0 * at as f64))
            .collect();
        own.plate.by_object = (0..filaments.len())
            .map(|copy| ObjectRun {
                copy,
                entries: copy * count..(copy + 1) * count,
                tower: None,
                nozzles: Vec::new(),
            })
            .collect();
    }
    let mut out = Vec::new();
    write_tools(&mut out, &layers, &settings).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn pressure_advance_is_set_again_after_a_change_between_two_copies() {
    // The first copy and the third in a filament whose value goes by the
    // flow, always the same here, and the second in one that has its own.
    let [mut first, mut other] = two_tools(None);
    (first.klipper, other.klipper) = (true, true);
    first.pressure_advance = Some(0.02);
    first.adaptive_advance = Some(AdaptiveAdvance {
        model: Some(AdvanceModel::read("0.05,0.0501,100\n0.03,20.0501,100").unwrap()),
        bridges: 0.0,
        within: false,
    });
    first.outer_wall_speed = 25.0;
    first.initial_layer_speed = 25.0;
    other.pressure_advance = Some(0.04);
    let text = copies_in_filaments(&[0, 1, 0], 2, &[first, other]);
    let set: Vec<&str> = (text.lines())
        .filter_map(|line| line.strip_prefix("SET_PRESSURE_ADVANCE ADVANCE="))
        .map(|rest| rest.split(" ;").next().unwrap())
        .collect();
    let measured = set[1];
    assert_ne!(measured, "0.02");
    // Its own value comes with each change to it, and the measured one with
    // the first line laid after.
    assert_eq!(set, ["0.02", measured, "0.04", "0.02", measured], "{text}");
}

#[test]
fn a_layer_is_sped_up_no_further_than_its_own_filament_melts() {
    use layer_time::{LayerTimeMode, LayerTimes};
    let [mut first, mut other] = two_tools(None);
    first.filament_max_volumetric_speed = 20.0;
    // What the walls lay at 50 mm/s, and a tenth more.
    let own = wall(0.0, 0.0, 10.0, 0).flow.mm3_per_mm();
    other.filament_max_volumetric_speed = 55.0 * own;
    for settings in [&mut first, &mut other] {
        settings.filament_flow_ratio = 1.0;
        settings.outer_wall_speed = 50.0;
        settings.slow_down_for_layer_cooling = false;
        settings.layer_times = Some(LayerTimes {
            mode: LayerTimeMode::SpeedUpAll,
            variation: 0.0,
            speedup: 1.0,
            slowdown: 0.0,
            increase: 0.0,
        });
    }
    // A short layer, and then one as long as four of them.
    let fastest = |filaments: &[usize]| -> Vec<f64> {
        let walls: Vec<[ExtrusionLoop; 2]> = (0..filaments.len())
            .map(|at| {
                let x = 60.0 * at as f64;
                [wall(x, 0.0, 10.0, 0), wall(x, 0.0, 40.0, 0)]
            })
            .collect();
        let layers: Vec<Layer<'_>> = (filaments.iter().zip(&walls))
            .flat_map(|(filament, walls)| {
                [0, 0, 1]
                    .into_iter()
                    .enumerate()
                    .map(|(index, long)| Layer {
                        z: 0.2 * (index + 1) as f64,
                        filament: *filament,
                        loops: &walls[long..long + 1],
                        islands: std::slice::from_ref(&(0..1)),
                        ..one_layer(&[], &[], &[])[0]
                    })
            })
            .collect();
        let mut settings = [first.clone(), other.clone()];
        for own in &mut settings {
            own.plate.labels = (0..filaments.len())
                .map(|at| copy_at("a", at, at as u32 + 1, 60.0 * at as f64))
                .collect();
            if filaments.len() > 1 {
                own.plate.by_object = (0..filaments.len())
                    .map(|copy| ObjectRun {
                        copy,
                        entries: copy * 3..(copy + 1) * 3,
                        tower: None,
                        nozzles: Vec::new(),
                    })
                    .collect();
            }
        }
        let mut out = Vec::new();
        write_tools(&mut out, &layers, &settings).unwrap();
        let text = String::from_utf8(out).unwrap();
        // The fastest wall line of each copy, by where it lies.
        let mut most = vec![0.0f64; filaments.len()];
        let (mut speed, mut laying) = (0.0, false);
        for line in text.lines() {
            laying = line
                .strip_prefix(";TYPE:")
                .map_or(laying, |kind| kind == "Outer wall");
            if !line.starts_with("G1 ") {
                continue;
            }
            speed = word(line, 'F').unwrap_or(speed);
            if let (true, Some(x), Some(_)) = (laying, word(line, 'X'), word(line, 'E')) {
                let copy = ((x / 60.0 + 0.1) as usize).min(most.len() - 1);
                most[copy] = most[copy].max((speed / 60.0f64).round());
            }
        }
        most
    };
    // The first filament's lines may go twice as fast, the other's a tenth
    // faster, whether the print starts in it or a copy does.
    assert_eq!(fastest(&[0]), [100.0]);
    assert_eq!(fastest(&[1]), [55.0]);
    assert_eq!(fastest(&[0, 1]), [100.0, 55.0]);
    assert_eq!(fastest(&[1, 0]), [55.0, 100.0]);
}

#[test]
fn walls_go_slower_over_corners_that_curled_up() {
    // Three square walls 0.42 mm wide: the first 20 mm across, the second
    // 0.3 mm outside it on every side, the third on top of the second.
    let walls = [
        [wall(0.3, 0.3, 20.0, 0)],
        [wall(0.0, 0.0, 20.6, 0)],
        [wall(0.0, 0.0, 20.6, 0)],
    ];
    let outline = |from: f64, side: f64| {
        [ExPolygon {
            contour: wall(from, from, side, 0).polygon,
            holes: Vec::new(),
        }]
    };
    let beneath = [outline(0.09, 20.42), outline(-0.21, 21.02)];
    let layers: Vec<Layer> = (walls.iter().enumerate())
        .map(|(index, walls)| Layer {
            z: 0.2 * (index + 1) as f64,
            below: index.checked_sub(1).map_or(&[], |below| &beneath[below]),
            ..one_layer(walls, &[0..1], &[])[0]
        })
        .collect();
    let speeds = |curled: bool| -> Vec<f64> {
        let settings = PrintSettings {
            slowdown_for_curled_perimeters: curled,
            overhang_speeds: [
                FloatOrPercent::Value(100.0),
                FloatOrPercent::Value(50.0),
                FloatOrPercent::Value(30.0),
                FloatOrPercent::Value(10.0),
            ],
            ..overhanging()
        };
        let (text, _) = print(&layers, &settings);
        let third = text.split(";Z:0.600").nth(1).unwrap();
        // The feature is named where it changes, two layers down.
        let third = format!(";TYPE:Outer wall\n{third}");
        (laid_at(&third, "Outer wall").iter())
            .map(|(speed, _)| *speed)
            .collect()
    };
    // The third lies wholly on the second, and has nothing to slow for
    // but the second's corners.
    let own = speeds(false);
    assert!(own.windows(2).all(|pair| pair[0] == pair[1]), "{own:?}");
    let careful = speeds(true);
    assert!(
        careful.iter().any(|speed| *speed < own[0] - 1.0),
        "{careful:?}"
    );
}

#[test]
fn an_edge_that_curled_up_waits_for_its_own_object() {
    // The same three walls, with another object's layer between the second
    // and the third: the curled corners are still beneath the third.
    let walls = [
        [wall(0.3, 0.3, 20.0, 0)],
        [wall(0.0, 0.0, 20.6, 0)],
        [wall(60.0, 0.0, 20.0, 0)],
        [wall(0.0, 0.0, 20.6, 0)],
    ];
    let outline = |x: f64, y: f64, side: f64| {
        [ExPolygon {
            contour: wall(x, y, side, 0).polygon,
            holes: Vec::new(),
        }]
    };
    let beneath = [
        outline(0.09, 0.09, 20.42),
        outline(59.79, -0.21, 20.42),
        outline(-0.21, -0.21, 21.02),
    ];
    let layers: Vec<Layer> = (walls.iter().zip([0.2, 0.4, 0.5, 0.6]).enumerate())
        .map(|(index, (walls, z))| Layer {
            z,
            below: index.checked_sub(1).map_or(&[], |below| &beneath[below]),
            ..one_layer(walls, &[0..1], &[])[0]
        })
        .collect();
    let settings = PrintSettings {
        slowdown_for_curled_perimeters: true,
        own_heights: true,
        overhang_speeds: [100.0, 50.0, 30.0, 10.0].map(FloatOrPercent::Value),
        ..overhanging()
    };
    let (text, _) = print(&layers, &settings);
    let last = text.split(";Z:0.600").nth(1).unwrap();
    let last = format!(";TYPE:Outer wall\n{last}");
    let speeds: Vec<f64> = (laid_at(&last, "Outer wall").iter())
        .map(|(speed, _)| *speed)
        .collect();
    assert!(speeds.iter().any(|speed| *speed < 199.0), "{speeds:?}");
}

#[test]
fn the_way_to_a_copy_of_a_pass_is_slowed_for_its_height() {
    let walls = [[wall(0.0, 0.0, 10.0, 0)], [wall(30.0, 0.0, 10.0, 0)]];
    let pass = Pass {
        anchor: 0.4,
        top: 0.45,
        height: 0.25,
    };
    let first = [walls[0][0].clone(), walls[1][0].clone()];
    let [first] = one_layer(&first, &[0..1, 1..2], &[]);
    let of_pass = |copy: usize| Layer {
        z: [0.4, 0.45][copy],
        pass: Some(pass),
        ..one_layer(&walls[copy], std::slice::from_ref(&(0..1)), &[])[0]
    };
    let mut settings = PrintSettings {
        travel_speed: 300.0,
        default_acceleration: 5000.0,
        travel_acceleration: 6000.0,
        height_slowdown: Some(crate::HeightSlowdown {
            start: 0.3,
            end: 0.4,
            speeds: [90.0, 50.0],
            accelerations: [4000.0, 1000.0],
        }),
        slow_down_for_layer_cooling: false,
        ..basic()
    };
    settings.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
    let (text, _) = print(&[first, of_pass(0), of_pass(1)], &settings);
    let pass = text.split(";LAYER_CHANGE").nth(2).unwrap();
    // The last lift goes to no line.
    let (pass, _) = pass.rsplit_once("; stop printing").unwrap();
    let most = (pass.lines())
        .filter(|line| line.contains(" X") || line.contains(" Z"))
        .filter_map(|line| line.split_once(" F")?.1.parse::<f64>().ok())
        .fold(0.0, f64::max);
    assert_eq!(most, 3000.0, "{pass}");
    assert!(pass.contains("1000") && !pass.contains("6000"), "{pass}");
}

#[test]
fn the_first_layers_without_a_fan_are_the_objects_own() {
    // The fan is off for three layers. Those of the file are a raft's two,
    // the gap over it with nothing of the object on it, and the object's.
    let walls = [wall(0.0, 0.0, 10.0, 0)];
    let support = [line((0.0, 5.0), (10.0, 5.0), Role::Support)];
    let [on] = one_layer(&walls, &[0..1], &[]);
    let raft = Layer {
        support: &support,
        ..one_layer(&[], &[], &[])[0]
    };
    let gap = Layer {
        around: &walls,
        ..one_layer(&[], &[], &[])[0]
    };
    let layers: Vec<Layer> = [raft, raft, gap, on, on, on]
        .into_iter()
        .zip(1..)
        .map(|(layer, number)| Layer {
            z: 0.2 * f64::from(number),
            ..layer
        })
        .collect();
    let fan_from = |own_layers: Vec<OwnLayers>| {
        let settings = PrintSettings {
            close_fan_the_first_x_layers: 3,
            fan_min_speed: 40.0,
            fan_max_speed: 40.0,
            own_layers,
            ..basic()
        };
        let (text, _) = print(&layers, &settings);
        // Set just ahead of the layer it is for.
        let before = text.split("M106 S102").next().unwrap();
        before.matches(";LAYER_CHANGE").count()
    };
    assert_eq!(fan_from(Vec::new()), 3);
    let own = OwnLayers {
        raft: 2,
        tops: [0.8, 1.0, 1.2].into(),
    };
    assert_eq!(fan_from(vec![own]), 4);
}

#[test]
fn each_copy_of_a_pass_has_its_own_supports_beneath() {
    // Two copies printed in one pass, over nothing but supports: the lower
    // one with none noted, so that its wall is a bridge, and the upper one
    // on them.
    let walls = [[wall(0.0, 0.0, 10.0, 0)], [wall(30.0, 0.0, 10.0, 0)]];
    let elsewhere = [ExPolygon {
        contour: wall(80.0, 80.0, 5.0, 0).polygon,
        holes: Vec::new(),
    }];
    let landings = [Landing::Nowhere, Landing::Everywhere];
    let pass = Pass {
        anchor: 0.4,
        top: 0.45,
        height: 0.25,
    };
    let first = [walls[0][0].clone(), walls[1][0].clone()];
    let [first] = one_layer(&first, &[0..1, 1..2], &[]);
    let of_pass = |copy: usize| Layer {
        z: [0.4, 0.45][copy],
        below: &elsewhere,
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: Some(&landings[copy]),
        pass: Some(pass),
        ..one_layer(&walls[copy], std::slice::from_ref(&(0..1)), &[])[0]
    };
    let mut settings = PrintSettings {
        over_support_surfaces: true,
        ..overhanging()
    };
    settings.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
    let (text, _) = print(&[first, of_pass(0), of_pass(1)], &settings);
    let pass = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let features: Vec<&str> = (pass.lines())
        .filter_map(|line| line.strip_prefix(";TYPE:"))
        .collect();
    assert_eq!(features, ["Overhang wall", "Wall over support"], "{pass}");
}

#[test]
fn a_bridge_line_is_slowed_where_it_ends_half_on_its_anchor() {
    // Two posts 10 mm apart, and lines across that reach either 3 mm onto
    // them or end right at the edge of the second.
    let post = |x: f64| {
        let mut contour = wall(0.0, 0.0, 10.0, 0).polygon;
        for point in &mut contour.points {
            point.x += scaled(x);
        }
        ExPolygon {
            contour,
            holes: Vec::new(),
        }
    };
    let beneath = [post(0.0), post(20.0)];
    let plate = [wall(0.0, 0.0, 10.0, 0)];
    let line = |y: f64, to: f64| ExtrusionPath {
        points: vec![
            Point2 {
                x: scaled(7.0),
                y: scaled(y),
            },
            Point2 {
                x: scaled(to),
                y: scaled(y),
            },
        ],
        role: Role::BridgeInfill,
        flow: flow(),
        in_turn: true,
        part: 0,
    };
    let settings = PrintSettings {
        bridge_speed: 80.0,
        ..overhanging()
    };
    let bridge = |to: f64| -> Vec<(f64, f64)> {
        let lines = [line(3.0, to)];
        let layers = [
            one_layer(&plate, &[0..1], &[])[0],
            Layer {
                z: 0.4,
                below: &beneath,
                ..one_layer(&[], &[], &lines)[0]
            },
        ];
        laid_at(&print(&layers, &settings).0, "Bridge")
    };
    // Well onto both, the whole of it goes at the bridge's speed.
    assert_eq!(bridge(23.0), [(80.0, 16.0)]);
    // Ending at the edge, half of the line there has nothing under it: at
    // half a width short of full support the speed is that of a line half
    // over air, for as far as that and a line and a half more.
    let slowed = bridge(20.0);
    assert_eq!(slowed.len(), 2, "{slowed:?}");
    assert_eq!((slowed[0].0, slowed[1].0), (80.0, 50.0));
    let width = flow().width;
    assert!((slowed[1].1 - 2.0 * width).abs() < 0.002, "{slowed:?}");
}

#[test]
fn a_wall_over_air_is_as_wide_as_an_inner_wall() {
    let classic = PrintSettings {
        over_air: crate::OverAirWidth {
            own: false,
            ..Default::default()
        },
        ..overhanging()
    };
    // An outer wall 0.42 mm wide with an inner wall of 0.45 mm behind
    // it, over a plate half their size.
    let narrow = Flow::new(0.42, 0.2, 0.4).unwrap();
    let plate = [wall(0.0, 0.0, 10.0, 0)];
    let above = [
        ExtrusionLoop {
            flow: narrow,
            ..wall(0.21, 0.21, 19.58, 0)
        },
        wall(0.64, 0.64, 18.72, 1),
    ];
    let beneath = [ExPolygon {
        contour: wall(0.0, 0.0, 10.0, 0).polygon,
        holes: Vec::new(),
    }];
    let layers = [
        Layer {
            z: 0.2,
            ..one_layer(&plate, &[0..1], &[])[0]
        },
        Layer {
            z: 0.4,
            below: &beneath,
            ..one_layer(&above, &[0..2], &[])[0]
        },
    ];
    let (text, _) = print(&layers, &classic);
    let second = text.split(";Z:0.400").nth(1).unwrap();
    // Every stretch over air is written at the inner wall's width less
    // what the bridge's flow takes off, whichever wall it belongs to.
    let wide = flow().bridging(0.8, false).width;
    let mut kind = "";
    let mut widths = Vec::new();
    for line in second.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        }
        if let Some(width) = line.strip_prefix(";WIDTH:")
            && kind == "Overhang wall"
        {
            widths.push(width.parse::<f64>().unwrap());
        }
    }
    assert!(
        widths.iter().any(|width| (width - wide).abs() < 1e-3),
        "{widths:?} against {wide}"
    );
    assert!(
        !widths
            .iter()
            .any(|width| (width - narrow.bridging(0.8, false).width).abs() < 1e-3),
        "{widths:?}"
    );
    // With a width set for bridges (`bridge_line_width`) it is that
    // width the bridge's flow thins.
    let sized = PrintSettings {
        bridge_line_width: Some(0.3),
        ..classic
    };
    let (text, _) = print(&layers, &sized);
    let second = text.split(";Z:0.400").nth(1).unwrap();
    let set = flow().with_width(0.3).unwrap().bridging(0.8, false).width;
    let mut kind = "";
    let mut widths = Vec::new();
    for line in second.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        }
        if let Some(width) = line.strip_prefix(";WIDTH:")
            && kind == "Overhang wall"
        {
            widths.push(width.parse::<f64>().unwrap());
        }
    }
    assert!(
        !widths.is_empty() && widths.iter().all(|width| (width - set).abs() < 1e-3),
        "{widths:?} against {set}"
    );
}

/// A plate of two objects, one in layers of 0.28 mm and one of 0.2 mm, has a
/// layer 0.08 mm above the one before that lays walls 0.2 mm high. Those are
/// walls like any other: over air they take the inner walls' width, set or
/// laid. The reference prints 0.45 mm lines there at a bridge flow of 1, and
/// the outer wall's 0.42 mm were laid while such walls counted as slabs.
#[test]
fn a_wall_higher_than_the_plates_step_is_no_slab() {
    let classic = PrintSettings {
        over_air: crate::OverAirWidth {
            own: false,
            inner_wall: FloatOrPercent::Value(0.45),
            ..Default::default()
        },
        bridge_flow: 1.0,
        thick_bridges: true,
        ..overhanging()
    };
    let narrow = Flow::new(0.42, 0.2, 0.4).unwrap();
    let plate = [wall(0.0, 0.0, 10.0, 0)];
    let above = [ExtrusionLoop {
        flow: narrow,
        ..wall(0.21, 0.21, 19.58, 0)
    }];
    let beneath = [ExPolygon {
        contour: wall(0.0, 0.0, 10.0, 0).polygon,
        holes: Vec::new(),
    }];
    let widths = |thick: bool, slabs: bool| {
        let layers = [
            Layer {
                z: 0.32,
                height: 0.32,
                ..one_layer(&plate, &[0..1], &[])[0]
            },
            Layer {
                z: 0.4,
                height: 0.08,
                below: &beneath,
                slabs,
                ..one_layer(&above, &[0..1], &[])[0]
            },
        ];
        let settings = PrintSettings {
            thick_bridges: thick,
            ..classic.clone()
        };
        let (text, _) = print(&layers, &settings);
        let second = text.split(";Z:0.400").nth(1).unwrap().to_owned();
        let mut kind = "";
        let mut widths = Vec::new();
        for line in second.lines() {
            if let Some(name) = line.strip_prefix(";TYPE:") {
                kind = name;
            }
            if let Some(width) = line.strip_prefix(";WIDTH:")
                && kind == "Overhang wall"
            {
                widths.push(width.parse::<f64>().unwrap());
            }
        }
        assert!(!widths.is_empty(), "{second}");
        widths
    };
    let all = |widths: Vec<f64>, width: f64| {
        assert!(
            widths.iter().all(|laid| (laid - width).abs() < 1e-3),
            "{widths:?} against {width}"
        );
    };
    all(widths(false, false), 0.45);
    // A round thread of the nozzle's size.
    all(widths(true, false), 0.4);
    // A slab stays as high as it is, and as wide as an inner wall.
    all(widths(true, true), 0.45);
}

/// The reference's overhang walls on `mushroom` (0.42 mm outer and 0.45 mm
/// inner walls, 0.2 mm layers, a bridge flow of 0.8): 0.3446 and 0.3686 mm
/// with walls of changing width, and 0.3686 mm for a vase's one outer wall.
#[test]
fn a_wall_over_air_keeps_its_own_width_where_widths_change_but_not_in_a_vase() {
    let outer = Flow::new(0.42, 0.2, 0.4).unwrap();
    let inner = Flow::new(0.45, 0.2, 0.4).unwrap();
    let settings = |generator: &str| {
        let json = format!(
            r#"{{"wall_generator": "{generator}", "bridge_flow": "0.8", "thick_bridges": "0",
                "inner_wall_line_width": "0.45", "line_width": "0.42", "nozzle_diameter": ["0.4"]}}"#
        );
        PrintSettings::from_settings(&edge_config::Settings::from_json(&json).unwrap()).unwrap()
    };
    let width = |generator: &str, flow: &Flow, beside: Option<Flow>, vase: bool| {
        let width = (settings(generator)
            .over_air_flow(flow, beside, vase, false)
            .unwrap())
        .width;
        (width * 1e4).round() / 1e4
    };
    assert_eq!(width("arachne", &outer, Some(inner), false), 0.3446);
    assert_eq!(width("arachne", &inner, Some(inner), false), 0.3686);
    assert_eq!(width("arachne", &outer, None, true), 0.3686);
    assert_eq!(width("classic", &outer, Some(inner), false), 0.3686);
    assert_eq!(width("classic", &outer, None, false), 0.3686);
    // A round thread is the nozzle's, whichever wall it is.
    let thick = PrintSettings {
        thick_bridges: true,
        ..settings("arachne")
    };
    let thread = thick
        .over_air_flow(&outer, Some(inner), false, false)
        .unwrap();
    // A slab's wall is as high as the slab however bridges are laid.
    let of_slab = thick.over_air_flow(&outer, Some(inner), false, true);
    assert_eq!(of_slab.unwrap().height, inner.height);
    assert!((thread.width - 0.4 * 0.8f64.sqrt()).abs() < 1e-9);
    // A line narrower than it is tall is not thinned further.
    let thin = Flow::new(0.18, 0.2, 0.4).unwrap();
    assert_eq!(
        settings("arachne").over_air_flow(&thin, None, false, false),
        Ok(thin)
    );
}

#[test]
fn some_kinds_of_line_have_a_share_of_their_own() {
    let fill = [
        line((0.0, 0.0), (10.0, 0.0), Role::SolidInfill),
        line((0.0, 1.0), (10.0, 1.0), Role::InternalBridge),
        line((0.0, 2.0), (10.0, 2.0), Role::TopSolidInfill),
        line((0.0, 3.0), (10.0, 3.0), Role::BottomSurface),
    ];
    let loops = [ExtrusionLoop {
        role: Role::Brim,
        ..wall(20.0, 0.0, 10.0, 0)
    }];
    let settings = PrintSettings {
        internal_bridge_flow: 0.95,
        top_solid_infill_flow_ratio: 0.9,
        bottom_solid_infill_flow_ratio: 1.1,
        brim_flow_ratio: 0.5,
        ..basic()
    };
    let layer = Layer {
        around: &loops,
        ..one_layer(&[], &[], &fill)[0]
    };
    let (text, _) = print(&[layer], &settings);
    // Filament fed over each kind's first 10 mm move.
    let fed = |kind: &str| -> f64 {
        let after = text.split(&format!(";TYPE:{kind}\n")).nth(1).unwrap();
        moves(after)
            .find_map(|line| word(line, 'E').filter(|feed| *feed > 0.0))
            .unwrap()
    };
    let plain = fed("Internal solid infill");
    for (kind, share) in [
        ("Internal Bridge", 0.95),
        ("Top surface", 0.9),
        ("Bottom surface", 1.1),
        ("Brim", 0.5),
    ] {
        assert!(
            (fed(kind) / plain - share).abs() < 1e-3,
            "{kind}: {} against {plain}",
            fed(kind)
        );
    }
}

#[test]
fn a_print_with_a_printer_profile_is_timed_as_the_printer_runs_it() {
    // A 120 mm square loop, timed first at its speed alone.
    let loops = [wall(0.0, 0.0, 30.0, 0)];
    let plain = PrintSettings {
        slow_down_for_layer_cooling: false,
        ..basic()
    };
    let (text, summary) = print(&one_layer(&loops, &[0..1], &[]), &plain);
    assert_eq!(summary.timed, None);
    assert_eq!(summary.seconds, summary.seconds_at_speeds);
    assert!(!text.contains("time planned"));

    // On a Klipper printer at 1000 mm/s² every corner costs time: the
    // nozzle slows to the square corner velocity and speeds up again.
    let limits = edge_time::Limits {
        flavor: edge_time::Flavor::Klipper,
        max_extruding: 1000.0,
        jerk: [5.0, 5.0, 0.0, 0.0],
        ..edge_time::Limits::default()
    };
    let known = PrintSettings {
        limits: Some(limits),
        ..plain.clone()
    };
    let (text, timed) = print(&one_layer(&loops, &[0..1], &[]), &known);
    assert_eq!(timed.timed, Some(TimeModel::Klipper));
    assert_eq!(timed.seconds_at_speeds, summary.seconds_at_speeds);
    assert!(
        timed.seconds > timed.seconds_at_speeds + 0.1,
        "{} against {}",
        timed.seconds,
        timed.seconds_at_speeds
    );
    // The file says the same, and how it was come by.
    let stated = edge_time::estimate(&text, &limits, TimeModel::Klipper).seconds;
    assert!((stated - timed.seconds).abs() < 1e-9);
    assert!(text.contains("; time planned as Klipper plans"));
    assert!(text.contains("; time at commanded speeds, without acceleration [s] = "));
}

#[test]
fn a_wall_whose_width_changes_is_laid_from_its_seam_in_pieces_end_to_end() {
    // A 10 mm square, 0.40 mm wide along the bottom and 0.60 along the top.
    let mut varying = wall(0.0, 0.0, 10.0, 0);
    varying.widths = vec![400_000, 400_000, 600_000, 600_000];
    let plain = [wall(0.0, 0.0, 10.0, 0)];
    let loops = [varying];
    let (text, _) = print(&one_layer(&loops, &[0..1], &[]), &basic());
    let (even, _) = print(&one_layer(&plain, &[0..1], &[]), &basic());

    // Once round, with no move between the pieces that lays nothing.
    let laid: Vec<&str> = moves(&text)
        .filter(|line| word(line, 'X').is_some() || word(line, 'Y').is_some())
        .collect();
    let first = laid
        .iter()
        .position(|line| word(line, 'E').is_some())
        .unwrap();
    assert!(laid[first..].iter().all(|line| word(line, 'E').is_some()));
    // The widths are told as they change.
    let widths: Vec<f64> = text
        .lines()
        .filter_map(|line| line.strip_prefix(";WIDTH:")?.parse().ok())
        .collect();
    assert!(widths.len() >= 4, "{widths:?}");
    let (least, most) = (
        widths.iter().copied().fold(f64::INFINITY, f64::min),
        widths.iter().copied().fold(0.0, f64::max),
    );
    // A width is what the generator gave plus what a line's rounded
    // edges leave empty: 0.2 mm * (1 - pi/4).
    assert!(
        (least - 0.443).abs() < 0.01 && (most - 0.643).abs() < 0.01,
        "{least}..{most}"
    );

    // Plastic per mm follows the width: along the bottom less than along the top.
    let per_mm = |y: f64| -> f64 {
        let mut at = (0.0, 0.0);
        let mut found = 0.0;
        for line in moves(&text) {
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if let Some(e) = word(line, 'E')
                && at.1 == y
                && to.1 == y
                && to.0 != at.0
            {
                found = e / (to.0 - at.0).abs();
            }
            at = to;
        }
        found
    };
    assert!(per_mm(0.0) > 0.0 && per_mm(10.0) > 1.3 * per_mm(0.0));

    // As much plastic as the same wall at the width between.
    let fed = |text: &str| -> f64 {
        moves(text)
            .filter_map(|line| word(line, 'E'))
            .filter(|e| *e > 0.0)
            .sum()
    };
    let between = {
        let mut middle = wall(0.0, 0.0, 10.0, 0);
        middle.flow = flow()
            .with_width(0.5 + 0.2 * (1.0 - std::f64::consts::FRAC_PI_4))
            .unwrap();
        print(&one_layer(&[middle], &[0..1], &[]), &basic()).0
    };
    assert!(
        (fed(&text) / fed(&between) - 1.0).abs() < 0.02,
        "{} against {}",
        fed(&text),
        fed(&between)
    );
    assert!(fed(&even) > 0.0);
}

#[test]
fn widths_follow_a_wall_opened_at_its_seam_and_cut_short() {
    let square =
        [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)].map(|(x, y)| Point2::from_mm(x, y));
    let widths = [400.0, 500.0, 600.0, 700.0];
    // Opened half way along the first edge: the width there is half way too.
    let start = Point2::from_mm(5.0, 0.0);
    let path = seam::open_at(&square, 0, start);
    let opened = seam::open_widths_at(&square, &widths, 0, start);
    assert_eq!(path.len(), opened.len());
    assert_eq!(opened, [450.0, 500.0, 600.0, 700.0, 400.0, 450.0]);
    // Opened at a corner, the widths are only turned.
    let at_corner = seam::open_widths_at(&square, &widths, 2, square[2]);
    assert_eq!(at_corner, [600.0, 700.0, 400.0, 500.0, 600.0]);
    // Cut 2.5 mm short of its end: the last width is that of where it stops.
    let mut clipped = path.clone();
    seam::clip_end(&mut clipped, 2.5);
    let cut = seam::clip_widths(&path, &opened, &clipped);
    assert_eq!(cut.len(), clipped.len());
    assert_eq!(cut[cut.len() - 1], 425.0);
    // Cut by more than the last piece: the points left keep their widths.
    let mut shorter = path.clone();
    seam::clip_end(&mut shorter, 10.0);
    let cut = seam::clip_widths(&path, &opened, &shorter);
    assert_eq!(cut.len(), shorter.len());
    assert_eq!(cut[..3], opened[..3]);
}

/// The moves of a layer's text that lay plastic: where each ends, in mm,
/// its speed in mm/s and what it is laid as.
fn laid_moves(text: &str) -> Vec<((f64, f64), f64, &str)> {
    // The layer before ended with an outer wall, so a layer that
    // starts with one does not name it again.
    let (mut kind, mut speed) = ("Outer wall", 0.0);
    let mut moves = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name;
        }
        if !line.starts_with("G1 ") {
            continue;
        }
        speed = word(line, 'F').unwrap_or(speed);
        if let (Some(feed), Some(x), Some(y)) = (word(line, 'E'), word(line, 'X'), word(line, 'Y'))
            && feed > 0.0
        {
            moves.push(((x, y), speed / 60.0, kind));
        }
    }
    moves
}

#[test]
fn a_wall_is_cut_and_slowed_where_the_reference_does_it() {
    // The wall of 0.45 mm leaves the plate at x = 10 going out and comes
    // back over it at y = 10. Worked by hand from ExtrusionProcessor.hpp:
    //
    // - It hangs clear from 0.2 mm (half the nozzle) past the plate's
    //   edge, and is an overhang wall from there.
    // - The stretch before that has four points: its start, a cut 0.9 mm
    //   short of the edge (the edge's point is 0.225 mm short of full
    //   support, and a line and a half is 0.675 mm more), the edge, and
    //   its end 0.2 mm out, which is 0.425 mm short: between the 10 mm/s
    //   of 87% and the bridge's 25 mm/s, 19 mm/s.
    // - Each line goes at the slower of its ends: 200, 50 and 19 mm/s.
    // - The overhang wall is a bridge 0.369 mm wide, none of it
    //   supported anywhere, at the bridge's speed along its own points.
    // - The fan is on over a line that is half supported or less at
    //   one end and followed by another such: going out that is from
    //   the cut on, coming back only to the plate's edge.
    let text = wall_over_a_smaller_plate(&overhanging(), true);
    let moves = laid_moves(&text);
    let wanted = [
        ((9.1, 0.225), 200.0, "Outer wall"),
        ((10.0, 0.225), 50.0, "Outer wall"),
        ((10.2, 0.225), 19.0, "Outer wall"),
        ((19.775, 0.225), 25.0, "Overhang wall"),
        ((19.775, 19.775), 25.0, "Overhang wall"),
        ((0.225, 19.775), 25.0, "Overhang wall"),
        ((0.225, 10.2), 25.0, "Overhang wall"),
        ((0.225, 10.0), 19.0, "Outer wall"),
        ((0.225, 9.1), 50.0, "Outer wall"),
        ((0.225, 0.225), 200.0, "Outer wall"),
    ];
    assert_eq!(moves, wanted);
    let at = |needle: &str| text.find(needle).unwrap();
    assert!(at("G1 X9.100 Y0.225") < at("M106 S255"));
    assert!(at("M106 S255") < at("G1 X10.000 Y0.225"));
    assert!(at("G1 X0.225 Y10.000") < at("M106 S51"));
    assert!(at("M106 S51") < at("G1 X0.225 Y9.100"));
}

/// A wall of short lines round a part 40 mm across, each layer's reaching
/// `out` mm further than the plate beneath on every side.
fn round_wall_over_a_round_plate(settings: &PrintSettings, out: f64) -> (usize, Vec<f64>) {
    let ring = |radius: f64| -> Vec<Point2> {
        (0..180)
            .map(|step| {
                let turn = (step as f64 * 2.0).to_radians();
                Point2::from_mm(50.0 + radius * turn.cos(), 50.0 + radius * turn.sin())
            })
            .collect()
    };
    let mut above = wall(0.0, 0.0, 1.0, 0);
    above.polygon.points = ring(20.0 - 0.225 + out);
    let mut plate = wall(0.0, 0.0, 1.0, 0);
    plate.polygon.points = ring(20.0 - 0.225);
    let beneath = [ExPolygon {
        contour: Polygon { points: ring(20.0) },
        holes: Vec::new(),
    }];
    let (plate, above) = ([plate], [above]);
    let layer = |z: f64, loops, below| Layer {
        given: None,
        pass: None,
        region: None,
        z,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops,
        islands: &[0..1],
        paths: &[],
        shelter: &[],
        below,
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let layers = [
        layer(0.2, &plate[..], &[][..]),
        layer(0.4, &above[..], &beneath[..]),
    ];
    let (text, _) = print(&layers, settings);
    let layer = text.split(";Z:0.400").nth(1).unwrap();
    let moves = laid_moves(layer);
    let mut speeds: Vec<f64> = moves.iter().map(|(_, speed, _)| *speed).collect();
    speeds.dedup();
    (moves.len(), speeds)
}

#[test]
fn a_wall_of_short_lines_is_written_move_for_move_however_it_overhangs() {
    // The gap this closed: a hull that leans out a little all the way
    // round was measured every quarter of a millimetre and written in
    // those pieces, four moves for every line of a Benchy's hull. The
    // reference measures a wall at its own points, and adds one only
    // where it crosses the outline beneath, inside a line of 2 mm or
    // more, or beside the end of one. These lines are 0.7 mm.
    let settings = PrintSettings {
        overhang_fan: None,
        ..overhanging()
    };
    for out in [0.0, 0.06, 0.12, 0.18, 0.3] {
        let (moves, speeds) = round_wall_over_a_round_plate(&settings, out);
        assert_eq!(moves, 180, "{out} mm out");
        // All of it overhangs alike, so it goes at one speed.
        assert_eq!(speeds.len(), 1, "{out} mm out: {speeds:?}");
    }
    // Speeds as ExtrusionProcessor.hpp `calculate_speed` gives them for
    // a line of 0.45 mm: full to a quarter of the width out (0.1125
    // mm), 50 mm/s at half and 30 mm/s at three quarters.
    assert_eq!(round_wall_over_a_round_plate(&settings, 0.06).1, [200.0]);
    assert_eq!(round_wall_over_a_round_plate(&settings, 0.225).1, [50.0]);
    let between = round_wall_over_a_round_plate(&settings, 0.17).1[0];
    assert!(between > 110.0 && between < 135.0, "{between}");
}

#[test]
fn a_speed_within_one_mm_a_second_of_the_last_is_not_written() {
    // GCode.cpp `_extrude`: "Ignore small speed variations - emit speed
    // change if the delta between current and new is greater than
    // 60mm/min". A wall whose overhang grows by a hair from line to line
    // is not given a new speed for every one of them.
    let mut above = wall(0.0, 0.0, 1.0, 0);
    // Along the plate's edge at x = 10, from 0.1 mm inside it at the
    // start to 0.1 mm outside it 20 mm on, in lines of 0.5 mm, on a
    // curve so that no point of it is thinned away.
    let mut points: Vec<Point2> = (0..=40)
        .map(|step| {
            let along = step as f64 / 40.0;
            Point2::from_mm(9.9 + 0.2 * along * along, 5.0 + 0.5 * step as f64)
        })
        .collect();
    points.extend([Point2::from_mm(5.0, 25.0), Point2::from_mm(5.0, 5.0)]);
    above.polygon.points = points;
    let plate = [wall(0.0, 0.0, 30.0, 0)];
    let beneath = [ExPolygon {
        contour: Polygon {
            points: [(0.0, 0.0), (10.0, 0.0), (10.0, 30.0), (0.0, 30.0)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        },
        holes: Vec::new(),
    }];
    let above = [above];
    let layer = |z: f64, loops, below| Layer {
        given: None,
        pass: None,
        region: None,
        z,
        height: 0.2,
        filament: 0,
        ram: None,
        enter: &[],
        before: None,
        wipe: None,
        tower: &[],
        tower_z: None,
        tower_first: false,
        time_tower: None,
        visits: &[],
        around: &[],
        support: &[],
        support_own: &[],
        support_of: &[],
        support_islands: &[],
        ahead: false,
        loops,
        islands: &[0..1],
        paths: &[],
        shelter: &[],
        below,
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let layers = [
        layer(0.2, &plate[..], &[][..]),
        layer(0.4, &above[..], &beneath[..]),
    ];
    let settings = PrintSettings {
        overhang_fan: None,
        detect_overhang_wall: false,
        resolution: 0.0,
        ..overhanging()
    };
    let (text, _) = print(&layers, &settings);
    let layer = text.split(";Z:0.400").nth(1).unwrap();
    // The moves along the edge: the wall's own 40 lines, one of them
    // in two where it crosses the plate's edge.
    let moves: Vec<_> = laid_moves(layer)
        .into_iter()
        .filter(|((x, y), _, _)| *x > 9.85 && *y > 5.0)
        .collect();
    assert_eq!(moves.len(), 41);
    let on_the_edge = moves.iter().filter(|((x, _), _, _)| *x == 10.0).count();
    assert_eq!(on_the_edge, 1);
    // No two speeds written one after the other are within 1 mm/s,
    // though the wall's speed falls by less than that along some lines.
    let mut speeds: Vec<f64> = moves.iter().map(|(_, speed, _)| *speed).collect();
    speeds.dedup();
    assert!(speeds.len() > 6, "{speeds:?}");
    assert!(
        speeds
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() > 1.0),
        "{speeds:?}"
    );
    // It ends 0.1 mm past the edge, 0.325 mm short of full support:
    // between the 50 mm/s of half and the 30 mm/s of three quarters.
    let slowest = speeds.iter().copied().fold(f64::INFINITY, f64::min);
    assert!((30.0..36.0).contains(&slowest), "{slowest}");
}

#[test]
fn loops_over_air_go_last_and_those_out_of_reach_after_the_fill() {
    // A block beneath; above it an inner wall on the block, a wall over
    // air just beside that one, and an outer wall over air far out.
    let block = [ExPolygon {
        contour: wall(0.0, 0.0, 10.0, 0).polygon,
        holes: Vec::new(),
    }];
    let base = [wall(0.0, 0.0, 10.0, 0)];
    let loops = [
        wall(-5.0, -5.0, 20.0, 0),
        wall(-0.3, -0.3, 10.6, 1),
        wall(0.1, 0.1, 9.8, 2),
    ];
    let fill = [line((2.0, 5.0), (8.0, 5.0), Role::SparseInfill)];
    let first = one_layer(&base, &[0..1], &[])[0];
    let second = Layer {
        z: 0.4,
        below: &block,
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
        ..one_layer(&loops, &[0..3], &fill)[0]
    };
    let laid = |unsupported_wall_last: bool, infill_first: bool| {
        let settings = PrintSettings {
            wall_order: WallOrder::OuterInner,
            unsupported_wall_last,
            infill_first,
            ..basic()
        };
        let text = print(&[first, second], &settings).0;
        let second = &text[text.find(";Z:0.4").unwrap()..];
        features(second).join(", ")
    };
    // Outer wall first, as asked.
    let off = laid(false, false);
    assert_eq!(off, "Overhang wall, Inner wall, Sparse infill");
    // The wall resting on the block first, the one beside it next, and
    // the outer one, which nothing anchored is near, after the fill.
    let on = laid(true, false);
    assert_eq!(
        on,
        "Inner wall, Overhang wall, Sparse infill, Overhang wall"
    );
    // With the fill first nothing is held back, but the walls over air
    // still come last, innermost first.
    let first_fill = laid(true, true);
    assert_eq!(first_fill, "Sparse infill, Inner wall, Overhang wall");
}

#[test]
fn a_measured_wall_goes_at_its_own_speed_unrounded() {
    // A wall resting on the layer beneath, measured for overhangs, at a
    // speed the melt limit leaves at no whole number of mm/s: written as
    // it is, to the mm/min (GCode.cpp `_extrude`, `F = speed * 60`; it was
    // a whole number of mm/s here).
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let beneath = [ExPolygon {
        contour: wall(-1.0, -1.0, 12.0, 0).polygon,
        holes: Vec::new(),
    }];
    let first = one_layer(&loops, &[0..1], &[])[0];
    let second = Layer {
        z: 0.4,
        below: &beneath,
        ..first
    };
    let settings = PrintSettings {
        filament_max_volumetric_speed: 4.0,
        ..basic()
    };
    let speed = 4.0 / flow().mm3_per_mm();
    assert!((speed - speed.round()).abs() > 0.1, "{speed}");
    let text = print(&[first, second], &settings).0;
    let second = &text[text.find(";Z:0.4").unwrap()..];
    let feed = moves(second)
        .find(|line| word(line, 'E').is_some_and(|e| e > 0.0) && word(line, 'F').is_some())
        .and_then(|line| word(line, 'F'));
    assert_eq!(feed, Some((speed * 60.0).round()));
}

#[test]
fn a_layer_slowed_to_cool_leaves_the_prime_tower_at_its_speed() {
    // A short layer, slowed to take 20 s: the wall gives way, the
    // tower's line keeps its 90 mm/s, its time counted all the same
    // (CoolingBuffer.cpp slows only lines `_extrude` marks).
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let tower = [line((60.0, 40.6), (40.0, 40.6), Role::PrimeTower)];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            tower: &tower,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let settings = PrintSettings {
        slow_down_for_layer_cooling: true,
        slow_down_layer_time: 20.0,
        slow_down_min_speed: 1.0,
        ..basic()
    };
    let (text, summary) = print(&layers, &settings);
    assert_eq!(summary.slowed_layers, 2);
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let feed = |kind: &str| {
        let from = second.find(&format!(";TYPE:{kind}")).unwrap();
        moves(&second[from..])
            .find(|line| word(line, 'E').is_some_and(|e| e > 0.0))
            .and_then(|line| word(line, 'F'))
            .unwrap()
    };
    assert_eq!(feed("Prime tower"), 5400.0);
    assert!(feed("Outer wall") < 300.0, "{}", feed("Outer wall"));
}

#[test]
fn a_printer_of_one_nozzle_is_told_how_much_to_flush() {
    // Two filaments through one nozzle, with the project's flushing
    // volumes: 0 to 1 is 300 mm³, 1 to 0 is 200, at a multiplier of 0.5.
    let mut settings = two_tools(Some(
        "; flush [flush_length] {first_flush_volume} {flush_length_1} {flush_length_2}\nT[next_extruder]",
    ));
    for tool in &mut settings {
        tool.tools = 1;
        tool.flush_volumes = vec![0.0, 150.0, 100.0, 0.0];
    }
    let (text, _) = in_filaments(&[&[0, 1], &[1, 0]], &settings);
    // As much where the one nozzle's diameter is given for each filament.
    for tool in &mut settings {
        (tool.tools, tool.single_nozzle) = (2, true);
    }
    let (again, _) = in_filaments(&[&[0, 1], &[1, 0]], &settings);
    let flushes = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| line.starts_with("; flush "));
        lines.map(str::to_owned).collect()
    };
    assert_eq!(flushes(&again), flushes(&text));
    let flushes: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("; flush "))
        .collect();
    let area = std::f32::consts::PI * 0.875 * 0.875;
    let length = |volume: f32| (volume / area) as f64;
    // The first, from no filament, flushes nothing; 150 mm³ is one chunk
    // of at most 135, rounded.
    assert_eq!(flushes[0], "; flush 0 0 0 0");
    let words: Vec<f64> = flushes[1][8..]
        .split(' ')
        .map(|word| word.parse().unwrap())
        .collect();
    assert_eq!(
        words[0],
        format!("{:.4}", length(150.0)).parse::<f64>().unwrap()
    );
    assert!((words[1] - length(150.0) / 2.0).abs() < 1e-4);
    assert!((words[2] - length(150.0)).abs() < 1e-4);
    assert_eq!(words[3], 0.0);
    assert!(
        flushes[2].starts_with(&format!("; flush {:.4}", length(100.0))),
        "{}",
        flushes[2]
    );
    // Tools of a nozzle each flush nothing.
    let (text, _) = in_filaments(
        &[&[0, 1]],
        &two_tools(Some("; flush [flush_length]\nT[next_extruder]")),
    );
    assert!(
        text.lines()
            .filter(|line| line.starts_with("; flush "))
            .all(|line| line == "; flush 0")
    );
}

/// Two filaments through one nozzle (`single_extruder_multi_material`),
/// with a prime tower or not, whose change G-code lifts by
/// `max_layer_z`.
fn one_nozzle(tower: bool) -> [PrintSettings; 2] {
    let tool = |temperature: f64| PrintSettings {
        machine_start_gcode: Some("PRINT_START\nT0".into()),
        change_filament_gcode: Some("G1 Z{max_layer_z + 3}\nT[next_extruder]".into()),
        nozzle_temperature: temperature,
        nozzle_temperature_initial_layer: temperature + 10.0,
        retract_length_toolchange: 0.0,
        single_nozzle: true,
        prime_tower: tower,
        ..basic()
    };
    [tool(210.0), tool(240.0)]
}

/// A filament whose first lines are a slab up to the second layer's top
/// prints that slab as its first layer, and the bed waits for it.
#[test]
fn a_slab_on_the_bed_is_its_filaments_first_layer() {
    let [a, b] = two_tools(None);
    let hot = |own: PrintSettings, first_phase: f64| PrintSettings {
        first_phase,
        standby_temperature_delta: None,
        bed_temperature: Some(55.0),
        bed_temperature_initial_layer: Some(60.0),
        ..own
    };
    let set = |first_phase: f64| {
        let settings = [hot(a.clone(), first_phase), hot(b.clone(), 0.0)];
        let (text, _) = in_filaments(&[&[1], &[1, 0], &[0, 1], &[1, 0]], &settings);
        (text.split(";LAYER_CHANGE").skip(1))
            .map(|layer| {
                (layer.lines())
                    .filter(|line| line.starts_with("M104 S2") || line.starts_with("M140 S5"))
                    .map(|line| line.split(" ;").next().unwrap().to_owned())
                    .collect()
            })
            .collect::<Vec<Vec<String>>>()
    };
    let slab = set(0.4);
    assert!(slab[1].contains(&"M104 S240 T1".to_owned()), "{slab:?}");
    assert!(!slab[1].iter().any(|line| line.ends_with("T0")), "{slab:?}");
    assert!(!slab[1].contains(&"M140 S55".to_owned()), "{slab:?}");
    assert!(slab[2].contains(&"M104 S210 T0".to_owned()), "{slab:?}");
    assert!(slab[2].contains(&"M140 S55".to_owned()), "{slab:?}");
    let plain = set(0.0);
    assert!(plain[1].contains(&"M104 S210 T0".to_owned()), "{plain:?}");
    assert!(plain[1].contains(&"M140 S55".to_owned()), "{plain:?}");
}

#[test]
fn one_nozzle_sets_the_new_temperature_without_waiting() {
    let temperatures = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| line.starts_with("M104") || line.starts_with("M109"))
            .map(str::to_owned)
            .collect()
    };
    // With a tower: on the first layer every change sets the new
    // filament's temperature, before the change; above it only one that
    // differs from what the tower set last. Nothing is waited for and no
    // tool is named (WipeTower2.cpp `toolchange_Unload`).
    let layers: &[&[usize]] = &[&[0, 1], &[1, 0], &[0, 1], &[1]];
    let (text, summary) = in_filaments(layers, &one_nozzle(true));
    assert_eq!(summary.tool_changes, 3);
    // (The second layer's own temperature is the filament in hand's,
    // which the tower does not know of.)
    assert_eq!(
        temperatures(&text),
        [
            // Ahead of a start G-code that sets none.
            "M104 S220 ; set nozzle temperature",
            "M104 S250",
            "M104 S240",
            "M104 S210",
            "M104 S240",
            "M104 S0"
        ]
    );
    let first = text.split(";LAYER_CHANGE").nth(1).unwrap();
    let set = first.find("M104 S250").unwrap();
    assert!(set < first.find("T1").unwrap());
    // The change G-code is given the top of the highest layer begun, not
    // the print's: 0 before the first layer, then each layer's.
    let lifts: Vec<&str> = text
        .lines()
        // The writer's own moves have three decimals; the template's do not.
        .filter(|line| {
            line.strip_prefix("G1 Z").is_some_and(|z| {
                z.split('.')
                    .nth(1)
                    .is_none_or(|decimals| decimals.len() == 1)
            })
        })
        .collect();
    assert_eq!(lifts, ["G1 Z3", "G1 Z3.2", "G1 Z3.4", "G1 Z3.6"]);
    // Without a tower the temperature is set after the change, still
    // without waiting (GCode.cpp `set_extruder`).
    let (text, _) = in_filaments(layers, &one_nozzle(false));
    assert_eq!(
        temperatures(&text),
        [
            "M104 S220 ; set nozzle temperature",
            "M104 S220 ; set nozzle temperature",
            "M104 S250 ; set nozzle temperature",
            "M104 S240",
            "M104 S210 ; set nozzle temperature",
            "M104 S240 ; set nozzle temperature",
            "M104 S0",
        ]
    );
}

/// A Bambu Lab printer's settings, as far as these tests need them.
fn bambu(templates: &[(&str, &str)]) -> PrintSettings {
    PrintSettings {
        bambu: true,
        power_loss_recovery: Some((
            "; open powerlost recovery\nM1003 S1\n",
            "; close powerlost recovery\nM1003 S0\n",
        )),
        machine_envelope: Some("M201 X20000 Y20000 Z500 E5000\n".into()),
        config: vec![("printer_model".into(), "Bambu Lab P1S".into())],
        ..profile(templates)
    }
}

/// The note of the first layer's time counts from the start of the file to
/// the second layer, the start G-code included (GCodeProcessor.cpp
/// `get_first_layer_time`; Orca #17328), on every printer; the summary has
/// the layer alone, for a sliced file's `first_layer_time`.
#[test]
fn the_first_layers_time_is_noted_with_the_start_before_it() {
    let note = |text: &str| {
        text.lines()
            .find_map(|line| {
                line.strip_prefix("; estimated first layer printing time (normal mode) = ")
            })
            .unwrap()
            .to_owned()
    };
    for bambu_lab in [false, true] {
        let with = |start: &str| {
            let templates = [("start", start), ("end", "PRINT_END")];
            let settings = PrintSettings {
                limits: Some(edge_time::Limits {
                    max_speed: [500.0, 500.0, 20.0, 30.0],
                    max_acceleration: [500.0; 4],
                    max_extruding: 500.0,
                    max_travel: 500.0,
                    jerk: [9.0, 9.0, 3.0, 3.0],
                    ..edge_time::Limits::default()
                }),
                ..if bambu_lab {
                    bambu(&templates)
                } else {
                    profile(&templates)
                }
            };
            printed_with_summary(3, &settings)
        };
        let (text, waited) = with("G4 S600");
        let (_, plain) = with("G4 S0");
        // The layer alone: neither the ten minutes before it nor the
        // layers after it.
        let layer = plain.first_layer_seconds;
        assert!(layer > 1.0 && layer < 0.5 * plain.seconds, "{layer}");
        assert!((waited.first_layer_seconds - layer).abs() < 0.01);
        // The note: both, but not the layers after it.
        let whole = 600.0 + layer;
        assert!(note(&text).starts_with("10m "), "{}", note(&text));
        let noted: f64 = 600.0
            + note(&text)[4..]
                .trim_end_matches('s')
                .parse::<f64>()
                .unwrap();
        assert!((noted - whole).abs() < 1.5, "{noted} against {whole}");
    }
}

#[test]
fn a_bambu_lab_printers_file_has_its_tags_settings_and_detectors() {
    let settings = bambu(&[("start", "PRINT_START"), ("end", "PRINT_END")]);
    let text = printed(3, &settings);
    // Bambu Studio's tags, which the printer and Bambu Handy read.
    assert!(text.contains("; CHANGE_LAYER\n; Z_HEIGHT: 0.2\n; LAYER_HEIGHT: 0.2\n"));
    assert!(text.contains("; FEATURE: Outer wall"));
    assert!(!text.contains(";TYPE:") && !text.contains(";LAYER_CHANGE"));
    // The time at the top, the settings after the header.
    let header: Vec<&str> = text.lines().take(5).collect();
    assert!(
        header[2].starts_with("; model printing time: "),
        "{header:?}"
    );
    let config = text.find("; CONFIG_BLOCK_START").unwrap();
    assert!(config < text.find("; EXECUTABLE_BLOCK_START").unwrap());
    assert!(!text.contains("; estimated printing time (normal mode)"));
    // The limits, then the start; the spaghetti detector opened after it
    // and closed before the end G-code; power-loss recovery from the
    // second layer to the end.
    let executable = text.split("; EXECUTABLE_BLOCK_START\n").nth(1).unwrap();
    assert!(
        executable
            .lines()
            .any(|line| line == "M201 X20000 Y20000 Z500 E5000")
    );
    let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}"));
    assert!(
        at("PRINT_START") < at("M981 S1 P20000") && at("M981 S1 P20000") < at("; CHANGE_LAYER")
    );
    let second = text.match_indices("; CHANGE_LAYER").nth(1).unwrap().0;
    assert!(at("M1003 S1") > second && at("M1003 S1") < at("; Z_HEIGHT: 0.6"));
    assert!(at("M1003 S0") < at("M981 S0 P20000") && at("M981 S0 P20000") < at("PRINT_END"));
    // The reference's own marker for its cooling does not reach the file.
    assert!(!text.contains("_SET_FAN_SPEED_CHANGING_LAYER"));
}

#[test]
fn a_bed_slingers_timelapse_goes_between_walls_and_fill() {
    let settings = PrintSettings {
        time_lapse: Some((
            "; TIMELAPSE {layer_num} at {max_layer_z}\nG1 Z{max_layer_z + 0.4}\nG1 X0 Y128".into(),
            Timelapse::Traditional,
        )),
        ..bambu(&[("start", "PRINT_START")])
    };
    let text = printed(2, &settings);
    let second = text.split("; CHANGE_LAYER").nth(2).unwrap();
    let at = |what: &str| {
        second
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {second}"))
    };
    assert!(at("; FEATURE: Outer wall") < at("; TIMELAPSE 1 at 0.4"));
    assert!(at("; TIMELAPSE 1 at 0.4") < at("; FEATURE: Sparse infill"));
    // The nozzle is put back at the height it had, and lifted before it
    // goes anywhere.
    let after: Vec<&str> = second[at("G1 X0 Y128")..].lines().skip(1).take(3).collect();
    assert_eq!(after[0], "G1 Z0.400");
    assert!(
        after[1].starts_with("G1 Z0.") && word(after[1], 'Z') > Some(0.4),
        "{after:?}"
    );
    // Elsewhere it is taken as the layer starts.
    let settings = PrintSettings {
        time_lapse: Some(("; TIMELAPSE".into(), Timelapse::LayerStart { bambu: false })),
        ..profile(&[("start", "PRINT_START"), ("after", "; LAYER CHANGE")])
    };
    let text = printed(2, &settings);
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    assert!(second.find("; TIMELAPSE").unwrap() < second.find("; LAYER CHANGE").unwrap());
}

#[test]
fn a_bed_slinger_with_a_smooth_timelapse_tower_takes_its_picture_as_the_layer_starts() {
    // GCode.cpp `process_layer`: with the tower taking the timelapse
    // (`timelapse_type` smooth), an i3 printer's picture goes right after
    // the layer change, before its layer change G-code, with no pull back.
    let mut settings = PrintSettings {
        time_lapse: Some(("; TIMELAPSE {layer_num}".into(), Timelapse::Traditional)),
        layer_change_gcode: Some("; LAYER CHANGE".into()),
        tower_footprint: Some([10.0, 10.0, 20.0, 20.0]),
        ..bambu(&[("start", "PRINT_START")])
    };
    settings.variables.set("timelapse_type", Value::text("1"));
    let text = printed(2, &settings);
    let second = text.split("; CHANGE_LAYER").nth(2).unwrap();
    let (picture, change) = (
        second.find("; TIMELAPSE 1").unwrap(),
        second.find("; LAYER CHANGE").unwrap(),
    );
    assert!(picture < change, "{second}");
    // Only the layer change's own pull back comes before it.
    assert_eq!(second[..picture].matches(" E-").count(), 1, "{second}");
    assert_eq!(second.matches("; TIMELAPSE").count(), 1);
    // Without the tower it stays between the walls and the fill.
    settings.tower_footprint = None;
    let text = printed(2, &settings);
    let second = text.split("; CHANGE_LAYER").nth(2).unwrap();
    assert!(second.find("; TIMELAPSE 1").unwrap() > second.find("; LAYER CHANGE").unwrap());
}

#[test]
fn coordinates_are_taken_back_by_the_extruder_offset() {
    let plain = printed(1, &basic());
    let offset = printed(
        1,
        &PrintSettings {
            extruder_offset: [0.0, 2.0],
            ..basic()
        },
    );
    let first = |text: &str| -> (f64, f64) {
        let line = moves(text).find(|line| line.contains(" E")).unwrap();
        (word(line, 'X').unwrap(), word(line, 'Y').unwrap())
    };
    let ((x, y), (ox, oy)) = (first(&plain), first(&offset));
    assert_eq!(ox, x);
    assert!((y - oy - 2.0).abs() < 1e-9, "{y} {oy}");
}

#[test]
fn the_plates_first_layer_and_the_filaments_reach_the_templates() {
    let settings = PrintSettings {
        plate: Plate {
            first_layer_box: Some([116.0, 116.0, 140.0, 140.0]),
            first_layer_centre: Some([128.0, 126.0]),
            in_head_wrap_detect_zone: true,
            objects: vec![[118.0, 118.0, 138.0, 138.0]],
            ..Plate::default()
        },
        ..profile(&[(
            "start",
            "G29 A X{first_layer_print_min[0]} Y{first_layer_print_min[1]} I{first_layer_print_size[0]} J{first_layer_print_size[1]}\n\
             G1 Y{first_layer_center_no_wipe_tower[1]}\n{if in_head_wrap_detect_zone}WRAP{endif}\n\
             V{min_vitrification_temperature} U{is_extruder_used[0]} {is_extruder_used[1]}",
        )])
    };
    let mut settings = settings;
    settings
        .variables
        .set_list("temperature_vitrification", vec![Value::Int(45)]);
    let text = printed(1, &settings);
    assert!(
        text.contains("G29 A X116 Y116 I24 J24\nG1 Y126\nWRAP\nV45 Utrue false"),
        "{text}"
    );
}

/// The tool that probes the bed and its filament's temperature (GCode.cpp
/// `resolve_bed_leveling_extruder`), and the print mode, always "MULTI".
#[test]
fn the_bed_leveling_tool_reaches_the_start_gcode() {
    let with = |tool: Option<usize>| {
        let mut settings = PrintSettings {
            bed_leveling_tool: tool,
            ..profile(&[(
                "start",
                "LEVEL T{bed_leveling_extruder} S{bed_leveling_nozzle_temperature - 90}\n\
                 {print_mode_name} T{print_mode_extruder}",
            )])
        };
        settings
            .variables
            .set_list("nozzle_temperature", vec![Value::Int(220), Value::Int(250)]);
        printed(1, &settings)
    };
    assert!(
        with(None).contains("LEVEL T0 S130\nMULTI T0"),
        "{}",
        with(None)
    );
    assert!(with(Some(1)).contains("LEVEL T1 S160\nMULTI T0"));
}

#[test]
fn a_bambu_lab_printer_of_two_nozzles_is_refused() {
    let settings = PrintSettings {
        tools: 2,
        ..bambu(&[("start", "PRINT_START")])
    };
    let layers = one_layer(&[], &[], &[]);
    let error = write(&mut Vec::new(), &layers, &settings).unwrap_err();
    assert!(matches!(error, GcodeError::Unsupported(_)), "{error}");
}

#[test]
fn the_way_to_the_cutter_goes_round_the_objects() {
    let mut settings = basic();
    settings.variables.set_list(
        "start_end_points",
        vec![Value::text("30x-3"), Value::text("54x245")],
    );
    settings.variables.set_list(
        "bed_exclude_area",
        ["0x0", "18x0", "18x28", "0x28"].map(Value::text).to_vec(),
    );
    // Nothing in the way: straight up the cutter's own path.
    settings.plate.objects = vec![[118.0, 118.0, 138.0, 138.0]];
    assert_eq!(
        change_path(&settings),
        [[54.0, 0.0], [54.0, 0.0], [54.0, 245.0]]
    );
    // An object across x = 54: the nearest gap beside it (GCode.cpp
    // `get_path_of_change_filament`).
    settings.plate.objects = vec![[40.0, 100.0, 80.0, 140.0]];
    assert_eq!(
        change_path(&settings),
        [[38.0, 0.0], [38.0, 0.0], [38.0, 245.0]]
    );
    // That gap left of where the head starts: out over the cutter first.
    settings.variables.set_list(
        "start_end_points",
        vec![Value::text("60x-3"), Value::text("54x245")],
    );
    assert_eq!(
        change_path(&settings),
        [[60.0, 30.0], [38.0, 30.0], [38.0, 245.0]]
    );
    // Without the printer's points, the safe default.
    assert_eq!(
        change_path(&basic()),
        [[54.0, 0.0], [54.0, 0.0], [54.0, 245.0]]
    );
}

#[test]
fn bambus_tower_visit_is_written_where_the_tower_stands_with_the_change_in_its_place() {
    // A visit as edge-tower's `type1` writes it: the old filament's wall,
    // then the change at its placeholders, then the purge (GCode.cpp
    // `append_tcr`, `post_process_wipe_tower_moves`).
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let tool = |filament: &str| {
        let mut tool = PrintSettings {
            bambu_tower: true,
            prime_tower: true,
            single_nozzle: true,
            tools: 1,
            filament_end_gcode: Some("; filament end gcode".into()),
            filament_start_gcode: Some("; filament start gcode".into()),
            change_filament_gcode: Some(
                "M620 S[next_extruder]A\nT[next_extruder]\n; after X[x_after_toolchange] Y[y_after_toolchange]".into(),
            ),
            ..bambu(&[("start", "PRINT_START")])
        };
        tool.variables.set_list(
            "filament_type",
            vec![Value::text("PLA"), Value::text(filament)],
        );
        tool
    };
    let visit = TowerVisit {
        gcode: "; FEATURE: Prime tower\n; WIPE_TOWER_START\nG1 X1.000 Y1.000\nG1 X5.000 Y1.000 E0.2000 F3000\n\
                ; WIPE_TOWER_END\n; CP TOOLCHANGE START\n[filament_end_gcode]\n\
                [restore_layer_z_before_toolchange]\n[change_filament_gcode]\n\
                [deretraction_from_wipe_tower_generator]\n[filament_start_gcode]\nG4 S0\n\
                ; CP TOOLCHANGE WIPE\nG1 X9.000 Y2.000 E0.3000 F2000\n; CP TOOLCHANGE END\n"
            .into(),
        origin: [100.0, 50.0],
        start: at(101.0, 51.0),
        change_start: at(108.0, 52.0),
        end: at(109.0, 52.0),
        wipe_path: vec![at(109.0, 52.0), at(100.0, 52.0)],
        finish_first: true,
        tool_change: true,
        flush: None,
        chute: None,
        reheats_after_cooling: true,
        ..TowerVisit::default()
    };
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let first = one_layer(&part, &[0..1], &[])[0];
    let visits = [visit];
    let second = Layer {
        filament: 1,
        visits: &visits,
        loops: &[],
        islands: &[],
        ..first
    };
    let mut out = Vec::new();
    write_tools(&mut out, &[first, second], &[tool("PETG"), tool("PETG")]).unwrap();
    let text = String::from_utf8(out).unwrap();
    // Each found after the one before it (the print's own start and end
    // G-codes say the filament's start and end G-codes too).
    let after = |from: usize, what: &str| {
        from + text[from..]
            .find(what)
            .unwrap_or_else(|| panic!("{what} after {from}: {text}"))
    };
    // Moved to the tower's place.
    assert!(text.contains("G1 X105.000 Y51.000 E0.2000 F3000"), "{text}");
    assert!(text.contains("G1 X109.000 Y52.000 E0.3000 F2000"), "{text}");
    // The old filament's lines, its end G-code, the change, the new one's
    // start G-code, then the purge.
    let wall = after(0, "X105.000 Y51.000");
    let end = after(wall, "; filament end gcode");
    let change = after(end, "M620 S1A");
    let start = after(change, "; filament start gcode");
    after(start, "X109.000 Y52.000");
    // The template is told where the purge starts.
    assert!(text.contains("; after X108 Y52"), "{text}");
    assert!(!text.contains("[change_filament_gcode]"));

    // An acceleration of the tower's own (WipeTower.cpp
    // `acceleration_for`): in force for each of its lines, the first after
    // the change among them, and the travel one for the ways between; not
    // on the first layer.
    let above = Layer { z: 0.4, ..second };
    let in_force_on = |second: Layer<'_>, own: f64, line: &str| {
        let fast = || PrintSettings {
            default_acceleration: 10000.0,
            travel_acceleration: 9000.0,
            prime_tower_acceleration: own,
            ..tool("PETG")
        };
        let mut out = Vec::new();
        write_tools(&mut out, &[first, second], &[fast(), fast()]).unwrap();
        let text = String::from_utf8(out).unwrap();
        let before = &text[..text.find(line).unwrap_or_else(|| panic!("{line}: {text}"))];
        (before.lines().rev())
            .find(|line| line.starts_with("M204"))
            .map(str::to_owned)
    };
    let in_force = |own: f64, line: &str| in_force_on(above, own, line);
    let said = |value: &str| Some(format!("M204 S{value}"));
    assert_eq!(
        in_force(3000.0, "G1 X105.000 Y51.000 E0.2000"),
        said("3000")
    );
    assert_eq!(
        in_force(3000.0, "G1 X109.000 Y52.000 E0.3000"),
        said("3000")
    );
    assert_eq!(in_force(3000.0, "G1 X101.000 Y51.000"), said("9000"));
    assert_ne!(
        in_force_on(second, 3000.0, "G1 X109.000 Y52.000 E0.3000"),
        said("3000")
    );
    assert_ne!(in_force(0.0, "G1 X109.000 Y52.000 E0.3000"), said("3000"));
}

#[test]
fn a_nozzle_that_scrapes_on_the_towers_side_has_its_filament_back_until_then() {
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let tool = |single_nozzle: bool| PrintSettings {
        bambu_tower: true,
        prime_tower: true,
        single_nozzle,
        tools: 1,
        z_offset: 0.05,
        retraction_length: 0.8,
        retract_length_toolchange: 2.0,
        change_filament_gcode: Some("T[next_extruder]\nG1 Z5\nG1 Z{layer_z}\n; changed".into()),
        ..bambu(&[("start", "PRINT_START")])
    };
    let visit = TowerVisit {
        gcode: "[change_filament_gcode]\nG4 S0\n; CP TOOLCHANGE SIDE SCRAPE\n\
                G1 Z[wipe_tower_scrape_z_low] F84000\n\
                G1 X8.000 Y4.000 Z[wipe_tower_scrape_z_top]\nG1 X9.000 Y4.000\n\
                G1 X5.000 Y6.000\n[wipe_tower_deretract_gcode]\n; CP TOOLCHANGE WIPE\n\
                G1 X9.000 Y6.000 E0.3000 F2000\n"
            .into(),
        origin: [100.0, 50.0],
        start: at(108.0, 52.0),
        change_start: at(108.0, 52.0),
        end: at(109.0, 56.0),
        tool_change: true,
        scrape: Some([1.5, 3.0]),
        ..TowerVisit::default()
    };
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let first = one_layer(&part, &[0..1], &[])[0];
    let visits = [visit];
    let second = Layer {
        z: 3.0,
        filament: 1,
        visits: &visits,
        loops: &[],
        islands: &[],
        ..first
    };
    let lines_of = |second: Layer<'_>, single_nozzle: bool| -> Vec<String> {
        let mut out = Vec::new();
        let tools = [tool(single_nozzle), tool(single_nozzle)];
        write_tools(&mut out, &[first, second], &tools).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("wipe_tower_"), "{text}");
        let from = text.rfind("; changed").unwrap();
        let to = from + text[from..].find("E0.3000").unwrap();
        (text[from..to].lines().skip(1))
            .filter(|line| line.starts_with("G1 "))
            .map(str::to_owned)
            .collect()
    };
    let lines = |single_nozzle: bool| lines_of(second, single_nozzle);
    let shared = lines(true);
    // To where the scrape starts, down beside the tower, up the slope, on
    // along the wall and to the purge, and only then the filament.
    let find = |what: &str| {
        (shared.iter().position(|line| line.contains(what)))
            .unwrap_or_else(|| panic!("{what}: {shared:#?}"))
    };
    let down = find("Z1.550 F84000");
    assert!(
        shared[..down]
            .iter()
            .any(|l| l.contains("X108.000 Y52.000"))
    );
    assert!(
        (shared[..down].iter()).all(|line| !line.contains('E')),
        "{shared:#?}"
    );
    assert_eq!(shared[down + 1], "G1 X108.000 Y54.000 Z3.050");
    assert_eq!(shared[down + 2], "G1 X109.000 Y54.000");
    assert_eq!(shared[down + 3], "G1 X105.000 Y56.000");
    assert_eq!(shared[down + 4], "G1 E2.00000 F1800", "{shared:#?}");
    // Run in from outside the wall: the scrape ends there, the filament is
    // pushed on there, and a thin line goes to the purge.
    let run_in = crate::TowerRunIn {
        start: at(112.0, 56.0),
        end: [5.0, 6.0],
        filament: 0.1234,
    };
    let mut runs_in = visits.clone();
    runs_in[0].run_in = Some(run_in);
    let scraped = lines_of(
        Layer {
            visits: &runs_in,
            ..second
        },
        true,
    );
    let pushed = (scraped.iter())
        .position(|line| line == "G1 E2.00000 F1800")
        .unwrap();
    assert_eq!(scraped[pushed + 1], "G1 X105.000 Y56.000 E0.1234 F600");
    // Without a scrape the nozzle comes down there straight away.
    runs_in[0].scrape = None;
    runs_in[0].gcode = "[change_filament_gcode]\nG4 S0\nG1 X9.000 Y6.000 E0.3000 F2000\n".into();
    let bare = lines_of(
        Layer {
            visits: &runs_in,
            ..second
        },
        true,
    );
    let pushed = (bare.iter())
        .position(|line| line == "G1 E2.00000 F1800")
        .unwrap();
    assert!(
        bare[..pushed]
            .iter()
            .any(|l| l.contains("X112.000 Y56.000"))
    );
    assert!(!bare.iter().any(|l| l.contains("X108.000")), "{bare:#?}");
    assert_eq!(bare[pushed + 1], "G1 X105.000 Y56.000 E0.1234 F600");
    // Each filament in a nozzle of its own: the one put away stays back, and
    // the new one, never pulled back, has nothing to push on.
    let own = lines(false);
    assert!(own.iter().any(|line| line.contains("Z1.550")));
    assert!(own.iter().all(|line| !line.contains(" E2")), "{own:#?}");
}

#[test]
fn bambus_tower_flushes_at_least_100_cubic_millimetres() {
    // One nozzle, a flush of 30 mm³ from filament 0 to 1 and none back:
    // a change on Bambu's tower flushes 100 mm³ at least, or nothing when
    // nothing is to be flushed (GCode.cpp `append_tcr`,
    // `g_min_purge_volume`).
    // Each change in a visit of the tower, as edge-tower's `type1` writes
    // it; the floor and the grab are kept by the change made there
    // (`bambu_change`, `swap`'s `on_tower`).
    let visit = TowerVisit {
        gcode: "[change_filament_gcode]\nG1 X5.000 Y1.000 E0.2000 F3000\n".into(),
        tool_change: true,
        flush: None,
        chute: None,
        reheats_after_cooling: true,
        ..TowerVisit::default()
    };
    let visits = [visit];
    let tool = |tower: bool, flush: f64, grab: f64| PrintSettings {
        bambu_tower: true,
        prime_tower: tower,
        single_nozzle: true,
        tools: 1,
        flush_volumes: vec![0.0, flush, 0.0, 0.0],
        grab_length: grab,
        change_filament_gcode: Some(
            "; flush [flush_length] {flush_length_1} {flush_length_2}\nT[next_extruder]".into(),
        ),
        ..bambu(&[("start", "PRINT_START")])
    };
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let first = one_layer(&part, &[0..1], &[])[0];
    let flushes_of = |filaments: [usize; 3], tower: bool, flush: f64, grab: f64| -> Vec<String> {
        let layers: Vec<Layer<'_>> = filaments
            .iter()
            .map(|&filament| Layer {
                filament,
                visits: if tower { &visits } else { &[] },
                ..first
            })
            .collect();
        let mut out = Vec::new();
        write_tools(
            &mut out,
            &layers,
            &[tool(tower, flush, grab), tool(tower, flush, grab)],
        )
        .unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("; flush "))
            .map(str::to_owned)
            .collect()
    };
    let flushes = |filaments: [usize; 3], tower: bool| flushes_of(filaments, tower, 30.0, 0.0);
    let area = std::f32::consts::PI * 0.875 * 0.875;
    let length = |volume: f32| format!("{:.4}", (volume / area) as f64);
    let floored = length(100.0).trim_end_matches('0').to_owned();
    // A Bambu Lab printer pushing 17.4 mm out to grab the new filament (the
    // A2L) flushes 41.76 mm³ less (Print.cpp `_make_wipe_tower`): 200 mm³
    // is 158.24, still over the floor; 120 is 78.24, floored at 100.
    let grabbed = flushes_of([0, 1, 0], true, 200.0, 17.4);
    assert!(
        grabbed[1].starts_with(&format!("; flush {}", &length(158.24)[..6])),
        "{grabbed:?}"
    );
    let grabbed = flushes_of([0, 1, 0], true, 120.0, 17.4);
    assert!(
        grabbed[1].starts_with(&format!("; flush {}", &length(100.0)[..6])),
        "{grabbed:?}"
    );
    // (The first is the print's taking up of filament 0.)
    let tower = flushes([0, 1, 0], true);
    assert_eq!(tower.len(), 3, "{tower:?}");
    assert_eq!(tower[1], format!("; flush {floored} {floored} 0"));
    assert_eq!(tower[2], "; flush 0 0 0");
    // Of 200 mm³ 60 went into supports: 140 are left to flush, and of one
    // all used up nothing.
    let left = |left: f64| -> String {
        let visits = [TowerVisit {
            flush: Some(left),
            ..visits[0].clone()
        }];
        let layers = [0, 1].map(|filament| Layer {
            filament,
            visits: &visits,
            ..first
        });
        let mut out = Vec::new();
        let tools = [tool(true, 200.0, 0.0), tool(true, 200.0, 0.0)];
        write_tools(&mut out, &layers, &tools).unwrap();
        let text = String::from_utf8(out).unwrap();
        let mut flushes = text.lines().filter(|line| line.starts_with("; flush "));
        flushes.next_back().unwrap().to_owned()
    };
    assert!(left(140.0).starts_with(&format!("; flush {}", &length(140.0)[..6])));
    assert_eq!(left(0.0), "; flush 0 0 0");
    // With the flush in the tower (`flush_into_prime_tower`) the change is
    // told what the tower left of it, whatever the flushing volume: nothing
    // mostly.
    let chute = |left: f64| -> String {
        let visits = [TowerVisit {
            chute: Some(left),
            ..visits[0].clone()
        }];
        let layers = [0, 1].map(|filament| Layer {
            filament,
            visits: &visits,
            ..first
        });
        let mut out = Vec::new();
        let tools = [tool(true, 200.0, 17.4), tool(true, 200.0, 17.4)];
        write_tools(&mut out, &layers, &tools).unwrap();
        let text = String::from_utf8(out).unwrap();
        let mut flushes = text.lines().filter(|line| line.starts_with("; flush "));
        flushes.next_back().unwrap().to_owned()
    };
    assert_eq!(chute(0.0), "; flush 0 0 0");
    assert!(chute(140.0).starts_with(&format!("; flush {}", &length(140.0)[..6])));
    // With no tower the change gives the volume as it is (`set_extruder`).
    let bare = flushes([0, 1, 0], false);
    assert!(
        bare[1].starts_with(&format!("; flush {}", &length(30.0)[..6])),
        "{bare:?}"
    );
}

/// A copy labelled for cancelling, a 10 mm square at `x`.
fn copy_at(name: &str, object: usize, identify: u32, x: f64) -> ObjectLabel {
    ObjectLabel {
        name: name.to_owned(),
        object,
        copy: 0,
        unique: object,
        identify,
        centre: [x + 5.0, 5.0],
        shift: None,
        hull: [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
        bounds: [x, 0.0, 0.0, x + 10.0, 10.0, 10.0],
    }
}

#[test]
fn each_copy_is_labelled_round_its_own_islands() {
    // Two squares 30 mm apart, the second's island given first.
    let loops = [wall(30.0, 0.0, 10.0, 0), wall(0.0, 0.0, 10.0, 0)];
    let fill = [
        line((2.0, 5.0), (8.0, 5.0), Role::SolidInfill),
        line((32.0, 5.0), (38.0, 5.0), Role::SolidInfill),
    ];
    let layers = one_layer(&loops, &[0..1, 1..2], &fill);
    let labelled = |labels: Option<Labelling>, comments: bool| {
        let mut settings = basic();
        settings.labels = labels;
        settings.label_comments = comments;
        settings.plate.labels = vec![copy_at("a b", 0, 7, 0.0), copy_at("c", 1, 3, 30.0)];
        print(&layers, &settings).0
    };
    let plain = print(&layers, &basic()).0;
    // Nothing labelled and no comments: nothing written of it.
    assert_eq!(labelled(None, false), plain);
    let klipper = labelled(Some(Labelling::Klipper), false);
    assert!(klipper.contains(
        "EXCLUDE_OBJECT_DEFINE NAME=a_b_id_0_copy_0 CENTER=5,5 POLYGON=[[0,0],[10,0],[10,10],[0,10],[0,0]]\n"
    ));
    // Each copy's walls and fill between its start and its end, the
    // copies one after the other, in the plate's order of them.
    let marks: Vec<&str> = (klipper.lines())
        .filter(|line| {
            line.starts_with("EXCLUDE_OBJECT_START") || line.starts_with("EXCLUDE_OBJECT_END")
        })
        .collect();
    assert_eq!(marks.len(), 4);
    let between = |text: &str, from: &str, to: &str| -> Vec<f64> {
        let start = text.find(from).unwrap();
        let end = start + text[start..].find(to).unwrap();
        moves(&text[start..end])
            .filter_map(|line| word(line, 'X'))
            .collect()
    };
    for (name, low) in [("a_b_id_0_copy_0", 0.0), ("c_id_1_copy_0", 30.0)] {
        let xs = between(
            &klipper,
            &format!("EXCLUDE_OBJECT_START NAME={name}"),
            &format!("EXCLUDE_OBJECT_END NAME={name}"),
        );
        assert!(!xs.is_empty());
        assert!(
            xs.iter().all(|x| (low - 1.0..=low + 11.0).contains(x)),
            "{name}: {xs:?}"
        );
    }
    // The same lines laid, the copies in the reference's order: of two,
    // the second first (`chain_points.rs`).
    let laid = |text: &str| -> f64 {
        moves(text)
            .filter_map(|line| word(line, 'E'))
            .filter(|e| *e > 0.0)
            .sum()
    };
    assert!((laid(&klipper) - laid(&plain)).abs() < 1e-9);
    assert!(
        klipper.find("NAME=c_id_1_copy_0\nG1").unwrap()
            < klipper.find("START NAME=a_b_id").unwrap()
    );
    // Bambu Lab's: numbered in the header, each by its bit, with comments.
    let bambu = labelled(Some(Labelling::Bambu), true);
    assert!(bambu.contains("; model label id: 3,7\n"));
    assert!(bambu.contains("; printing object a b id:0 copy 0\n"));
    assert!(bambu.contains("; start printing object, unique label id: 7\nM624 AgAAAAAAAAA=\n"));
    assert!(bambu.contains("; stop printing object, unique label id: 3\nM625\n"));
    assert!(!bambu.contains("EXCLUDE_OBJECT"));
    // Marlin's: each defined before the print, then by number.
    let marlin = labelled(Some(Labelling::Marlin), false);
    assert!(marlin.contains("M486 S0\nM486 Aa_b_id_0_copy_0\nM486 S-1\n"));
    assert_eq!(marlin.matches("M486 S-1\n").count(), 4);
}

/// The loop over `print_wipe_extrusions` in GCode.cpp `process_layer`: what a
/// change is flushed into goes first, of whichever copy, so that no other
/// copy's walls take the old colour.
#[test]
fn what_a_change_is_flushed_into_goes_before_every_copys_own() {
    // The infill of the first copy, and the walls of the second, which
    // prints before it.
    let outline = [square(0.0, 0.0, 10.0), square(30.0, 0.0, 10.0)].concat();
    let infill = [line((2.0, 5.0), (8.0, 5.0), Role::SparseInfill)];
    let walls = [wall(30.0, 0.0, 10.0, 0)];
    let mut settings = basic();
    settings.plate.labels = vec![copy_at("a", 0, 7, 0.0), copy_at("c", 1, 3, 30.0)];
    for labels in [None, Some(Labelling::Klipper)] {
        settings.labels = labels;
        let first = |ahead: bool| {
            let own = one_layer(&walls, &[0..1], &[]);
            let own = Layer {
                outline: &outline,
                ..own.into_iter().next().unwrap()
            };
            let flushed = Layer {
                loops: &[],
                islands: &[],
                paths: &infill,
                ahead,
                ..own
            };
            let text = print(&[flushed, own], &settings).0;
            (moves(&text).find(|line| word(line, 'E').is_some_and(|e| e > 0.0)))
                .and_then(|line| word(line, 'X'))
                .unwrap()
        };
        assert!(first(true) < 10.0);
        // Two regions laid in one turn are taken together.
        assert!(first(false) > 20.0);
    }
}

/// Where paint cuts a part in pieces that one filament lays, the walls of all
/// of them go before the fill of any (GCode.cpp `process_layer`: an island's
/// `by_region` has all a region lays on it). Two parts are laid one by one.
#[test]
fn the_walls_of_all_pieces_of_an_island_go_before_their_fill() {
    let walls = [wall(0.0, 0.0, 10.0, 0), wall(12.0, 0.0, 10.0, 0)];
    let infill = [
        line((2.0, 5.0), (8.0, 5.0), Role::SparseInfill),
        line((14.0, 5.0), (20.0, 5.0), Role::SparseInfill),
    ];
    let whole = square(-0.5, -0.5, 23.0);
    let apart = [square(-0.5, -0.5, 11.0), square(11.5, -0.5, 11.0)].concat();
    let mut settings = basic();
    settings.plate.labels = vec![copy_at("a", 0, 7, 0.0)];
    for labels in [None, Some(Labelling::Klipper)] {
        settings.labels = labels;
        let kinds = |outline: &[ExPolygon]| -> Vec<String> {
            let own = one_layer(&walls, &[0..1, 1..2], &infill);
            let own = Layer {
                outline,
                ..own.into_iter().next().unwrap()
            };
            (print(&[own], &settings).0.lines())
                .filter_map(|line| line.strip_prefix(";TYPE:"))
                .filter(|kind| *kind != "Custom")
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(kinds(&whole), ["Outer wall", "Sparse infill"]);
        let (wall, fill) = ("Outer wall", "Sparse infill");
        assert_eq!(kinds(&apart), [wall, fill, wall, fill]);
    }
}

#[test]
fn copies_are_named_in_comments_without_being_labelled_for_cancelling() {
    // `gcode_label_objects` on and `exclude_object` off, as on most
    // printers but Bambu Lab's: the reference names each copy where it
    // starts and stops all the same (GCode.cpp `process_layer`), copy by
    // copy, and writes nothing to cancel one by.
    let loops = [wall(30.0, 0.0, 10.0, 0), wall(0.0, 0.0, 10.0, 0)];
    let fill = [
        line((2.0, 5.0), (8.0, 5.0), Role::SolidInfill),
        line((32.0, 5.0), (38.0, 5.0), Role::SolidInfill),
    ];
    let layers = one_layer(&loops, &[0..1, 1..2], &fill);
    let mut settings = basic();
    settings.labels = None;
    settings.label_comments = true;
    settings.plate.labels = vec![copy_at("a b", 0, 7, 0.0), copy_at("c", 1, 3, 30.0)];
    let text = print(&layers, &settings).0;
    let marks: Vec<&str> = (text.lines())
        .filter(|line| line.contains("printing object"))
        .collect();
    // Two copies chain the same either way round; the reference's queue
    // leaves the second on top (ShortestPath.cpp
    // `chain_print_object_instances`, `chain_points.rs`).
    assert_eq!(
        marks,
        [
            "; printing object c id:1 copy 0",
            "; stop printing object c id:1 copy 0",
            "; printing object a b id:0 copy 0",
            "; stop printing object a b id:0 copy 0",
        ]
    );
    for none in ["EXCLUDE_OBJECT", "M486", "M624", "M625", "unique label id"] {
        assert!(!text.contains(none), "{none}");
    }
    // Each copy's lines between its own two comments.
    let start = text.find("; printing object c").unwrap();
    let end = text.find("; stop printing object c").unwrap();
    let xs: Vec<f64> = moves(&text[start..end])
        .filter_map(|line| word(line, 'X'))
        .collect();
    assert!(
        !xs.is_empty() && xs.iter().all(|x| (29.0..=41.0).contains(x)),
        "{xs:?}"
    );
    // With the setting off, no comments.
    settings.label_comments = false;
    assert!(!print(&layers, &settings).0.contains("printing object"));
}

#[test]
fn copies_printed_object_by_object_are_each_finished_before_the_next() {
    // Two 10 mm squares 30 mm apart, three layers each, the second copy
    // printed first: its layers, then the first's.
    let walls = [wall(30.0, 0.0, 10.0, 0), wall(0.0, 0.0, 10.0, 0)];
    let layer = |z: f64, at: usize| Layer {
        z,
        loops: &walls[at..at + 1],
        islands: std::slice::from_ref(&(0..1)),
        ..one_layer(&[], &[], &[])[0]
    };
    let layers: Vec<Layer<'_>> = (0..2)
        .flat_map(|at| (1..=3).map(move |n| layer(0.2 * n as f64, at)))
        .collect();
    let mut settings = basic();
    settings.machine_start_gcode = Some(String::new());
    settings.labels = Some(Labelling::Klipper);
    settings.nozzle_temperature_initial_layer = 215.0;
    settings.nozzle_temperature = 205.0;
    settings.printing_by_object_gcode = Some("; next object {current_object_idx}".into());
    settings.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
    settings.plate.by_object = vec![
        ObjectRun {
            copy: 1,
            entries: 0..3,
            tower: None,
            nozzles: Vec::new(),
        },
        ObjectRun {
            copy: 0,
            entries: 3..6,
            tower: None,
            nozzles: Vec::new(),
        },
    ];
    let (text, _) = print(&layers, &settings);
    // Six layers, numbered on through both copies.
    assert_eq!(text.matches(";LAYER_CHANGE").count(), 6);
    assert!(text.contains("; total layer number: 6\n"));
    // Between the two: up to the top printed so far (lifted, 0.4 mm
    // over its 0.6) and over to the
    // middle of the next copy's box, its first layer's temperature, the
    // printer's own G-code, then its first layer.
    let between = &text[text.rfind("EXCLUDE_OBJECT_END NAME=b_id_1_copy_0").unwrap()..];
    let between = &between[..between.find(";LAYER_CHANGE").unwrap()];
    let lines: Vec<&str> = between.lines().collect();
    assert!(lines[1].starts_with("G1 Z1.000"), "{between}");
    assert!(lines[2].starts_with("G1 X5.000 Y5.000"), "{between}");
    assert!(between.contains("M104 S215 ; set nozzle temperature\n; next object 1\n"));
    // Each copy's second layer goes to the later layers' temperature.
    assert_eq!(text.matches("M104 S205\n").count(), 2);
    // The first copy's walls all come before the second's.
    let xs: Vec<f64> = moves(&text)
        .filter(|line| line.contains(" E"))
        .filter_map(|line| word(line, 'X'))
        .collect();
    let first_a = xs.iter().position(|x| *x < 20.0).unwrap();
    assert!(xs[..first_a].iter().all(|x| *x > 20.0));
    assert!(xs[first_a..].iter().all(|x| *x < 20.0));

    // The bed goes by what was last set (GCodeWriter.cpp
    // `m_last_bed_temperature`): down at each copy's second layer and
    // back up before the next copy.
    let beds = |settings: &PrintSettings| -> Vec<String> {
        let (text, _) = print(&layers, settings);
        text.lines()
            .filter(|line| line.ends_with("; set bed temperature"))
            .map(str::to_owned)
            .collect()
    };
    settings.bed_temperature_initial_layer = Some(60.0);
    settings.bed_temperature = Some(55.0);
    assert_eq!(
        beds(&settings),
        [
            "M140 S55 ; set bed temperature",
            "M140 S60 ; set bed temperature",
            "M140 S55 ; set bed temperature",
        ]
    );
    // One temperature throughout, for Klipper: written at the first
    // copy's second layer, where the writer has none on record, and not
    // again.
    settings.bed_temperature = Some(60.0);
    settings.klipper = true;
    settings.acceleration_form = AccelerationForm::Klipper;
    assert_eq!(beds(&settings), ["M140 S60 ; set bed temperature"]);
}

/// A bed-slinger's layer change is told the mass printed so far and the
/// Y acceleration it allows (GCode.cpp `mass_load_limited_machine_acceleration`):
/// the motor's force over the bed and the part, at most the machine's Y
/// limit; that limit alone on the first layer, with nothing printed.
#[test]
fn the_layer_change_is_told_the_mass_on_the_bed() {
    let mut settings = profile(&[(
        "after",
        "M201 N1 Y[curr_y_acceleration_limit] ; {curr_accumulated_mass} {curr_layer_mass}",
    )]);
    settings.filament_density = Some(1.25);
    for (key, value) in [
        ("machine_max_force_Y", "21.5"),
        ("machine_bed_mass_Y", "2700"),
    ] {
        settings.variables.set(key, Value::text(value));
    }
    settings.variables.set_list(
        "machine_max_acceleration_y",
        vec![Value::text("8000"), Value::text("9000")],
    );
    let text = printed(3, &settings);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("M201 N1"))
        .collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert_eq!(lines[0], "M201 N1 Y8000 ; 0 0");
    let read = |line: &str| -> Vec<f64> {
        line.split([' ', 'Y'])
            .filter_map(|word| word.parse::<f64>().ok())
            .collect()
    };
    let (second, third) = (read(lines[1]), read(lines[2]));
    // Y limit, grams so far, grams the layer added; six digits each.
    assert!(
        second[1] > 0.0 && (second[1] - second[2]).abs() < 1e-6,
        "{lines:?}"
    );
    assert!((third[1] - second[1] - third[2]).abs() < 1e-5, "{lines:?}");
    for values in [&second, &third] {
        let expected = 21.5e6 / (2700.0 + values[1]);
        assert!(
            values[0] < 8000.0 && (values[0] - expected).abs() < 0.01,
            "{lines:?}"
        );
    }
    // Without the model, the machine's lowest Y limit.
    settings
        .variables
        .set("machine_max_force_Y", Value::text("0"));
    let text = printed(3, &settings);
    assert!(
        text.lines()
            .filter(|line| line.starts_with("M201 N1 Y8000 ;"))
            .count()
            == 3
    );
}

/// With `farthest_point_timelapse` a Bambu Lab printer of one nozzle takes
/// its picture the moment the nozzle reaches where the layer is farthest
/// from the camera at the bed's origin (GCode.cpp
/// `compute_farthest_point`, `check_and_insert_inline_timelapse`): here
/// the wall's corner at (10, 10), with nothing pulled back; without it, as
/// the layer starts.
#[test]
fn the_timelapse_picture_is_taken_at_the_farthest_point() {
    let mut settings = PrintSettings {
        time_lapse: Some((
            "; TIMELAPSE inline={timelapse_inline_photo} far={farthest_point_timelapse_enabled}"
                .into(),
            Timelapse::LayerStart { bambu: true },
        )),
        ..bambu(&[("start", "PRINT_START"), ("after", "; LAYER CHANGE")])
    };
    settings
        .variables
        .set("farthest_point_timelapse", Value::text("1"));
    let text = printed(2, &settings);
    let second = text.split("; CHANGE_LAYER").nth(2).unwrap();
    let lines: Vec<&str> = second.lines().collect();
    let photo = lines
        .iter()
        .position(|line| line.starts_with("; TIMELAPSE"))
        .unwrap_or_else(|| panic!("{second}"));
    assert_eq!(lines[photo], "; TIMELAPSE inline=true far=true");
    assert!(
        lines[photo - 1].starts_with("G1 X10.000 Y10.000 E"),
        "{second}"
    );
    assert!(second.find("; LAYER CHANGE").unwrap() < second.find("; TIMELAPSE").unwrap());
    assert_eq!(second.matches("; TIMELAPSE").count(), 1);
    // Smooth timelapse, or the setting off: as the layer starts.
    for (key, value) in [("timelapse_type", "1"), ("farthest_point_timelapse", "0")] {
        let mut settings = settings.clone();
        settings.variables.set(key, Value::text(value));
        let text = printed(2, &settings);
        let second = text.split("; CHANGE_LAYER").nth(2).unwrap();
        assert!(
            second.contains("; TIMELAPSE inline=false far=false"),
            "{second}"
        );
        assert!(second.find("; TIMELAPSE").unwrap() < second.find("; LAYER CHANGE").unwrap());
    }
}

/// The reference's cooling follows a timelapse template's moves
/// (CoolingBuffer.cpp `parse`), so the travel back from where the
/// template left the head counts towards the layer's time and the
/// travelled length; an arc that ends where it starts is a whole turn
/// (Circle.cpp `calc_arc_radian`).
#[test]
fn the_way_back_from_a_timelapse_template_is_timed() {
    let moves = template_seconds("G2 Z1.6 I0.86 J0.86 P1 F20000", [5.0, 5.0], 1.2, 600.0);
    let turn = (TAU * 0.86f64.hypot(0.86)).hypot(0.4);
    assert!(
        (moves.seconds - turn / (20000.0 / 60.0)).abs() < 1e-9,
        "{moves:?}"
    );
    assert_eq!((moves.end, moves.feedrate), ([5.0, 5.0], 20000.0));
    let moves = template_seconds(
        "G1 X0 Y128 F18000\n    G0 Z1.6 F4000\nG91\nG1 X-10\nG90",
        [0.0, 0.0],
        1.2,
        600.0,
    );
    assert_eq!((moves.end, moves.feedrate), ([-10.0, 128.0], 4000.0));

    let with = |template: &str| {
        let settings = PrintSettings {
            time_lapse: Some((template.into(), Timelapse::LayerStart { bambu: true })),
            ..bambu(&[("start", "PRINT_START")])
        };
        printed_with_summary(2, &settings).1
    };
    let still = with("; TIMELAPSE");
    let away = with("; TIMELAPSE\nG1 X100 Y100 F6000");
    // The template's own move, and the way back from (100, 100) to the
    // fill, each counted.
    let template = 10.0f64.hypot(10.0).max(90.0f64.hypot(90.0));
    assert!(
        away.travel_mm - still.travel_mm > 100.0,
        "{} against {}",
        away.travel_mm,
        still.travel_mm
    );
    assert!(away.seconds - still.seconds > template / 100.0, "{away:?}");
}

/// The farthest point is an outer wall's; on a layer with none, the
/// sparse, solid or top fill's or the support's; never a bridge's or the
/// bottom surface's.
#[test]
fn the_farthest_point_prefers_the_outer_wall() {
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(1.0, 1.0, 8.0, 1)];
    let fill = [
        line((2.0, 2.0), (30.0, 2.0), Role::SparseInfill),
        line((2.0, 2.0), (50.0, 2.0), Role::BridgeInfill),
    ];
    let layer = Layer {
        paths: &fill,
        ..one_layer(&loops, &[0..2], &[])[0]
    };
    assert_eq!(
        bambu_vars::farthest_point(&[layer]),
        Some(Point2::from_mm(10.0, 10.0))
    );
    let inner = [wall(1.0, 1.0, 8.0, 1)];
    let layer = Layer {
        paths: &fill,
        ..one_layer(&inner, &[0..1], &[])[0]
    };
    assert_eq!(
        bambu_vars::farthest_point(&[layer]),
        Some(Point2::from_mm(30.0, 2.0))
    );
    let layer = one_layer(&inner, &[0..1], &[])[0];
    assert_eq!(bambu_vars::farthest_point(&[layer]), None);
}

#[test]
fn a_layer_with_nothing_to_lay_is_neither_written_nor_counted() {
    // GCode.cpp `process_layer` writes nothing for a layer with no
    // extruders: a pointed top can leave one whose slice holds no line.
    // Nor does it count among the print's layers
    // (`count_printed_layers`), whose last number is then their count.
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let [first] = one_layer(&loops, &[0..1], &[]);
    let second = Layer { z: 0.4, ..first };
    let empty = Layer {
        z: 0.6,
        loops: &[],
        islands: &[],
        ..first
    };
    let settings = PrintSettings {
        layer_change_gcode: Some(";AT {layer_num} OF {total_layer_count}".to_owned()),
        ..basic()
    };
    let (text, _) = print(&[first, second, empty], &settings);
    assert_eq!(text.matches(";LAYER_CHANGE").count(), 2, "{text}");
    assert!(!text.contains(";Z:0.600"));
    assert!(text.contains(";AT 1 OF 2"), "{text}");
    assert!(text.contains("; total layer number: 2"));
    assert!(text.contains("; total layers count = 2"));
}

#[test]
fn a_layer_with_a_visit_to_bambus_tower_alone_is_written() {
    // The gap over a raft: nothing of an object there, but the tower has a
    // layer in it that its next one stands on.
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let [first] = one_layer(&loops, &[0..1], &[]);
    let visits = [TowerVisit {
        gcode: "G1 X1.000 Y1.000\nG1 X5.000 Y1.000 E0.2000 F3000\n".into(),
        origin: [100.0, 50.0],
        start: Point2::from_mm(101.0, 51.0),
        end: Point2::from_mm(105.0, 51.0),
        ..TowerVisit::default()
    }];
    let gap = Layer {
        z: 0.4,
        loops: &[],
        islands: &[],
        visits: &visits,
        ..first
    };
    let settings = PrintSettings {
        bambu_tower: true,
        prime_tower: true,
        ..basic()
    };
    let (text, _) = print(&[first, gap, Layer { z: 0.6, ..first }], &settings);
    assert_eq!(text.matches(";LAYER_CHANGE").count(), 3, "{text}");
    assert!(text.contains("G1 X105.000 Y51.000 E0.2000 F3000"), "{text}");
}

#[test]
fn the_z_offset_is_added_to_every_height_the_nozzle_is_sent_to() {
    // Templates are told the layers' own heights, without the offset
    // (GCode.cpp `process_layer`, `layer_z` and `max_layer_z`).
    let plain = PrintSettings {
        z_hop: 0.4,
        ..profile(&[
            ("before", ";BEFORE [layer_z] [max_layer_z]"),
            ("start", ";START"),
        ])
    };
    let shifted = PrintSettings {
        z_offset: 0.3,
        ..plain.clone()
    };
    let (without, with) = (printed(3, &plain), printed(3, &shifted));
    assert_eq!(without.lines().count(), with.lines().count());
    let mut heights = 0;
    for (a, b) in without.lines().zip(with.lines()) {
        let code = |line: &str| line.split(';').next().unwrap_or("").trim().to_owned();
        let is_move = ["G0 ", "G1 ", "G2 ", "G3 "]
            .iter()
            .any(|start| code(a).starts_with(start));
        match (is_move, word(&code(a), 'Z'), word(&code(b), 'Z')) {
            (true, Some(low), Some(high)) => {
                assert!((high - low - 0.3).abs() < 1e-9, "{a} / {b}");
                heights += 1;
            }
            _ => assert_eq!(a, b),
        }
    }
    assert!(heights >= 6, "{heights}");
    assert!(with.contains(";BEFORE 0.4 0.4"), "{with}");
    let told = PrintSettings {
        machine_start_gcode: Some(";OFFSET [z_offset]".into()),
        ..shifted
    };
    assert!(printed(1, &told).contains(";OFFSET 0.3"));
    assert!(with.contains(";Z:0.600"));
}

#[test]
fn a_filaments_z_offset_is_added_to_the_printers() {
    let settings = edge_config::Settings::from_json(
        r#"{"z_offset": "-0.1", "filament_z_offset": ["0.25", "0.05"]}"#,
    )
    .unwrap();
    let first = PrintSettings::for_filament(&settings, 0).unwrap();
    let second = PrintSettings::for_filament(&settings, 1).unwrap();
    assert!((first.z_offset - 0.15).abs() < 1e-9);
    assert!((second.z_offset + 0.05).abs() < 1e-9);
}

#[test]
fn the_chamber_is_heated_before_the_start_gcode_and_put_off_at_the_end() {
    let heated = PrintSettings {
        activate_chamber_temp_control: true,
        chamber_temperature: 45.0,
        auxiliary_fans: vec![auxiliary_fan(0)],
        ..profile(&[("start", "START"), ("end", "END")])
    };
    let text = printed(1, &heated);
    let custom = text.find(";TYPE:Custom\n").unwrap();
    assert!(
        text[custom..].starts_with(
            ";TYPE:Custom\nM106 P2 S255 \nM191 S45 ;set chamber_temperature and wait for it to be reached\n\
             M106 P2 S0 \nSTART\n"
        ),
        "{text}"
    );
    assert!(text.contains("END\nM141 S0;set chamber_temperature\n"));
    // A start G-code that sets the chamber itself is left to.
    let own = PrintSettings {
        machine_start_gcode: Some("  M191 S50\nSTART".into()),
        ..heated.clone()
    };
    let text = printed(1, &own);
    assert!(!text.contains("M191 S45"));
    assert!(text.contains("M141 S0"));
    // Without a temperature, or not asked for, or on a printer that has no
    // such control, nothing.
    for off in [
        PrintSettings {
            chamber_controlled: false,
            ..heated.clone()
        },
        PrintSettings {
            chamber_temperature: 0.0,
            ..heated.clone()
        },
        PrintSettings {
            activate_chamber_temp_control: false,
            ..heated.clone()
        },
    ] {
        let text = printed(1, &off);
        assert!(!text.contains("M191") && !text.contains("M141"));
    }
    // Bambu Lab's own start G-code heats and waits.
    let bambu = PrintSettings {
        bambu: true,
        ..heated.clone()
    };
    let text = printed(1, &bambu);
    assert!(!text.contains("M191") && text.contains("M141 S0"));
    assert!(sets_chamber("M141 S40") && sets_chamber("\tM191") && !sets_chamber("M1410 S2"));
    assert!(!sets_chamber("; M141 S40") && !sets_chamber("G1 M141"));
}

#[test]
fn a_running_part_fan_is_never_told_less_than_the_printers_floor() {
    let ramped = PrintSettings {
        fan_min_speed: 10.0,
        fan_max_speed: 60.0,
        full_fan_speed_layer: 5,
        close_fan_the_first_x_layers: 1,
        ..basic()
    };
    let speeds = |settings: &PrintSettings| -> Vec<u32> {
        printed(6, settings)
            .lines()
            .filter_map(|line| line.strip_prefix("M106 S"))
            .map(|speed| speed.parse().unwrap())
            .collect()
    };
    let free = speeds(&ramped);
    assert!(
        free.iter().any(|speed| (1..102).contains(speed)),
        "{free:?}"
    );
    let floored = speeds(&PrintSettings {
        part_fan_floor: cooling::pwm(40.0),
        ..ramped
    });
    // The same commands, each raised to the floor where it runs at all.
    assert_eq!(free.len(), floored.len());
    for (free, floored) in free.iter().zip(&floored) {
        assert_eq!(*floored, if *free == 0 { 0 } else { (*free).max(102) });
    }
}

#[test]
fn support_interfaces_have_a_fan_speed_of_their_own_once_the_fan_is_on() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let support = [
        line((20.0, 0.0), (30.0, 0.0), Role::Support),
        line((20.0, 6.0), (30.0, 6.0), Role::SupportInterface),
    ];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            support: &support,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let settings = PrintSettings {
        support_interface_fan_speed: Some(30.0),
        close_fan_the_first_x_layers: 1,
        ..basic()
    };
    let text = print(&layers, &settings).0;
    let (first, second) = text.split_at(text.rfind(";LAYER_CHANGE").unwrap());
    // Not while the fan is kept off.
    assert!(!first.contains("M106 S76"), "{first}");
    // On for the interface, back to the layer's for what follows.
    let order: Vec<&str> = second
        .lines()
        .filter(|line| line.starts_with(";TYPE:") || line.starts_with("M106 S"))
        .collect();
    assert_eq!(
        order,
        [
            "M106 S76",
            ";TYPE:Support interface",
            "M106 S255",
            ";TYPE:Support",
            ";TYPE:Outer wall",
            "M106 S0"
        ],
        "{second}"
    );
    // None asked for: the layer's speed throughout.
    let plain = print(&layers, &basic()).0;
    assert!(!plain.contains("M106 S76"));
}

fn jerks(form: JerkForm) -> settings::Jerks {
    settings::Jerks {
        default: 8.0,
        outer_wall: 6.0,
        inner_wall: 7.0,
        infill: 10.0,
        top_surface: 5.0,
        initial_layer: 4.0,
        travel: 12.0,
        first_layer_travel: 3.0,
        form,
        max: [0.0, 0.0],
        bambu: None,
    }
}

#[test]
fn each_kind_of_line_has_its_jerk() {
    let j = jerks(JerkForm::Marlin);
    assert_eq!(j.of_line(Role::ExternalPerimeter, true), 4.0);
    assert_eq!(j.of_line(Role::ExternalPerimeter, false), 6.0);
    assert_eq!(j.of_line(Role::Perimeter, false), 7.0);
    assert_eq!(j.of_line(Role::TopSolidInfill, false), 5.0);
    assert_eq!(j.of_line(Role::SparseInfill, false), 10.0);
    assert_eq!(j.of_line(Role::Ironing, false), 10.0);
    // Overhang walls, gap fill and support are none of those.
    assert_eq!(j.of_line(Role::OverhangPerimeter, false), 8.0);
    assert_eq!(j.of_line(Role::GapFill, false), 8.0);
    assert_eq!(j.of_line(Role::Support, false), 8.0);
    let unset = settings::Jerks {
        top_surface: 0.0,
        ..j
    };
    assert_eq!(unset.of_line(Role::TopSolidInfill, false), 10.0);
}

#[test]
fn jerks_are_set_with_the_acceleration_before_each_feature() {
    // Marlin: `M205 X Y` after the acceleration, before the tag.
    let marlin = PrintSettings {
        acceleration_form: AccelerationForm::Single,
        default_acceleration: 10000.0,
        outer_wall_acceleration: 5000.0,
        jerks: Some(jerks(JerkForm::Marlin)),
        ..basic()
    };
    let text = printed(2, &marlin);
    let (first, second) = text.split_at(text.rfind(";LAYER_CHANGE").unwrap());
    // The first layer's jerk, and its travels' own.
    assert!(
        first.contains("M205 X4 Y4\n") && first.contains("M205 X3 Y3\n"),
        "{first}"
    );
    assert!(
        second.contains("M204 S5000\nM205 X6 Y6\n;TYPE:Outer wall"),
        "{second}"
    );
    assert!(
        second.contains("M205 X10 Y10\n;TYPE:Sparse infill"),
        "{second}"
    );
    // Back to the default as the second layer starts, then the travel's.
    assert!(second.contains("M205 X8 Y8\n") && second.contains("M205 X12 Y12\n"));
    // Held to the machine's: no command for a jerk that comes out the same.
    let held = PrintSettings {
        jerks: Some(settings::Jerks {
            max: [9.0, 9.0],
            ..jerks(JerkForm::Marlin)
        }),
        ..marlin.clone()
    };
    assert!(!printed(2, &held).contains("M205 X10") && !printed(2, &held).contains("M205 X12"));
    // Klipper: one line for both.
    let klipper = PrintSettings {
        acceleration_form: AccelerationForm::Klipper,
        jerks: Some(jerks(JerkForm::Klipper)),
        ..marlin.clone()
    };
    let text = printed(2, &klipper);
    assert!(
        text.contains("SET_VELOCITY_LIMIT ACCEL=5000 SQUARE_CORNER_VELOCITY=6\n;TYPE:Outer wall"),
        "{text}"
    );
    // A template that sets a jerk is followed by the writer's again.
    let told = PrintSettings {
        layer_change_gcode: Some("M205 X20 Y20".into()),
        ..marlin.clone()
    };
    let text = printed(2, &told);
    let second = text.split(";LAYER_CHANGE").last().unwrap();
    assert!(second.contains("M205 X20 Y20\n"), "{second}");
    assert!(sets_jerk("m205 x5") && sets_jerk("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=5"));
    assert!(!sets_jerk("M205 J0.02") && !sets_jerk("SET_VELOCITY_LIMIT ACCEL=500"));
    // Without a default jerk, none.
    assert!(
        !printed(
            2,
            &PrintSettings {
                jerks: None,
                ..marlin
            }
        )
        .contains("M205")
    );
}

#[test]
fn marlin_2_is_told_its_junction_deviation_on_the_first_layer() {
    let settings = PrintSettings {
        junction_deviation: Some((0.02, 0.013)),
        ..basic()
    };
    let text = printed(3, &settings);
    assert_eq!(text.matches("M205 J").count(), 1, "{text}");
    assert!(text.contains("M205 J0.013\n"));
    let read = |json: &str| {
        PrintSettings::from_settings(&edge_config::Settings::from_json(json).unwrap())
            .unwrap()
            .junction_deviation
    };
    let marlin2 = r#"{"gcode_flavor": "marlin2", "default_junction_deviation": "0.02",
        "machine_max_junction_deviation": ["0.05", "0.05"]}"#;
    assert_eq!(read(marlin2), Some((0.02, 0.05)));
    assert_eq!(read(&marlin2.replace("marlin2", "klipper")), None);
    assert_eq!(read(&marlin2.replace("\"0.05\"", "\"0\"")), None);
}

#[test]
fn speeds_climb_from_the_first_layers_over_the_slowed_down_layers() {
    let settings = PrintSettings {
        slow_down_layers: 4,
        initial_layer_speed: 40.0,
        initial_layer_infill_speed: 80.0,
        outer_wall_speed: 120.0,
        sparse_infill_speed: 200.0,
        ..basic()
    };
    let text = printed(6, &settings);
    let layers: Vec<&str> = text.split(";LAYER_CHANGE").skip(1).collect();
    let feeds = |feature: &str| -> Vec<f64> {
        layers
            .iter()
            .map(|layer| feed_of(layer, feature).unwrap() / 60.0)
            .collect()
    };
    // A quarter of the way more on each layer, the walls from the first
    // layer's wall speed, the fill from its fill speed.
    assert_eq!(feeds("Outer wall"), [40.0, 60.0, 80.0, 100.0, 120.0, 120.0]);
    assert_eq!(
        feeds("Sparse infill")[1..],
        [110.0, 140.0, 170.0, 200.0, 200.0]
    );
    // Above a raft, the object's layers from the third on: its first takes
    // the first layer's speeds though it is not on the bed (GCode.cpp
    // `object_layer_over_raft`), and they climb from there.
    let raft = PrintSettings {
        over_raft: vec![[0.6, 0.8, 1.0, 1.2].into()],
        ..settings.clone()
    };
    let text = printed(6, &raft);
    let walls: Vec<f64> = text
        .split(";LAYER_CHANGE")
        .skip(1)
        .map(|layer| feed_of(layer, "Outer wall").unwrap() / 60.0)
        .collect();
    assert_eq!(walls[1..], [120.0, 40.0, 60.0, 80.0, 100.0]);
    // One layer or none: nothing slowed.
    let text = printed(
        3,
        &PrintSettings {
            slow_down_layers: 1,
            ..settings
        },
    );
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    assert_eq!(feed_of(second, "Outer wall"), Some(7200.0));
}

#[test]
fn short_support_lines_go_at_their_own_speed() {
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let support = [
        line((20.0, 0.0), (30.0, 0.0), Role::Support),
        line((20.0, 3.0), (25.0, 3.0), Role::Support),
        line((20.0, 6.0), (25.0, 6.0), Role::SupportInterface),
    ];
    let layers: Vec<Layer<'_>> = [0.2, 0.4]
        .into_iter()
        .map(|z| Layer {
            z,
            support: &support,
            ..one_layer(&part, &[0..1], &[])[0]
        })
        .collect();
    let settings = PrintSettings {
        support_speed: 150.0,
        support_interface_speed: 80.0,
        // 6.28 mm or shorter.
        small_support_perimeter_threshold: 1.0,
        small_support_perimeter_speed: FloatOrPercent::Percent(30.0),
        ..basic()
    };
    let feeds = |settings: &PrintSettings| -> Vec<f64> {
        let text = print(&layers, settings).0;
        let second = text.split(";LAYER_CHANGE").nth(2).unwrap().to_owned();
        let mut feed = 0.0;
        let mut out = Vec::new();
        let mut support = false;
        for line in second.lines() {
            if let Some(kind) = line.strip_prefix(";TYPE:") {
                support = kind.starts_with("Support");
            }
            if let Some(f) = word(line, 'F') {
                feed = f;
            }
            if support && line.starts_with("G1 X") && line.contains(" E") {
                out.push(feed / 60.0);
            }
        }
        out
    };
    let mut speeds = feeds(&settings);
    speeds.sort_by(f64::total_cmp);
    assert_eq!(speeds, [24.0, 45.0, 150.0]);
    // At nothing, half the line's own.
    let half = PrintSettings {
        small_support_perimeter_speed: FloatOrPercent::Value(0.0),
        ..settings.clone()
    };
    let mut speeds = feeds(&half);
    speeds.sort_by(f64::total_cmp);
    assert_eq!(speeds, [40.0, 75.0, 150.0]);
    // A threshold of 0: none.
    let off = PrintSettings {
        small_support_perimeter_threshold: 0.0,
        ..settings
    };
    let mut speeds = feeds(&off);
    speeds.sort_by(f64::total_cmp);
    assert_eq!(speeds, [80.0, 150.0, 150.0]);
}

#[test]
fn a_filament_changed_by_hand_is_a_comment_and_starts_without_the_change_gcode() {
    let manual = two_tools(Some("; change\nM400")).map(|tool| PrintSettings {
        manual_filament_change: true,
        ..tool
    });
    let (text, summary) = in_filaments(&[&[0, 1], &[1, 0]], &manual);
    assert_eq!(summary.tool_changes, 2);
    // The first tool is taken up without the change G-code, and no tool
    // command is written: only the comment for the person.
    let opening = from(&text, "M83 ; use relative", 3);
    assert_eq!(
        opening,
        [
            "M83 ; use relative distances for extrusion",
            "; MANUAL_TOOL_CHANGE T0",
            "; filament start"
        ]
    );
    assert_eq!(text.matches("; change\n").count(), 2);
    // The start G-code's own `T0` the only tool command.
    assert_eq!(
        text.lines().filter(|line| line.starts_with('T')).count(),
        1,
        "{text}"
    );
    // Each change after: the change G-code, the fan set back, the comment.
    assert!(
        text.contains("; MANUAL_TOOL_CHANGE T1\n") && text.contains("; MANUAL_TOOL_CHANGE T0\n")
    );
    let after = from(&text, "; custom gcode end", 4);
    assert!(after[1].starts_with("M106 S"), "{after:?}");
    assert_eq!(after[2], "; MANUAL_TOOL_CHANGE T1");
    // A template that names the change itself is left to.
    let named =
        two_tools(Some("; MANUAL_TOOL_CHANGE T[next_extruder]")).map(|tool| PrintSettings {
            manual_filament_change: true,
            ..tool
        });
    let (text, _) = in_filaments(&[&[0, 1], &[1, 0]], &named);
    assert_eq!(text.matches("; MANUAL_TOOL_CHANGE T1").count(), 1, "{text}");
}

/// A filament swapped over the tower on one nozzle, move by move
/// (WipeTower2.cpp `toolchange_Unload`, `toolchange_Load`).
#[test]
fn one_nozzle_rams_draws_up_and_pushes_down_over_the_tower() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let wide = Flow::new(0.6, 0.2, 0.4).unwrap();
    let mut ram = line((40.75, 40.85), (43.35, 40.85), Role::PrimeTower);
    ram.flow = wide;
    let ram = [ram];
    let unload = [
        SwapMove::Advance(true),
        SwapMove::Lay(at(43.35, 40.85), wide, 60.0),
        SwapMove::Push(-15.0, 100.0),
        SwapMove::Heat(false),
        SwapMove::Go(at(43.35, 41.45), None),
        SwapMove::Ride(at(40.75, 41.45), 5.0, 10.0),
        SwapMove::Ride(at(43.35, 41.45), -5.0, 10.0),
        SwapMove::Wait(2.0),
        SwapMove::Advance(false),
    ];
    let load = [
        SwapMove::Push(17.6, 3.0),
        SwapMove::Ride(at(40.75, 41.85), 61.6, 10.4),
        SwapMove::Go(at(43.35, 41.85), None),
    ];
    let strokes = [TowerStroke::Lay(at(60.0, 41.35), 29.7)];
    let written = |moved: bool, change: &dyn Fn(PrintSettings) -> PrintSettings| {
        let plan = [
            one_layer(&loops, &[0..1], &[])[0],
            Layer {
                filament: 1,
                ram: Some(Ram {
                    lines: &ram,
                    speed: 60.0,
                    moves: if moved { &unload } else { &[] },
                    park: at(43.35, 41.85),
                }),
                enter: &[],
                before: None,
                wipe: Some(TowerWipe {
                    cool: None,
                    start: at(43.35, 41.85),
                    load: if moved { &load } else { &[] },
                    strokes: &strokes,
                    flow: Flow::new(0.5, 0.2, 0.4).unwrap(),
                    wipe_path: &[],
                    sides: None,
                }),
                ..one_layer(&loops, &[0..1], &[])[0]
            },
        ];
        let mut heat = 200.0;
        let settings = two_tools(Some(CHANGE)).map(|tool| {
            heat += 10.0;
            change(PrintSettings {
                prime_tower: true,
                swap_current: true,
                ram_advance: Some(0.0),
                pressure_advance: Some(0.04),
                nozzle_temperature_initial_layer: heat,
                single_nozzle: true,
                ..tool
            })
        });
        let mut out = Vec::new();
        let summary = write_tools(&mut out, &plan, &settings).unwrap();
        (String::from_utf8(out).unwrap(), summary.filament_mm3)
    };
    let in_order = |text: &str, wanted: &[&str]| {
        let mut lines = text.lines();
        for one in wanted {
            assert!(
                lines.any(|line| line.starts_with(one)),
                "{one} is not there, or not in its place:\n{text}"
            );
        }
    };
    let (text, used) = written(true, &|settings| settings);
    in_order(
        &text,
        &[
            "M907 E750",
            "M900 K0.0000",
            "G1 X43.350 Y40.850 E",
            "G1 E-15.00000 F6000",
            "G4 S0",
            "M104 S220",
            "G1 X43.350 Y41.450",
            "G1 X40.750 Y41.450 E5.00000 F600",
            "G1 X43.350 Y41.450 E-5.00000",
            "G4 S2.000",
            "M900 K0.0400",
            "G1 X43.350 Y41.850 F2400",
            "G4 S0",
            "; Change Tool0 -> Tool1",
            "G4 S0",
            "G1 E17.60000 F180",
            "G1 X40.750 Y41.850 E61.60000 F624",
            "G1 X43.350 Y41.850",
            "M907 E550",
            "G1 X60.000 Y41.350 E",
        ],
    );
    // The speed set on the printer's screen is put aside for it, where the
    // printer can.
    assert!(!text.contains("M220"));
    let (kept, _) = written(true, &|settings| PrintSettings {
        speed_backup: true,
        ..settings
    });
    in_order(
        &kept,
        &[
            "M220 B",
            "M220 S100",
            "M907 E750",
            "; Change Tool0 -> Tool1",
            "G1 X60.000 Y41.350 E",
            "M220 R",
        ],
    );
    assert_eq!(kept.matches("M220").count(), 3);
    // What goes up and down the tube is not laid.
    assert!((used - written(false, &|settings| settings).1).abs() < 1e-6);
    // Klipper waits in milliseconds and has no motor current to set, and
    // RepRap's command for that is another.
    let (text, _) = written(true, &|settings| PrintSettings {
        klipper: true,
        ..settings
    });
    assert!(text.contains("\nG4 P2000\n") && !text.contains("M907"));
    let (text, _) = written(true, &|settings| PrintSettings {
        reprap: true,
        ..settings
    });
    in_order(&text, &["M906 E750", "M906 E550"]);
}

#[test]
fn the_last_filament_is_unloaded_over_the_tower_once_the_print_is_done() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let plan = one_layer(&loops, &[0..1], &[]);
    let mut ram = line((40.75, 40.85), (43.35, 40.85), Role::PrimeTower);
    ram.flow = Flow::new(1.0, 0.2, 0.4).unwrap();
    let dropped = FinalPurge {
        start: Point2::from_mm(40.25, 40.25),
        drop: Some(PurgeDrop {
            z: 0.4,
            lines: vec![ram],
            speed: 104.0,
            moves: Vec::new(),
            park: Point2::from_mm(43.35, 41.6),
        }),
        still: None,
    };
    let settings = PrintSettings {
        final_purge: Some(dropped.clone()),
        klipper: true,
        ..PrintSettings::default()
    };
    let mut out = Vec::new();
    write(&mut out, &plan, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let at = |wanted: &str| {
        lines
            .iter()
            .position(|line| line.starts_with(wanted))
            .unwrap()
    };
    // To the tower, down to the purge's layer, the ram, the wait clear of
    // it, the planner's queue run empty, and only then the end G-code.
    let (start, ram, park, sync) = (
        at("G1 X40.250 Y40.250"),
        at("G1 X43.350 Y40.850 E"),
        at("G1 X43.350 Y41.600"),
        at("M400"),
    );
    assert!(start < ram && ram < park && park < sync, "{text}");
    assert!(
        lines[start..ram]
            .iter()
            .any(|line| line.starts_with("G1 Z0.400"))
    );
    assert!(sync < at("M104 S0"));
    // Not dropped: unloaded over the tower's corner at the print's height.
    let stay = PrintSettings {
        final_purge: Some(FinalPurge {
            drop: None,
            ..dropped
        }),
        ..settings
    };
    let mut out = Vec::new();
    write(&mut out, &plan, &stay).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("G1 X43.350 Y40.850 E"));
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with("G1 X40.250 Y40.250"))
        .unwrap();
    assert!(lines[start..].contains(&"M400"));
    assert!(
        lines[start..]
            .iter()
            .all(|line| !line.starts_with("G1 Z0.400"))
    );
    // A printer of one nozzle draws the filament up there and parks it.
    let away = PrintSettings {
        final_purge: Some(FinalPurge {
            drop: None,
            still: Some(PutAway {
                from: Point2::from_mm(40.75, 40.85),
                moves: vec![
                    SwapMove::Push(-15.0, 100.0),
                    SwapMove::Ride(Point2::from_mm(43.35, 40.85), 5.0, 20.0),
                    SwapMove::Ride(Point2::from_mm(40.75, 40.85), -5.0, 20.0),
                ],
                park: Point2::from_mm(40.75, 41.6),
            }),
            ..stay.final_purge.clone().unwrap()
        }),
        ..stay
    };
    let mut out = Vec::new();
    write(&mut out, &plan, &away).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("G1 Z0.400"));
    let mut at = 0;
    for wanted in [
        ";TYPE:Prime tower",
        "G1 X40.750 Y40.850",
        "G1 E-15.00000 F6000",
        "G1 X43.350 Y40.850 E5.00000 F1200",
        "G1 X40.750 Y40.850 E-5.00000",
        "G1 X40.750 Y41.600 F2400",
        "M400",
        "M104 S0",
    ] {
        at += text[at..]
            .find(wanted)
            .unwrap_or_else(|| panic!("{wanted}: {text}"));
    }
}

/// Three filaments on a Bambu Lab printer of two nozzles (the H2D), 0 and
/// 2 on the first nozzle and 1 on the second, with a change G-code that
/// shows what it is told.
fn two_nozzles() -> [PrintSettings; 3] {
    let change = "; change [current_filament_id]>[next_filament_id] on {filament_map[next_filament_id]} \
                  L[flush_length] R[new_extruder_retracted_length] nozzles [current_nozzle_id]>[next_nozzle_id] \
                  ec {long_retraction_when_ec} [retraction_distance_when_ec] cut {long_retraction_when_cut} \
                  C{new_filament_temp - filament_cooling_before_tower[next_filament_id]}\n\
                  T[next_filament_id] H[next_hotend]";
    let mut variables = Variables::default();
    let texts =
        |values: &[&str]| -> Vec<Value> { values.iter().map(|v| Value::text(*v)).collect() };
    variables.set_list("filament_colour", texts(&["#FFFFFF", "#202020", "#C12E1F"]));
    variables.set_list("physical_extruder_map", texts(&["1", "0"]));
    variables.set_list("filament_cooling_before_tower", texts(&["10", "10", "10"]));
    variables.set_list("long_retractions_when_ec", texts(&["1", "nil", "0"]));
    variables.set_list("retraction_distances_when_ec", texts(&["8", "8", "8"]));
    variables.set_list("long_retractions_when_cut", texts(&["1", "1", "1"]));
    variables.set_list("retraction_distances_when_cut", texts(&["18", "0", "18"]));
    let plate = Plate {
        nozzles: Some(NozzleMap {
            hotends: false,
            extruders: vec![1, 2, 1],
            nozzles: vec![0, 1, 0],
            volumes: vec![0, 0, 0],
            rack: Vec::new(),
        }),
        ..Plate::default()
    };
    let filament = |temperature: f64| PrintSettings {
        bambu: true,
        machine_start_gcode: Some("M620 S0A\nT0 H-1\nM621 S0A".into()),
        change_filament_gcode: Some(change.into()),
        filament_end_gcode: Some("; filament end [filament_extruder_id]".into()),
        nozzle_temperature: temperature,
        nozzle_temperature_initial_layer: temperature,
        tools: 2,
        filaments: 3,
        single_nozzle: false,
        // 0 > 2 is 200 mm³ and 2 > 0 is 300.
        flush_volumes: vec![0.0, 100.0, 200.0, 150.0, 0.0, 250.0, 300.0, 350.0, 0.0],
        variables: variables.clone(),
        plate: plate.clone(),
        config: vec![
            ("filament_map".into(), "1,1,1".into()),
            ("filament_nozzle_map".into(), "0,0,0".into()),
        ],
        ..basic()
    };
    [filament(220.0), filament(230.0), filament(240.0)]
}

/// Which filaments share a retraction: those of one hotend where hotends
/// count as extruders, else of one extruder, and only where the change G-code
/// names the length. PVA in a hotend it shares is changed with the printer's
/// own lengths.
#[test]
fn filaments_share_a_retraction_by_their_path() {
    use crate::two_nozzles::Paths;
    let settings = two_nozzles();
    let map = NozzleMap {
        extruders: vec![1, 2, 1],
        nozzles: vec![0, 1, 3],
        ..NozzleMap::default()
    };
    let of = |paths: &Paths| [0, 1, 2].map(|filament| paths.of(filament));
    let paths = Paths::new(&settings, &map, &[0, 1, 2]).unwrap();
    assert_eq!(of(&paths), [0, 1, 0]);
    let older = settings.clone().map(|own| PrintSettings {
        change_filament_gcode: Some("T[next_filament_id]".into()),
        ..own
    });
    assert_eq!(Paths::new(&older, &map, &[0, 1, 2]), None);

    let rack = settings.map(|own| PrintSettings {
        single_nozzle: true,
        change_in_shared_hotend: Some([2.0, 0.0]),
        ..own
    });
    let map = NozzleMap {
        extruders: vec![1; 3],
        nozzles: vec![4, 1, 4],
        hotends: true,
        ..NozzleMap::default()
    };
    let paths = Paths::new(&rack, &map, &[0, 1, 2]).unwrap();
    assert_eq!(of(&paths), [4, 1, 4]);
    assert_eq!(paths.count(), 5);
    let change = |paths: &Paths| [0, 1, 2].map(|filament| paths.change(filament));
    assert_eq!(change(&paths), [Some([2.0, 0.0]), None, Some([2.0, 0.0])]);
    // The other one in the hotend is not printed with.
    let alone = Paths::new(&rack, &map, &[0, 1]).unwrap();
    assert_eq!(change(&alone), [None; 3]);

    let told = |kind: &str, own: &str| {
        let text = format!(
            r#"{{"printer_model": "Bambu Lab H3C", "nozzle_diameter": ["0.4"],
                "handle_hotend_as_extruder": "{own}", "filament_type": ["PLA", "{kind}"],
                "retract_length_toolchange": ["2"], "retract_restart_extra_toolchange": ["0.1"],
                "filament_retract_length_toolchange": ["nil", "10"],
                "filament_retract_restart_extra_toolchange": ["nil", "-2"]}}"#
        );
        let settings = edge_config::Settings::from_json(&text).unwrap();
        let own = PrintSettings::for_filament_from(&settings, 1, None).unwrap();
        assert_eq!(own.retract_length_toolchange, 10.0);
        own.change_in_shared_hotend
    };
    assert_eq!(told("PVA", "1"), Some([2.0, 0.1]));
    assert_eq!(told("PLA", "1"), None);
    assert_eq!(told("PVA", "0"), None);
}

/// A Bambu Lab printer of two nozzles: the filament the start G-code
/// loaded is taken up without the change G-code; a change onto the other
/// nozzle flushes what that nozzle still holds (nothing the first time),
/// one within a nozzle flushes from the filament before it; the change
/// G-code is told the outgoing filament's retractions, the nozzles and the
/// incoming nozzle's retraction, with no cooling before a tower there is
/// none of; each filament's end G-code comes at the end; and the file's
/// settings list the grouping's map (GCode.cpp `set_extruder`,
/// `cross_extruder_flush_volume`, `incoming_extruder_retracted_length`,
/// `_do_export`, `append_full_config`).
#[test]
fn two_nozzles_change_between_and_within_them() {
    let settings = two_nozzles();
    let (text, summary) = in_filaments(&[&[0, 1], &[1, 2], &[2, 0], &[0, 1]], &settings);
    assert_eq!(summary.tool_changes, 4);
    let changes: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("; change "))
        .collect();
    let area = PI * (1.75_f64 / 2.0).powi(2);
    let length = |volume: f64| (volume as f32 / area as f32) as f64;
    assert_eq!(changes.len(), 4, "{changes:?}");
    // Nothing before the first layer: the start G-code loaded filament 0.
    assert!(text.find("; change ").unwrap() > text.find("; CHANGE_LAYER").unwrap());
    assert_eq!(
        changes[0],
        "; change 0>1 on 2 L0 R0 nozzles 0>1 ec true 8 cut true C230"
    );
    assert!(
        changes[1].starts_with("; change 1>2 on 1 L"),
        "{}",
        changes[1]
    );
    assert!(
        changes[1].ends_with("nozzles 1>0 ec false 0 cut false C240"),
        "{}",
        changes[1]
    );
    let flush = |line: &str| -> f64 {
        line.split(" L")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    assert!(
        (flush(changes[1]) - length(200.0)).abs() < 1e-3,
        "{}",
        changes[1]
    );
    // Within the first nozzle, 2 > 0.
    assert!(
        changes[2].starts_with("; change 2>0 on 1 "),
        "{}",
        changes[2]
    );
    assert!(
        (flush(changes[2]) - length(300.0)).abs() < 1e-3,
        "{}",
        changes[2]
    );
    // Onto the second nozzle again, which still holds 1: nothing.
    assert!(
        changes[3].starts_with("; change 0>1 on 2 L0 "),
        "{}",
        changes[3]
    );
    // The incoming extruder's retraction is what was left when it was put
    // away: the second nozzle's, at its first use, nothing.
    let retracted = |line: &str| -> f64 {
        line.split(" R")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    assert_eq!(retracted(changes[0]), 0.0);
    assert!(retracted(changes[3]) >= 0.0);
    // The tool is named by the change G-code (`T1 H-1`), so not again.
    assert!(!text.lines().any(|l| l == "T1"));
    // Every filament's end G-code at the end, in turn.
    let end: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("; filament end"))
        .collect();
    assert_eq!(
        end[end.len() - 3..],
        ["; filament end 0", "; filament end 1", "; filament end 2"]
    );
    // The settings block lists the grouping's map, not the project's.
    assert!(text.contains("; filament_map = 1,2,1\n"), "{text}");
    assert!(text.contains("; filament_nozzle_map = 0,1,0\n"));
}

/// The H2C's rack: three filaments on the right extruder, 0 and 2 on one
/// of its nozzles and 1 on another. A change onto another nozzle of the
/// rack flushes what that nozzle still holds (nothing the first time, then
/// 0 into 2 where 2's nozzle last printed 0), one within a nozzle flushes
/// from the filament before it, and the change G-code is told the
/// outgoing filament's hotend-change retraction (GCode.cpp `append_tcr`,
/// `outgoing_filament_retract_length_nc`).
#[test]
fn a_rack_nozzle_change_flushes_what_the_nozzle_holds() {
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.plate.nozzles = Some(NozzleMap {
            hotends: false,
            extruders: vec![2, 2, 2],
            nozzles: vec![1, 2, 1],
            volumes: vec![0, 0, 0],
            rack: Vec::new(),
        });
        s.change_filament_gcode = Some(
            "; change [current_filament_id]>[next_filament_id] L[flush_length] \
             nozzles [current_nozzle_id]>[next_nozzle_id] O1 T[filament_retract_length_nc]\n\
             T[next_filament_id] H[next_hotend]"
                .into(),
        );
        s.variables.set_list(
            "filament_retract_length_nc",
            ["18", "5", "7"].iter().map(|v| Value::text(*v)).collect(),
        );
    }
    let (text, _) = in_filaments(&[&[0, 1], &[1, 2], &[2, 0], &[0, 1]], &settings);
    let changes: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("; change "))
        .collect();
    let area = PI * (1.75_f64 / 2.0).powi(2);
    let length = |volume: f64| (volume as f32 / area as f32) as f64;
    assert_eq!(changes.len(), 4, "{changes:?}");
    assert_eq!(changes[0], "; change 0>1 L0 nozzles 1>2 O1 T18");
    let flush = |line: &str| -> f64 {
        let after = line.split(" L").nth(1).unwrap();
        after.split(' ').next().unwrap().parse().unwrap()
    };
    // Back onto the first nozzle, which holds 0: 0 > 2 is 200 mm³.
    assert!(changes[1].starts_with("; change 1>2 L"), "{}", changes[1]);
    assert!(changes[1].ends_with(" nozzles 2>1 O1 T5"), "{}", changes[1]);
    assert!(
        (flush(changes[1]) - length(200.0)).abs() < 1e-3,
        "{}",
        changes[1]
    );
    // Within that nozzle, 2 > 0.
    assert!(changes[2].ends_with(" nozzles 1>1 O1 T7"), "{}", changes[2]);
    assert!(
        (flush(changes[2]) - length(300.0)).abs() < 1e-3,
        "{}",
        changes[2]
    );
    // Onto the second nozzle again, which still holds 1: nothing.
    assert_eq!(changes[3], "; change 0>1 L0 nozzles 1>2 O1 T18");
}

/// On Bambu's tower of a printer of two nozzles: a change onto the other
/// nozzle rams the outgoing filament on the tower first (retracted at the
/// model, to the ramming, pushed back, laid, then the change's own
/// retraction with a wipe), and every change flushes as Bambu Studio does,
/// what the incoming nozzle holds onto the other one, from the filament
/// before it within one (not the reference's "nothing onto the other
/// nozzle"); the change G-code keeps clear of the tower's wall and is told
/// whether the change is an interface (GCode.cpp `append_tcr`).
#[test]
fn two_nozzles_on_bambus_tower_ram_before_a_change_onto_the_other() {
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.bambu_tower = true;
        s.prime_tower = true;
        s.retraction_length = 0.4;
        s.retract_length_toolchange = 2.0;
        s.default_acceleration = 10000.0;
        s.wipe = true;
        s.wipe_distance = 1.0;
        s.initial_layer_acceleration = 500.0;
        s.tower_interface = TowerInterface {
            features: true,
            purge_volume: 20.0,
            print_temperature: 240.0,
            pre_extrusion_length: 0.0,
        };
        s.change_filament_gcode = Some(
            "; change [current_filament_id]>[next_filament_id] L[flush_length] avoid {wipe_avoid_perimeter} [wipe_avoid_pos_x] iface {is_prime_tower_interface} {filament_tower_interface_purge_volume}
             T[next_filament_id] H[next_hotend]"
                .into(),
        );
    }
    let gcode = "; CP TOOLCHANGE START\n; WIPE_TOWER_START\n[filament_end_gcode]\n\
                 [restore_layer_z_before_toolchange]\n[change_filament_gcode]\n\
                 [deretraction_from_wipe_tower_generator]\n[filament_start_gcode]\nG4 S0\n\
                 ; CP TOOLCHANGE WIPE\nG1 X9.000 Y2.000 E0.3000 F2000\n; CP TOOLCHANGE END\n";
    let ramming = TowerRamming {
        cools: None,
        gcode: "; LINE_WIDTH: 1.000000\n; NOZZLE_CHANGE_START OF0 NF1 ON0 NN1\n\
                G1 X40.000 Y1.000 E4.6555 F3000\n; NOZZLE_CHANGE_END OF0 NF1 ON0 NN1\n"
            .into(),
        start: at(101.0, 51.0),
        end: at(140.0, 51.0),
        wipe_path: vec![at(140.0, 51.0), at(100.0, 51.0)],
    };
    let visit = |nozzle_change: bool| TowerVisit {
        gcode: gcode.into(),
        origin: [100.0, 50.0],
        start: at(108.0, 52.0),
        change_start: at(108.0, 52.0),
        end: at(109.0, 52.0),
        tool_change: true,
        flush: None,
        chute: None,
        is_contact: true,
        wipe_avoid_x: 163.5,
        nozzle_change: nozzle_change.then(|| ramming.clone()),
        ..TowerVisit::default()
    };
    // 0 > 1 onto the second nozzle, 1 > 2 back onto the first, 2 > 0
    // within it, 0 > 1 onto the second again.
    let order = [0, 1, 2, 0, 1];
    let crosses = [false, true, true, false, true];
    let visits: Vec<[TowerVisit; 1]> = crosses.iter().map(|cross| [visit(*cross)]).collect();
    let part = [wall(0.0, 0.0, 10.0, 0)];
    let first = one_layer(&part, &[0..1], &[])[0];
    let layers: Vec<Layer<'_>> = order
        .iter()
        .zip(&visits)
        .enumerate()
        .map(|(index, (filament, visits))| Layer {
            z: 0.2 * (index + 1) as f64,
            filament: *filament,
            visits: if index == 0 { &[] } else { visits },
            ..first
        })
        .collect();
    let mut out = Vec::new();
    write_tools(&mut out, &layers, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    let changes: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("; change "))
        .collect();
    assert_eq!(changes.len(), 4, "{text}");
    let area = PI * (1.75_f64 / 2.0).powi(2);
    let flush = |line: &str| -> f64 {
        line.split(" L")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    // Onto the empty second nozzle nothing; back onto the first, which
    // holds 0, 0 > 2's 200 mm³; within it 2 > 0's 300; onto the second,
    // which holds 1 still, nothing.
    assert_eq!(flush(changes[0]), 0.0, "{}", changes[0]);
    assert!(
        (flush(changes[1]) - 200.0 / area).abs() < 1e-2,
        "{}",
        changes[1]
    );
    assert!(
        (flush(changes[2]) - 300.0 / area).abs() < 1e-2,
        "{}",
        changes[2]
    );
    assert_eq!(flush(changes[3]), 0.0, "{}", changes[3]);
    // Kept clear of the tower's wall, beside it; an interface change.
    assert!(
        changes[0].contains("avoid true 163.5 iface true 20"),
        "{}",
        changes[0]
    );
    // The ramming before each change onto the other nozzle only, moved to
    // the tower's place, then the change.
    assert_eq!(text.matches("; NOZZLE_CHANGE_START").count(), 3);
    let ram = text.find("G1 X140.000 Y51.000 E4.6555 F3000").expect(&text);
    let change = text[ram..].find("; change 0>1").unwrap() + ram;
    let between = &text[ram..change];
    // The change's own retraction, 2 mm in all, with a wipe back along the
    // ramming line, and no second one before the change G-code.
    let pulled: f64 = between
        .lines()
        .filter(|l| l.starts_with("G1") && l.contains(" E-"))
        .map(|l| {
            l.split(" E-")
                .nth(1)
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        })
        .sum();
    assert!((pulled - 2.0).abs() < 1e-4, "{between}");
    assert!(between.contains("; WIPE_START"), "{between}");
    // Before the ramming: retracted at the model, pushed back at its start,
    // at the acceleration of a layer above the first.
    let before = &text[..ram];
    let start = before.rfind("G1 X101.000 Y51.000").expect(before);
    assert!(before[start..].contains("G1 E0.40000"), "{before}");
    let accel = before.rfind("M204 S").expect(before);
    assert!(before[accel..].starts_with("M204 S10000\n"), "{before}");
}

/// The start G-code of a printer of two nozzles is given the map and, by
/// physical extruder, the first filament each prints (GCode.cpp
/// `_do_export`: `first_filaments`, `first_non_support_filaments`).
#[test]
fn two_nozzles_start_names_each_extruders_first_filament() {
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.machine_start_gcode = Some(
            "; map {filament_map[0]}{filament_map[1]}{filament_map[2]} first {first_filaments[0]},{first_filaments[1]} \
             model {first_non_support_filaments[0]},{first_non_support_filaments[1]}\nT0 H-1"
                .into(),
        );
        s.variables.set_list(
            "filament_is_support",
            vec![Value::text("1"), Value::text("0"), Value::text("0")],
        );
    }
    let (text, _) = in_filaments(&[&[0, 1], &[1, 2]], &settings);
    // Filament 0 (support) and 2 print from logical extruder 0, which is
    // physical extruder 1; filament 1 from logical 1, physical 0.
    assert!(text.contains("; map 121 first 1,0 model 1,2"), "{text}");
}

/// The start G-code reads the size of the nozzle the first filament prints
/// from, the right one of the two when the plate starts there.
#[test]
fn two_nozzles_start_on_the_first_filaments_own_nozzle() {
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.machine_start_gcode = Some(
            "; load H{nozzle_diameter_at_nozzle_id[initial_no_support_nozzle_id]} \
             H{nozzle_diameter_at_nozzle_id[initial_nozzle_id]}\nT0 H-1"
                .into(),
        );
        s.variables.set_list(
            "nozzle_diameter",
            vec![Value::text("0.4"), Value::text("0.6")],
        );
    }
    let (text, _) = in_filaments(&[&[0, 1]], &settings);
    assert!(text.contains("; load H0.4 H0.4"), "{text}");
    let (text, _) = in_filaments(&[&[1, 0]], &settings);
    assert!(text.contains("; load H0.6 H0.6"), "{text}");
}

/// Two nozzles: the timelapse picture is taken (`timelapse`) and the idle
/// nozzle's pre-cooling and pre-heating done, neither noted.
#[test]
fn two_nozzles_say_nothing_of_the_timelapse() {
    let settings = edge_config::Settings::from_json(
        r#"{"printer_model": "Bambu Lab H2D", "nozzle_diameter": ["0.4", "0.4"],
            "enable_pre_heating": "1", "time_lapse_gcode": "M971 S11"}"#,
    )
    .unwrap();
    let print = PrintSettings::for_filament(&settings, 0).unwrap();
    let said = print.unsupported.join("\n");
    assert!(!said.contains("enable_pre_heating"), "{said}");
    assert!(!said.contains("time_lapse_gcode"), "{said}");
    assert!(print.pre_heating.is_some());
    assert_eq!(print.time_lapse.unwrap().1, crate::Timelapse::TwoNozzles);
}

/// Two nozzles with their photo template, filaments 0 and 2 on the first
/// extruder and 1 on the second; with `farthest` a farthest-point timelapse.
fn photographed(farthest: bool) -> [PrintSettings; 3] {
    let mut settings = two_nozzles();
    let template = "; PHOTO e[most_used_physical_extruder_id] c[curr_physical_extruder_id] \
                    inline {timelapse_inline_photo} safe {has_timelapse_safe_pos} \
                    at [timelapse_pos_x],[timelapse_pos_y] far {farthest_point_timelapse_enabled}";
    for s in &mut settings {
        s.time_lapse = Some((template.into(), Timelapse::TwoNozzles));
        s.bed_outline = vec![[0.0, 0.0], [350.0, 0.0], [350.0, 320.0], [0.0, 320.0]];
        s.variables.set_list(
            "nozzle_diameter",
            vec![Value::text("0.4"), Value::text("0.4")],
        );
        s.variables.set("timelapse_type", Value::text("0"));
        s.variables.set(
            "farthest_point_timelapse",
            Value::text(if farthest { "1" } else { "0" }),
        );
        s.variables
            .set("extruder_clearance_max_radius", Value::text("96"));
        s.plate.labels = vec![ObjectLabel {
            name: "cube".into(),
            bounds: [0.0, 0.0, 0.0, 30.0, 10.0, 1.0],
            ..ObjectLabel::default()
        }];
    }
    settings
}

/// A printer of one nozzle, or of several toolheads, whose timelapse G-code
/// names the safe spot is told one (GCode.cpp `timelapse_gcode_config`,
/// every printer); one that does not name it is not asked about.
#[test]
fn a_timelapse_that_names_the_safe_spot_is_told_it_on_any_printer() {
    let printed = |template: &str, place: Timelapse| {
        let mut s = photographed(false)[0].clone();
        (s.plate.nozzles, s.tools) = (None, 1);
        s.time_lapse = Some((template.into(), place));
        let (text, _) = in_filaments(&[&[0], &[0]], &[s]);
        (text.lines())
            .filter(|line| line.starts_with("; SPOT"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let named = "; SPOT {timelapse_pos_x},{timelapse_pos_y} {has_timelapse_safe_pos} \
                 {clear_to_x0} {layer_z}";
    for place in [
        Timelapse::LayerStart { bambu: false },
        Timelapse::LayerStart { bambu: true },
        Timelapse::Traditional,
    ] {
        let spots = printed(named, place);
        assert_eq!(spots.len(), 2, "{place:?}");
        for spot in &spots {
            let words: Vec<&str> = spot.split(' ').collect();
            let (x, y) = words[2].split_once(',').unwrap();
            let (x, y): (f64, f64) = (x.parse().unwrap(), y.parse().unwrap());
            // Half the head's width and more from the object.
            assert!(x >= 30.0 + 47.0 || y >= 10.0 + 47.0, "{spot}");
            assert_eq!(words[3..5], ["true", "true"], "{spot}");
        }
    }
    assert!(!crate::timelapse::asks_for_a_spot("M971 S11 {layer_z}"));
    assert_eq!(printed("; SPOT", Timelapse::Traditional).len(), 2);
}

/// Two nozzles (GCode.cpp `process_layer`, `generate_timelapse_gcode`): the
/// nozzle printing on the most layers takes one photo a layer, here the
/// second (physical 0), the later of two used as much. Without a farthest
/// point and without a tower: before a change away from the photo nozzle,
/// else at the layer's end, parked at a safe spot clear of the object.
#[test]
fn two_nozzles_take_a_photo_a_layer() {
    let (text, _) = in_filaments(&[&[0, 1], &[0, 1]], &photographed(false));
    let photos: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.starts_with("; PHOTO"))
        .collect();
    assert_eq!(photos.len(), 2, "{text}");
    for (_, photo) in &photos {
        assert!(
            photo.starts_with("; PHOTO e0 c0 inline false safe true at "),
            "{photo}"
        );
        let at: Vec<f64> = photo
            .split(" at ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .split(',')
            .map(|n| n.parse().unwrap())
            .collect();
        assert!(at[0] >= 30.0 + 47.0 || at[1] >= 10.0 + 47.0, "{photo}");
    }
    let lines: Vec<&str> = text.lines().collect();
    // The first layer: filament 1 (the photo nozzle) is last, so at the
    // layer's end, before the next layer starts.
    let next_layer = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| **l == "; CHANGE_LAYER")
        .nth(1)
        .unwrap()
        .0;
    assert!(photos[0].0 < next_layer);
    assert!(
        !lines[photos[0].0..next_layer]
            .iter()
            .any(|l| l.starts_with("; change "))
    );
    // The second: before the change away from it, onto filament 0.
    let change = lines[photos[1].0..]
        .iter()
        .position(|l| l.starts_with("; change "))
        .unwrap();
    assert!(
        lines[photos[1].0 + change].starts_with("; change 1>0"),
        "{text}"
    );
    assert!(photos[1].0 > next_layer);
}

/// A photo whose template parks the head without saying where leaves the
/// nozzle to be timed from where it was, as the reference's cooling reads
/// it from the moves in the file (CoolingBuffer.cpp `m_current_pos`): the
/// way back in from the corner of the bed is no time a layer cools in.
#[test]
fn a_layer_after_a_photo_is_slowed_as_one_without() {
    // A closed wall is begun at the same place either way.
    let loops = [wall(200.0, 200.0, 10.0, 0)];
    let plan: Vec<Layer<'_>> = (1..=3)
        .map(|index| Layer {
            z: 0.2 * f64::from(index),
            ..one_layer(&loops, &[0..1], &[])[0]
        })
        .collect();
    let speeds = |template: &str| {
        let mut settings = photographed(false);
        for s in &mut settings {
            s.time_lapse = Some((template.into(), Timelapse::TwoNozzles));
            s.slow_down_for_layer_cooling = true;
            s.slow_down_layer_time = 4.0;
            s.slow_down_min_speed = 1.0;
        }
        let mut out = Vec::new();
        write_tools(&mut out, &plan, &settings).unwrap();
        let text = String::from_utf8(out).unwrap();
        (text.lines())
            .filter(|line| word(line, 'X').is_some() && word(line, 'E') > Some(0.0))
            .filter_map(|line| word(line, 'F'))
            .collect::<Vec<_>>()
    };
    let still = speeds("M971 S11");
    assert!(still.len() == 3 && still[1] < 1200.0, "{still:?}");
    assert_eq!(speeds("M9711 M0 E1 S11"), still);
}

/// With a farthest-point timelapse: the photo nozzle printing the point
/// farthest from the camera takes the photo there in passing, the head
/// left where it is; where the other nozzle prints it, the photo is
/// parked with that nozzle active, before the change away from it.
#[test]
fn two_nozzles_take_the_photo_at_the_farthest_point() {
    let (text, _) = in_filaments(&[&[1, 0], &[1, 0]], &photographed(true));
    let photos: Vec<&str> = text.lines().filter(|l| l.starts_with("; PHOTO")).collect();
    assert_eq!(photos.len(), 2, "{text}");
    for photo in &photos {
        assert_eq!(
            *photo,
            "; PHOTO e0 c0 inline true safe false at 0,0 far true"
        );
    }
    // In passing, right after the wall's line reaching the corner.
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| l.starts_with("; PHOTO")).unwrap();
    assert!(
        lines[at - 1].starts_with("G1 X10.000 Y10.000 E"),
        "{}",
        lines[at - 1]
    );
    // The wall in filament 0, the other nozzle: before the change onto 1.
    let (text, _) = in_filaments(&[&[0, 1], &[0, 1]], &photographed(true));
    let lines: Vec<&str> = text.lines().collect();
    let photos: Vec<usize> = (0..lines.len())
        .filter(|i| lines[*i].starts_with("; PHOTO"))
        .collect();
    assert_eq!(photos.len(), 2, "{text}");
    for at in photos {
        assert!(
            lines[at].starts_with("; PHOTO e0 c1 inline false safe true"),
            "{}",
            lines[at]
        );
        let change = lines[at..]
            .iter()
            .position(|l| l.starts_with("; change "))
            .unwrap();
        assert!(
            lines[at + change].starts_with("; change 0>1"),
            "{}",
            lines[at + change]
        );
    }
}

/// The heights of the moves across, once `text` has named one.
fn heights_across(text: &str) -> Vec<f64> {
    let mut z: Option<f64> = None;
    let mut across = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("G1 ")) {
        let code = line.split(';').next().unwrap();
        if let Some(height) = code.split(' ').find_map(|word| word.strip_prefix('Z')) {
            z = height.parse().ok();
        }
        if code.contains(" X") {
            across.extend(z);
        }
    }
    across
}

/// Three layers on Bambu's tower, each filled in filament 1 and then given
/// its wall, the layer's farthest point, in filament 0, on the other nozzle.
fn on_bambus_tower(settings: &mut [PrintSettings; 3]) -> String {
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    for s in settings.iter_mut() {
        s.bambu_tower = true;
        s.prime_tower = true;
        s.retraction_length = 0.4;
        s.machine_start_gcode = Some("M620 S1A\nT1 H-1\nM621 S1A".into());
        s.change_filament_gcode = Some(
            "; change [current_filament_id]>[next_filament_id]\nG1 Z{max_layer_z + 3.0} F1200\n\
             T[next_filament_id] H[next_hotend]"
                .into(),
        );
    }
    let gcode = "; CP TOOLCHANGE START\n; WIPE_TOWER_START\n[filament_end_gcode]\n\
                 [restore_layer_z_before_toolchange]\n[change_filament_gcode]\n\
                 [deretraction_from_wipe_tower_generator]\n[filament_start_gcode]\nG4 S0\n\
                 ; CP TOOLCHANGE WIPE\nG1 X9.000 Y2.000 E0.3000 F2000\n; CP TOOLCHANGE END\n";
    let visits = [TowerVisit {
        gcode: gcode.into(),
        origin: [100.0, 50.0],
        start: at(108.0, 52.0),
        change_start: at(108.0, 52.0),
        end: at(109.0, 52.0),
        tool_change: true,
        wipe_avoid_x: 163.5,
        ..TowerVisit::default()
    }];
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let fill = [line((20.0, 0.0), (30.0, 0.0), Role::SolidInfill)];
    let bare = one_layer(&[], &[], &[])[0];
    let plan: Vec<Layer<'_>> = (0..3)
        .flat_map(|index| {
            let z = 0.2 * (index + 1) as f64;
            [
                Layer {
                    z,
                    filament: 1,
                    paths: &fill,
                    visits: if index == 0 { &[] } else { &visits },
                    ..bare
                },
                Layer {
                    z,
                    filament: 0,
                    loops: &loops,
                    islands: &[0..1],
                    visits: &visits,
                    ..bare
                },
            ]
        })
        .collect();
    let mut out = Vec::new();
    write_tools(&mut out, &plan, settings).unwrap();
    String::from_utf8(out).unwrap()
}

/// The line behind a change on Bambu's tower is the acceleration of the
/// travel to where the purge starts, or that travel where the printer is told
/// no acceleration: it was lost, taken for the end of the fans' mark.
#[test]
fn nothing_is_lost_behind_a_change_on_bambus_tower() {
    for acceleration in [0.0, 10000.0] {
        let mut settings = two_nozzles();
        for s in &mut settings {
            s.default_acceleration = acceleration;
            s.travel_acceleration = 9000.0;
            s.first_layer_travel_acceleration = 9000.0;
        }
        let text = on_bambus_tower(&mut settings);
        assert_eq!(text.matches("; change ").count(), 5, "{text}");
        for change in text.split("; change ").skip(1) {
            let to_tower = change.split("; CP TOOLCHANGE WIPE").next().unwrap();
            assert!(to_tower.contains("G1 X108.000 Y52.000"), "{to_tower}");
            let told = to_tower.contains("M204 S9000\nG1 X108.000");
            assert_eq!(told, acceleration > 0.0, "{to_tower}");
        }
    }
}

/// The photo inside a change, on Bambu's tower, taken just after the change
/// away from the photo nozzle (GCode.cpp `append_tcr`, `case_b_timelapse`):
/// the head goes to the tower at the height the change's template left it
/// at, 3 mm over the layer, and down only there. It was put down on the
/// layer after the photo and crossed the plate there at travel speed.
#[test]
fn a_photo_inside_a_change_leaves_the_head_up() {
    let mut settings = photographed(true);
    for s in &mut settings {
        s.time_lapse = s.time_lapse.take().map(|(photo, place)| {
            let photo = format!("{photo}\nM9711 M0\nG1 Z{{max_layer_z + 3.0}} F1200");
            (photo, place)
        });
    }
    let text = on_bambus_tower(&mut settings);
    let mut photos = 0;
    for (index, change) in text.split("; change ").skip(1).enumerate() {
        let to_tower = change.split("; CP TOOLCHANGE WIPE").next().unwrap();
        photos += usize::from(change.starts_with("1>0") && to_tower.contains("; PHOTO"));
        // Two changes a layer but for the first, which starts on 1.
        let layer = 0.2 * (index.div_ceil(2) + 1) as f64;
        let across = heights_across(to_tower);
        assert!(!across.is_empty(), "{change}");
        for z in across {
            assert!(z >= layer + 3.0 - 1e-6, "at {z} over {layer}:\n{to_tower}");
        }
        // The tower's own lines are laid on its layer.
        let last = (to_tower.lines().rev()).find(|line| line.contains(" Z"));
        let down = format!("G1 Z{layer:.3}");
        assert!(last.unwrap().starts_with(&down), "{to_tower}");
    }
    assert_eq!(photos, 3, "{text}");
}

/// A tool changed by a plain command leaves the head on the layer, and so
/// does a template that comes back down: the lift the retraction before it
/// asked for is made before the head goes anywhere (GCodeWriter.cpp
/// `travel_to_xyz`, `m_to_lift`). One left higher goes across as it is.
#[test]
fn the_travel_after_a_change_is_lifted() {
    let changed_to = |tool: usize, template: Option<&str>, z_hop: f64| {
        let settings = [215.0, 215.0].map(|temperature| PrintSettings {
            machine_start_gcode: Some("G28".into()),
            change_filament_gcode: template.map(Into::into),
            nozzle_temperature: temperature,
            nozzle_temperature_initial_layer: temperature,
            single_nozzle: false,
            tools: 2,
            filaments: 2,
            retraction_length: 0.8,
            retract_length_toolchange: 2.0,
            z_hop,
            lift: Lift::Normal,
            retract_when_changing_layer: true,
            ..basic()
        });
        let (text, _) = in_filaments(&[&[0, 1], &[0, 1]], &settings);
        // From the last change to the tool to the line after it.
        let at = text.rfind(&format!("\nT{tool}")).expect(&text);
        let line = at + text[at..].find(" E0").expect(&text);
        text[at..line].to_owned()
    };
    let changed = |template: Option<&str>, z_hop: f64| changed_to(1, template, z_hop);
    // On the second layer, at 0.4 mm. The layer starts with the change to
    // the first tool, the filament pulled back for the new layer already.
    let text = changed_to(0, None, 0.6);
    assert_eq!(heights_across(&text)[0], 1.0, "{text}");
    for template in [
        None,
        Some("G1 Z{layer_z + 5}\nT[next_extruder]\nG1 Z[layer_z]"),
    ] {
        let text = changed(template, 0.6);
        assert_eq!(heights_across(&text)[0], 1.0, "{text}");
        // With no lift asked for, across as it is.
        let text = changed(template, 0.0);
        assert!(!text.contains("G1 Z1.000"), "{text}");
    }
    let text = changed(Some("T[next_extruder]\nG1 Z{layer_z + 5} F600"), 0.6);
    assert_eq!(heights_across(&text)[0], 5.4, "{text}");
    assert!(!text.contains("G1 Z1.000"), "{text}");
}

/// What a template says of the height it leaves the head at: nothing where
/// it names none and none was known before.
#[test]
fn a_templates_height_is_known_or_not() {
    assert_eq!(height_after("T1\nG1 X5 F600", None), None);
    assert_eq!(height_after("T1\nG91\nG1 Z3\nG90", None), None);
    assert_eq!(height_after("T1", Some(0.4)), Some(0.4));
    assert_eq!(height_after("G91\nG1 Z3\nG90", Some(0.4)), Some(3.4));
    assert_eq!(height_after("G1 Z5\nT1\nG1 Z2 F600", None), Some(2.0));
}

/// The bed is heated for the hottest filament of the first layer, whichever
/// is printed first there (GCode.cpp `get_bed_temperature_max`, and
/// `bed_temperature_initial_layer_single` for the start G-code): PETG laid
/// after PLA on a bed at PLA's 65 °C comes off it.
#[test]
fn the_bed_is_heated_for_the_hottest_filament_on_it() {
    let filament = |bed: f64, nozzle: f64| {
        let mut own = PrintSettings {
            machine_start_gcode: Some("M190 S[bed_temperature_initial_layer_single]".into()),
            nozzle_temperature_initial_layer: nozzle,
            nozzle_temperature: nozzle,
            bed_temperature_initial_layer: Some(bed),
            bed_temperature: Some(bed + 5.0),
            config: vec![("filament_type".into(), "PLA;PETG".into())],
            ..basic()
        };
        let single = Value::Int(bed as i64);
        (own.variables).set("bed_temperature_initial_layer_single", single);
        own
    };
    let settings = [filament(65.0, 215.0), filament(80.0, 245.0)];
    let beds = |text: &str| -> Vec<String> {
        (text.lines())
            .filter(|line| {
                line.starts_with("M190")
                    || line.starts_with("M140 S") && *line != "M140 S0"
                    || line.starts_with("; first_layer_")
            })
            .map(|line| line.split(" ;").next().unwrap().to_owned())
            .collect()
    };
    let footer = |bed: i64, nozzle: i64| {
        [
            format!("; first_layer_bed_temperature = {bed}"),
            format!("; first_layer_temperature = {nozzle}"),
            "; first_layer_height = 0.200".to_owned(),
        ]
    };
    // PLA first, PETG after it on the same layer. The end of the file says
    // so too, with the nozzle of the filament the print starts with.
    let (text, _) = in_filaments(&[&[0, 1], &[0, 1]], &settings);
    let found = beds(&text);
    assert_eq!(found[..2], ["M190 S80", "M140 S85"], "{text}");
    assert_eq!(found[2..5], footer(80, 215), "{text}");
    // PETG from the second layer up only does not touch the bed.
    let (text, _) = in_filaments(&[&[0], &[0, 1]], &settings);
    let found = beds(&text);
    assert_eq!(found[..2], ["M190 S65", "M140 S70"], "{text}");
    assert_eq!(found[2..5], footer(65, 215), "{text}");
    // Object by object, a later copy's first layer does.
    let mut in_turn = settings.clone();
    for s in &mut in_turn {
        s.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
        s.plate.by_object = (0..2)
            .map(|copy| ObjectRun {
                copy,
                entries: 2 * copy..2 * copy + 2,
                tower: None,
                nozzles: Vec::new(),
            })
            .collect();
    }
    let walls = [wall(0.0, 0.0, 10.0, 0), wall(30.0, 0.0, 10.0, 0)];
    let layers: Vec<Layer<'_>> = (0..2)
        .flat_map(|copy| (1..=2).map(move |n| (copy, n)))
        .map(|(copy, n)| Layer {
            z: 0.2 * n as f64,
            filament: copy,
            loops: &walls[copy..copy + 1],
            islands: std::slice::from_ref(&(0..1)),
            ..one_layer(&[], &[], &[])[0]
        })
        .collect();
    let mut out = Vec::new();
    write_tools(&mut out, &layers, &in_turn).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(beds(&text)[..2], ["M190 S80", "M140 S85"], "{text}");
}

/// The chamber is heated, and cooled, for the filaments that are printed
/// (GCode.cpp `_do_export`, over the writer's extruders): ABS that is only
/// loaded does not heat it round a PLA print, and PLA that is only loaded
/// does not have it cooled round an ABS one.
#[test]
fn the_chamber_goes_by_the_filaments_printed() {
    let read = |index: usize| {
        let json = r#"{"filament_type": ["PLA", "ABS", "PETG"], "filament_diameter": ["1.75", "1.75", "1.75"],
            "machine_start_gcode": "; chamber [overall_chamber_temperature] mode [chamber_cooling_mode] flow [outer_wall_volumetric_speed]",
            "chamber_temperature": ["0", "60", "40"], "temperature_vitrification": ["45", "100", "70"],
            "outer_wall_speed": "200", "layer_height": "0.2", "outer_wall_line_width": "0.42",
            "nozzle_diameter": ["0.4"], "filament_max_volumetric_speed": ["12", "9", "10"]}"#;
        PrintSettings::for_filament(&edge_config::Settings::from_json(json).unwrap(), index)
            .unwrap()
    };
    let settings = [read(0), read(1), read(2)];
    let told = |layers: &[&[usize]]| {
        let (text, _) = in_filaments(layers, &settings);
        let at = text.find("; chamber ").expect(&text);
        text[at..].lines().next().unwrap().to_owned()
    };
    assert_eq!(told(&[&[0], &[0]]), "; chamber 0 mode 2 flow 12");
    assert_eq!(told(&[&[1], &[1]]), "; chamber 60 mode 0 flow 9");
    assert_eq!(told(&[&[2], &[2, 0]]), "; chamber 40 mode 2 flow 10");
    assert_eq!(told(&[&[2], &[2, 1]]), "; chamber 60 mode 1 flow 10");
}

/// Without the grouping's answer a printer of two nozzles is refused.
#[test]
fn two_nozzles_without_a_grouping_are_refused() {
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.plate.nozzles = None;
    }
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let plan = one_layer(&loops, &[0..1], &[]);
    let error = write_tools(&mut Vec::new(), &plan, &settings).unwrap_err();
    assert!(
        error.to_string().contains("which nozzle each filament"),
        "{error}"
    );
}

#[test]
fn a_part_is_slowed_as_it_grows() {
    let slowed = PrintSettings {
        travel_speed: 200.0,
        inner_wall_speed: 100.0,
        outer_wall_speed: 100.0,
        sparse_infill_speed: 100.0,
        default_acceleration: 5000.0,
        travel_acceleration: 6000.0,
        height_slowdown: Some(crate::HeightSlowdown {
            start: 0.3,
            end: 0.5,
            speeds: [90.0, 50.0],
            accelerations: [4000.0, 1000.0],
        }),
        slow_down_for_layer_cooling: false,
        ..basic()
    };
    let text = printed(3, &slowed);
    // On the layer at 0.4 halfway: 70 mm/s and 2500 mm/s², the way
    // there as well, but not down onto it, as in the reference.
    let second = text.split(";LAYER_CHANGE").nth(2).unwrap();
    let third = text.split(";LAYER_CHANGE").nth(3).unwrap();
    let most = |layer: &str| {
        (layer.lines())
            .filter(|line| line.contains(" X"))
            .filter_map(|line| line.split_once(" F")?.1.parse::<f64>().ok())
            .fold(0.0, f64::max)
    };
    assert_eq!((most(second), most(third)), (4200.0, 3000.0), "{text}");
    assert!(
        second.contains("2500") && !second.contains("6000"),
        "{second}"
    );
    assert!(third.contains("1000") && !third.contains("5000"), "{third}");
}

#[test]
fn a_restart_pushes_back_its_extra_after_a_travel_and_after_a_change() {
    // Extruder.cpp `unretract`: 0.8 mm pulled back and 0.05 more pushed;
    // after a change of filament 10 mm and 0.2 less.
    let settings = two_tools(None).map(|tool| PrintSettings {
        retract_restart_extra: 0.05,
        retract_restart_extra_toolchange: -0.2,
        ..tool
    });
    let plain = two_tools(None);
    let (text, summary) = in_filaments(&[&[0, 1], &[1, 0], &[0, 1]], &settings);
    let (_, without) = in_filaments(&[&[0, 1], &[1, 0], &[0, 1]], &plain);
    let pushed: Vec<f64> = (text.lines())
        .filter(|line| line.starts_with("G1 E") && !line.starts_with("G1 E-"))
        .filter_map(|line| word(line, 'E'))
        .collect();
    let usual = settings[0].retraction_length + 0.05;
    let changed = settings[0].retract_length_toolchange - 0.2;
    let count = |wanted: f64| {
        (pushed.iter())
            .filter(|length| (*length - wanted).abs() < 1e-9)
            .count()
    };
    assert!(count(usual) > 0 && count(changed) == 2, "{pushed:?}");
    assert_eq!(count(usual) + count(changed), pushed.len(), "{pushed:?}");
    // What it adds is counted.
    let more = count(usual) as f64 * 0.05 - count(changed) as f64 * 0.2;
    assert!((summary.filament_mm - without.filament_mm - more).abs() < 1e-9);
}

#[test]
fn a_start_gcode_that_sets_no_temperature_has_it_set_around_it() {
    let mut settings = two_tools(None).map(|tool| PrintSettings {
        machine_start_gcode: Some("G28 ; M104 later".into()),
        klipper: false,
        bed_temperature_initial_layer: Some(60.0),
        ..tool
    });
    settings[0].nozzle_temperature_initial_layer = 215.0;
    settings[1].nozzle_temperature_initial_layer = 245.0;
    let head = |settings: &[PrintSettings]| -> Vec<String> {
        let filaments: &[usize] = if settings.len() > 1 { &[1, 0] } else { &[0] };
        let (text, _) = in_filaments(&[filaments], settings);
        (text.lines())
            .take_while(|line| *line != "G90")
            .filter(|line| line.starts_with(['M', 'G', ';']))
            .filter(|line| {
                line.starts_with("M1") && !line.starts_with("M106") || line.starts_with("G28")
            })
            .map(str::to_owned)
            .collect()
    };
    // The one that prints first last, and waited for ahead of the start
    // G-code, which may lay a line; the other kept at what it waits at.
    let set = [
        "M190 S60 ; set bed temperature and wait for it to be reached",
        "M104 S65 T0 ; set nozzle temperature",
        "M104 S245 T1 ; set nozzle temperature",
    ];
    let wait = "M109 S245 T1 ; set nozzle temperature and wait for it to be reached";
    let start = "G28 ; M104 later";
    assert_eq!(head(&settings)[..], [&set[..], &[wait, start]].concat());
    // On a Bambu Lab printer after it.
    let bambu = PrintSettings {
        bambu: true,
        tools: 1,
        ..settings[1].clone()
    };
    assert_eq!(
        head(&[bambu]),
        [
            set[0],
            "M104 S245 ; set nozzle temperature",
            start,
            "M109 S245 ; set nozzle temperature and wait for it to be reached",
        ]
    );
    // Not where it may heat the nozzle unseen.
    for unseen in ["START_PRINT", "m116", "G65 P1", "M98 P\"start.g\"", "M815"] {
        let macros = (settings.clone()).map(|tool| PrintSettings {
            machine_start_gcode: Some(format!("G28\n{unseen}")),
            ..tool
        });
        let head = head(&macros);
        assert!(head.contains(&set[2].to_owned()), "{unseen}: {head:?}");
        assert!(!head.contains(&wait.to_owned()), "{unseen}: {head:?}");
    }
    for seen in [
        "; START_PRINT",
        "(note)",
        "@pause",
        "T0",
        "M117 hot",
        "",
        "G1 X1",
    ] {
        assert!(!crate::may_wait_for_nozzle(seen), "{seen}");
    }
    // What it sets is left to it, and Klipper's macro sets it all.
    for tool in &mut settings {
        tool.machine_start_gcode = Some("M140 S60\nG28\nm109 S200".into());
    }
    assert_eq!(head(&settings), ["M140 S60", "G28"]);
    for tool in &mut settings {
        tool.machine_start_gcode = Some("G28".into());
        tool.klipper = true;
    }
    assert_eq!(head(&settings), ["G28"]);
}

#[test]
fn the_head_is_lifted_over_a_taller_copy_before_the_end_gcode() {
    // The first copy is five layers of 0.2 mm, the last one two.
    let walls = [wall(30.0, 0.0, 10.0, 0), wall(0.0, 0.0, 10.0, 0)];
    let printed = |counts: [usize; 2], height: f64| {
        let layers: Vec<Layer<'_>> = (0..2)
            .flat_map(|at| (1..=counts[at]).map(move |n| (n, at)))
            .map(|(n, at)| Layer {
                z: 0.2 * n as f64,
                loops: &walls[at..at + 1],
                islands: std::slice::from_ref(&(0..1)),
                ..one_layer(&[], &[], &[])[0]
            })
            .collect();
        let mut settings = basic();
        settings.printable_height = height;
        settings.machine_end_gcode = Some("; the end".into());
        settings.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
        settings.plate.by_object = vec![
            ObjectRun {
                copy: 1,
                entries: 0..counts[0],
                tower: None,
                nozzles: Vec::new(),
            },
            ObjectRun {
                copy: 0,
                entries: counts[0]..counts[0] + counts[1],
                tower: None,
                nozzles: Vec::new(),
            },
        ];
        let (text, _) = print(&layers, &settings);
        let last = &text[..text.find("; the end\n").unwrap()];
        (last.lines().rev())
            .take_while(|line| !line.contains(" E0"))
            .filter_map(|line| line.strip_prefix("G1 Z").map(str::to_owned))
            .collect::<Vec<_>>()
    };
    // 3 mm over the tallest, or as far as the printer reaches; nothing
    // where the last copy is the tallest.
    assert_eq!(printed([5, 2], 0.0), ["4.000 F7200"]);
    assert_eq!(printed([5, 2], 3.5), ["3.500 F7200"]);
    assert!(printed([2, 5], 0.0).is_empty());
}

#[test]
fn an_outer_wall_is_not_slowed_into_the_speeds_the_printer_rings_at() {
    // Orca #17534. A 10 mm wall at 200 mm/s and one inside it, kept out of
    // 70 to 120 mm/s.
    let loops = [wall(0.0, 0.0, 10.0, 0), wall(0.5, 0.5, 9.0, 1)];
    let islands = [0..2];
    let speeds = |layer_time: f64, band: Option<(f64, f64)>| -> [f64; 2] {
        let settings = PrintSettings {
            outer_wall_speed: 200.0,
            inner_wall_speed: 200.0,
            small_perimeter_threshold: 0.0,
            filament_max_volumetric_speed: 0.0,
            slow_down_for_layer_cooling: true,
            slow_down_layer_time: layer_time,
            slow_down_min_speed: 10.0,
            resonance_avoidance: band,
            ..basic()
        };
        let layer = one_layer(&loops, &islands, &[])[0];
        let layers = [layer, Layer { z: 0.4, ..layer }];
        let (text, _) = print(&layers, &settings);
        let second = text.split(";LAYER_CHANGE").last().unwrap().to_owned();
        let (mut wall, mut feed, mut found) = (0, 0.0, [0.0; 2]);
        for line in second.lines() {
            match line {
                ";TYPE:Outer wall" => wall = 0,
                ";TYPE:Inner wall" => wall = 1,
                _ => {}
            }
            feed = word(line, 'F').unwrap_or(feed);
            if line.starts_with("G1 X") && word(line, 'E').is_some_and(|e| e > 0.0) {
                found[wall] = f64::max(found[wall], feed / 60.0);
            }
        }
        found
    };
    let band = Some((70.0, 120.0));
    // Some 0.8 s asked for has both at about 100 mm/s: the outer wall is
    // held at 120 instead, and the inner one goes the slower for it.
    let [outer, inner] = speeds(0.8, None);
    assert!(
        (outer - inner).abs() < 0.1 && outer > 75.0 && outer < 118.0,
        "{outer} {inner}"
    );
    let [held, slower] = speeds(0.8, band);
    assert!(
        (held - 120.0).abs() < 0.1 && slower < inner - 5.0,
        "{held} {slower}"
    );
    // Slowed clear of it, both keep the one speed.
    let [outer, inner] = speeds(3.0, band);
    assert!(
        (outer - inner).abs() < 0.1 && outer < 70.0,
        "{outer} {inner}"
    );
}

/// GCode.cpp `needs_retraction`: a move to a line of a support's body goes
/// unretracted inside one support island, whatever lies between; one to a
/// line of a dense layer, and one from island to island, retract.
#[test]
fn moves_within_one_island_of_support_are_not_retracted() {
    let island = |x: f64| ExPolygon {
        contour: wall(x, 0.0, 10.0, 0).polygon,
        holes: Vec::new(),
    };
    let islands = [island(0.0), island(20.0)];
    let retracted = |role: Role, to: f64, islands: &[ExPolygon]| {
        let lines = [
            line((1.0, 1.0), (1.0, 9.0), Role::Support),
            line((to, 9.0), (to, 1.0), role),
        ];
        let layer = [Layer {
            support: &lines,
            support_islands: islands,
            ..one_layer(&[], &[], &[])[0]
        }];
        // Off the last line the filament is pulled back in any case.
        print(&layer, &basic()).1.retractions - 1
    };
    assert_eq!(retracted(Role::Support, 9.0, &[]), 1);
    assert_eq!(retracted(Role::Support, 9.0, &islands), 0);
    assert_eq!(retracted(Role::SupportInterface, 9.0, &islands), 1);
    assert_eq!(retracted(Role::Support, 21.0, &islands), 1);
}

#[test]
fn a_layers_number_is_the_same_before_its_change_as_after() {
    // `_ON_LAYER_CHANGE LAYER={layer_num + 1}` starts from 1.
    let settings = profile(&[
        ("before", "B{layer_num + 1}"),
        ("after", "A{layer_num + 1}"),
    ]);
    let text = printed(3, &settings);
    let told: Vec<&str> = (text.lines())
        .filter(|line| matches!(line.as_bytes(), [b'A' | b'B', b'0'..=b'9']))
        .collect();
    assert_eq!(told, ["B1", "A1", "B2", "A2", "B3", "A3"]);
}

#[test]
fn a_template_is_told_where_the_nozzle_is_and_heard_on_it() {
    let settings = profile(&[
        (
            "start",
            "; at {position[0]} {position[1]} {position[2]}, lift {zhop}",
        ),
        ("filament_start", "; filament {filament_extruder_id}"),
        ("end", "G1 Z{position[2] + 3}"),
    ]);
    let text = printed(3, &settings);
    assert!(text.contains("\n; at 0 0 0, lift 0\n"));
    assert!(text.contains("\n; filament 0\n"));
    let height = text
        .lines()
        .take_while(|line| *line != "; filament end gcode")
        .filter(|line| line.starts_with("G1 ") && !line.contains("Z3.6"))
        .filter_map(|line| {
            line.split(" Z")
                .nth(1)?
                .split(' ')
                .next()?
                .parse::<f64>()
                .ok()
        })
        .last()
        .unwrap();
    assert!(
        text.contains(&format!("\nG1 Z{}\n", height + 3.0)),
        "{height}"
    );
    // One that resizes it is refused.
    let wrong = profile(&[("start", "{position = (1, 2)}")]);
    let mut out = Vec::new();
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    assert!(write(&mut out, &one_layer(&loops, &[0..1], &[]), &wrong).is_err());
}

#[test]
fn a_retraction_a_template_says_it_left_is_made_up_for() {
    // Prusa's `filament_multitool_ramming` profiles: the start G-code
    // leaves the filament pulled back and says by how much.
    let start = |text: &str| printed(1, &profile(&[("start", text)]));
    let told = start("G1 E-2.5 F2400\n{e_retracted[0] = 2.5}");
    let first = |text: &str| -> String {
        (text.lines())
            .skip_while(|line| !line.starts_with(";LAYER_CHANGE"))
            .find(|line| line.starts_with("G1 E"))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(first(&told).starts_with("G1 E2.5"), "{}", first(&told));
    assert!(!first(&start("G1 E-2.5 F2400")).starts_with("G1 E2.5"));
}

#[test]
fn a_template_is_told_the_plastic_laid_so_far() {
    let mut settings = profile(&[
        ("start", "; start {extruded_weight_total}"),
        ("end", "; end {extruded_volume[0]} {extruded_weight[0]}"),
    ]);
    settings.filament_density = Some(1.25);
    let (text, summary) = printed_with_summary(3, &settings);
    assert!(text.contains("\n; start 0\n"));
    let end = text
        .lines()
        .find_map(|line| line.strip_prefix("; end "))
        .unwrap();
    let told: Vec<f64> = end.split(' ').map(|n| n.parse().unwrap()).collect();
    let volume = summary.filament_mm * PI * (settings.filament_diameter / 2.0).powi(2);
    assert!((told[0] - volume).abs() < 0.01, "{told:?} {volume}");
    assert!(
        (told[1] - volume * 1.25e-3).abs() < 1e-4,
        "{told:?} {volume}"
    );
}

#[test]
fn tools_kept_hot_all_take_the_second_layers_temperature() {
    // With nothing to keep an idle tool from oozing it is not cooled, so it
    // changes with the one in use (an INDX's `M104 S215 T0` beside T1's).
    let changes = |delta: Option<f64>| {
        let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
            standby_temperature_delta: delta,
            ..tool
        });
        let text = in_filaments(&[&[0, 1], &[1], &[1]], &settings).0;
        text.lines()
            .filter(|line| *line == "M104 S210 T0" || *line == "M104 S240 T1")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(changes(None), ["M104 S210 T0", "M104 S240 T1"]);
    assert_eq!(changes(Some(-150.0)), ["M104 S240 T1"]);
}

/// A list named without an index is the tool's in use when the template is
/// run, not the first one's (PlaceholderParser.cpp `current_extruder_id`).
#[test]
fn a_layers_own_gcode_reads_the_entry_of_the_tool_in_use() {
    let mut settings = two_tools(Some(CHANGE));
    for tool in &mut settings {
        tool.variables
            .set_list("nozzle_temperature", vec![Value::Int(210), Value::Int(240)]);
        tool.before_layer_change_gcode = Some(";BEFORE {nozzle_temperature}".into());
        tool.layer_change_gcode = Some(";AFTER [nozzle_temperature]".into());
    }
    let text = in_filaments(&[&[0, 1], &[1], &[1, 0], &[0]], &settings).0;
    let said = |start: &str| -> Vec<String> {
        (text.lines())
            .filter_map(|line| line.strip_prefix(start))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(said(";BEFORE "), ["210", "240", "240", "210"]);
    assert_eq!(said(";AFTER "), ["210", "240", "240", "210"]);
}

/// On a printer of two nozzles a temperature names the nozzle, as the
/// printer numbers them, and not the filament.
#[test]
fn a_second_layers_temperature_is_for_the_nozzle_in_use() {
    let settings = two_nozzles().map(|filament| PrintSettings {
        nozzle_temperature_initial_layer: filament.nozzle_temperature + 10.0,
        ..filament
    });
    // Filaments 1 and 3 are on the left nozzle, which is T1; 2 on T0.
    for (filament, first, second) in [
        (0, "M104 S230 T1 ; set nozzle temperature", "M104 S220 T1"),
        (1, "M104 S240 T0 ; set nozzle temperature", "M104 S230 T0"),
        (2, "M104 S250 T1 ; set nozzle temperature", "M104 S240 T1"),
    ] {
        let text = in_filaments(&[&[filament], &[filament]], &settings).0;
        let named: Vec<&str> = (text.lines())
            .filter(|line| line.starts_with("M104 S2") && line.contains(" T"))
            .collect();
        assert_eq!(named, [first, second], "filament {filament}");
    }
}

/// On a printer of two nozzles a temperature names the nozzle on a
/// temperature tower too, and between copies printed one after another,
/// where only the nozzle about to print is heated.
#[test]
fn between_copies_and_on_a_tower_a_temperature_is_for_the_nozzle_in_use() {
    let mut settings = two_nozzles();
    for s in &mut settings {
        s.nozzle_temperature_initial_layer += 5.0;
        s.machine_start_gcode = Some("M104 S220".into());
    }
    let heats = |text: &str| -> Vec<String> {
        (text.lines())
            .filter(|line| line.starts_with("M104 ") && line.contains(" T"))
            .map(|line| line.split(" ;").next().unwrap().to_owned())
            .collect()
    };
    // Filament 2 prints from the left nozzle, physical 1.
    let mut tower = settings.clone();
    for s in &mut tower {
        s.nozzle_temperature_initial_layer = s.nozzle_temperature;
        s.calibration = Some(Calibration {
            kind: CalibrationKind::TemperatureTower { start: 250.0 },
            firmware: AdvanceFirmware::Bambu,
            comments: false,
            max_jerk: [9.0; 4],
        });
    }
    let (text, _) = in_filaments(&[&[2], &[2]], &tower);
    assert_eq!(heats(&text), ["M104 S250 T1"; 2], "{text}");

    // Object by object, between the copies the next one's hotend alone is
    // heated.
    for s in &mut settings {
        s.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
        s.plate.by_object = (0..2)
            .map(|copy| ObjectRun {
                copy,
                entries: 2 * copy..2 * copy + 2,
                tower: None,
                nozzles: Vec::new(),
            })
            .collect();
    }
    let walls = [wall(0.0, 0.0, 10.0, 0), wall(30.0, 0.0, 10.0, 0)];
    let layers: Vec<Layer<'_>> = [(0, 0), (0, 1), (1, 2), (1, 2)]
        .into_iter()
        .enumerate()
        .map(|(index, (copy, filament))| Layer {
            z: 0.2 * (index % 2 + 1) as f64,
            filament,
            loops: &walls[copy..copy + 1],
            islands: std::slice::from_ref(&(0..1)),
            ..one_layer(&[], &[], &[])[0]
        })
        .collect();
    let mut out = Vec::new();
    write_tools(&mut out, &layers, &settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        heats(&text),
        ["M104 S220 T1", "M104 S245 T1", "M104 S240 T1"],
        "{text}"
    );
}

/// `use_firmware_retraction`: the firmware's own commands in the place of
/// every move of the filament alone, with a retraction length of 0 too,
/// and the wipe after them moves no filament (GCodeWriter.cpp `_retract`,
/// `unretract`; GCode.cpp `calculateWipeRetractionLengths`).
#[test]
fn the_firmware_retracts_where_it_is_asked_to() {
    let printed = |flavor: &str, length: &str| {
        let settings = edge_config::Settings::from_json(&format!(
            r#"{{"use_firmware_retraction": "1", "gcode_flavor": "{flavor}",
                "retraction_length": ["{length}"], "retract_length_toolchange": ["{length}"],
                "retraction_minimum_travel": ["1"], "z_hop": ["0.4"], "wipe": ["1"],
                "wipe_distance": ["2"], "machine_start_gcode": "G28",
                "change_filament_gcode": "T[next_extruder]",
                "nozzle_diameter": ["0.4", "0.4"], "filament_diameter": ["1.75", "1.75"]}}"#
        ))
        .unwrap();
        let settings =
            [0, 1].map(|filament| PrintSettings::for_filament(&settings, filament).unwrap());
        in_filaments(&[&[0, 1], &[1, 0]], &settings).0
    };
    for (flavor, retract, unretract) in [
        ("marlin2", "G10 ; retract", "G11 ; unretract"),
        ("machinekit", "G22 ; retract", "G23 ; unretract"),
    ] {
        for length in ["0", "0.8"] {
            let text = printed(flavor, length);
            let moved = (text.lines())
                .filter(|line| line.starts_with("G1 E") || line.contains(" E-"))
                .count();
            assert_eq!(moved, 0, "{text}");
            let commands: Vec<&str> = (text.lines())
                .filter(|line| *line == retract || *line == unretract)
                .collect();
            // Never one twice over: a tool left pulled back is given back
            // when it is taken up again.
            assert!(commands.len() >= 6, "{text}");
            assert_eq!(commands[0], retract, "{text}");
            assert!(text.contains(";WIPE_START"), "{text}");
            assert!(text.contains("G1 Z0.600"), "{text}");
        }
    }
}

/// With idle tools kept from oozing by a difference of 0 they are not
/// cooled, but one that is not needed again is switched off all the same,
/// and the others are told the temperature of their next layer ahead of
/// it (GCode.cpp `OozePrevention::standby_temperature`); not while another
/// filament prints with the same heater (`physical_heater_for`).
#[test]
fn a_finished_tool_is_switched_off_with_no_standby_difference() {
    let heaters = |delta: f64, map: Option<[i64; 2]>| -> Vec<String> {
        let mut settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
            standby_temperature_delta: Some(delta),
            ..tool
        });
        for tool in &mut settings {
            if let Some(map) = map {
                (tool.variables).set_list("physical_extruder_map", map.map(Value::Int).to_vec());
            }
        }
        let text = in_filaments(&[&[0, 1], &[1, 0], &[0, 1], &[1]], &settings).0;
        (text.lines())
            .filter(|line| line.contains("cooldown"))
            .map(str::to_owned)
            .collect()
    };
    let off = "M104 S0 T0 ; set nozzle temperature ;cooldown";
    assert_eq!(heaters(0.0, None), [off]);
    assert_eq!(heaters(-50.0, None).last().unwrap(), off);
    assert_eq!(heaters(-50.0, None).len(), 3);
    // One heater for both.
    assert!(heaters(0.0, Some([0, 0])).is_empty());
}

/// A tool is heated for its turn where the difference for idle ones is 0,
/// whether or not it was cooled to its filament's idle temperature: nothing
/// says the start G-code left it hot. Not where the change's own G-code has
/// waited for that temperature (GCode.cpp `OozePrevention::post_toolchange`).
#[test]
fn a_tool_is_heated_for_its_turn_unless_its_change_has_waited_for_it() {
    let printed = |change: &str, idle: Option<f64>| {
        let settings = two_tools(Some(change)).map(|tool| PrintSettings {
            standby_temperature_delta: Some(0.0),
            idle_temperature: idle,
            tool_change_temperature_wait: true,
            ..tool
        });
        in_filaments(&[&[0, 1], &[1, 0]], &settings).0
    };
    let waits = "M109 S210 T0 ; set nozzle temperature";
    for idle in [None, Some(150.0)] {
        let text = printed("T[next_extruder]", idle);
        let last = text.rsplit("\nT0\n").next().expect(&text);
        assert!(last.contains(waits), "{text}");
        // It waits itself: nothing is said twice.
        assert!(!printed(CHANGE, idle).contains(waits));
    }
    // Waited for, then cooled again.
    let cooled = format!("{}\nM104 S100", CHANGE);
    assert!(printed(&cooled, None).contains(waits));
}

#[test]
fn a_changes_own_wait_is_read_from_its_g_code() {
    let read = |text: &str| waited_for(text, 1);
    assert_eq!(read("M109 S220 T1\nT1"), Some(220));
    assert_eq!(read("T1\nM109 R220 ; wait"), Some(220));
    // For the tool put away, for another, or not waited for at all.
    assert_eq!(read("M109 S220\nT1"), None);
    assert_eq!(read("M109 S220 T0\nT1"), None);
    assert_eq!(read("T1\nM104 S220"), None);
    assert_eq!(read("T1\n;M109 S220"), None);
    // Waited for less, and more, than it is then told.
    assert_eq!(read("T1\nM109 S150\nM104 S220"), None);
    assert_eq!(read("T1\nM109 S220\nM104 S200"), Some(200));
    assert_eq!(read("TIMELAPSE_TAKE_FRAME\nT1\nM109 S220"), Some(220));
}

/// A filament with a temperature for its first layer alone keeps it: 0 is
/// not a temperature to print at (GCode.cpp `process_layer`,
/// `temperature > 0`).
#[test]
fn a_temperature_of_nought_never_reaches_the_nozzle() {
    let one = PrintSettings {
        machine_start_gcode: Some("G28\nM109 S220".into()),
        machine_end_gcode: Some("M84".into()),
        nozzle_temperature_initial_layer: 220.0,
        nozzle_temperature: 0.0,
        ..basic()
    };
    let (text, _) = in_filaments(&[&[0], &[0], &[0]], &[one]);
    assert!(!text.contains("M104 S0"), "{text}");
    let two = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        nozzle_temperature: 0.0,
        machine_end_gcode: Some("M84".into()),
        standby_temperature_delta: None,
        ..tool
    });
    let (text, _) = in_filaments(&[&[0], &[0], &[0]], &two);
    assert!(!text.contains("M104 S0"), "{text}");
}

/// RepRapFirmware is told every nozzle's temperature in its own words
/// (GCodeWriter.cpp `set_temperature`): `G10 S P`, and `M116` to wait.
#[test]
fn reprapfirmware_has_its_own_words_for_a_nozzles_temperature() {
    let settings = two_tools(Some("T[next_extruder]")).map(|tool| PrintSettings {
        reprap: true,
        tool_change_temperature_wait: true,
        machine_end_gcode: Some("M0".into()),
        ..tool
    });
    let text = in_filaments(&[&[0, 1], &[1, 0], &[0, 1]], &settings).0;
    assert!(!text.contains("M104") && !text.contains("M109"), "{text}");
    for line in [
        "\nG10 S70 P0 ; set nozzle temperature ;cooldown\n",
        "\nG10 S250 P1 ; set nozzle temperature\nM116 ; wait for temperature to be reached\n",
        "\nG10 S240 P1\n",
        "\nG10 S0 P0 ; set nozzle temperature ;cooldown\n",
    ] {
        assert!(text.contains(line), "{line:?} is not in\n{text}");
    }
    // One nozzle is not named.
    let single = settings.map(|tool| PrintSettings {
        single_nozzle: true,
        standby_temperature_delta: None,
        ..tool
    });
    let text = in_filaments(&[&[0, 1], &[1, 0]], &single).0;
    assert!(!text.contains("M104") && !text.contains("M109"), "{text}");
    assert!(
        text.contains("\nG10 S210 ; set nozzle temperature\n"),
        "{text}"
    );
}

/// With a tool for each filament every filament's end G-code is run at the
/// end, each told which it is, and the printer's own is told the one in
/// use; with one nozzle for all of them, only the loaded one's (GCode.cpp
/// `_do_export`).
#[test]
fn every_filament_of_a_toolchanger_is_ended() {
    let ended = |single_nozzle: bool| -> Vec<String> {
        let mut settings = two_tools(Some("T[next_extruder]")).map(|tool| PrintSettings {
            filaments: 3,
            filament_end_gcode: Some("; ends [filament_extruder_id] [current_filament_id]".into()),
            machine_end_gcode: Some("; the end [current_filament_id]".into()),
            single_nozzle,
            standby_temperature_delta: None,
            ..tool
        });
        // The third prints nothing: the lists alone say what it has.
        let listed = ["", "", "; ends the third, [filament_extruder_id]"];
        for tool in &mut settings {
            let listed = listed.map(|code| Value::Text(code.into()));
            (tool.variables).set_list("filament_end_gcode", listed.to_vec());
        }
        let text = in_filaments(&[&[0], &[0]], &settings).0;
        (text.lines())
            .filter(|line| line.starts_with("; ends") || line.starts_with("; the end"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        ended(false),
        [
            "; ends 0 0",
            "; ends 1 1",
            "; ends the third, 2",
            "; the end 0"
        ]
    );
    assert_eq!(ended(true).len(), 2);
}

/// `settings` for a print of a slow wall, timed as a printer runs it.
fn slow_and_timed(settings: PrintSettings) -> PrintSettings {
    PrintSettings {
        outer_wall_speed: 2.0,
        initial_layer_speed: 2.0,
        limits: Some(edge_time::Limits {
            flavor: edge_time::Flavor::Klipper,
            max_extruding: 5000.0,
            ..edge_time::Limits::default()
        }),
        ..settings
    }
}

#[test]
fn a_preheat_is_told_in_as_many_steps_as_asked_for() {
    let print = |change: &dyn Fn(PrintSettings) -> PrintSettings| {
        let settings = (two_tools(Some(CHANGE)).map(slow_and_timed)).map(change);
        // Tool 1 is wanted after 5 layers of 20 s each.
        in_filaments(&[&[0], &[0], &[0], &[0], &[0, 1]], &settings).0
    };
    let told = |text: &str, start: &str| -> Vec<String> {
        (text.lines())
            .filter(|line| line.starts_with(start) && !line.contains("nozzle temp"))
            .map(str::to_owned)
            .collect()
    };
    let one = told(&print(&|tool| tool), "M104 S240 T1 ; preheat");
    assert_eq!(one.len(), 1, "{one:?}");
    // The furthest back first, as the file runs, and that where the one
    // line would be.
    let three = told(
        &print(&|tool| PrintSettings {
            preheat_steps: 3,
            ..tool
        }),
        "M104 S240 T1 ; preheat",
    );
    assert_eq!(three.len(), 3, "{three:?}");
    assert_eq!(three[0], one[0]);
    // On a Prusa XL its own command, with the time left and the
    // temperature it prints at, whatever `delta_temperature` says.
    let text = print(&|tool| PrintSettings {
        preheat_steps: 3,
        preheat_delta: -20.0,
        xl: true,
        ..tool
    });
    let own = told(&text, "M104.1");
    assert_eq!(own.len(), 3, "{own:?}");
    let left: Vec<f64> = own.iter().map(|line| word(line, 'P').unwrap()).collect();
    assert!(left[0] > left[1] && left[1] > left[2], "{own:?}");
    assert!(
        own.iter()
            .all(|line| line.starts_with("M104.1 T1 P") && line.ends_with(" S240")),
        "{own:?}"
    );
    assert!(!text.contains("; preheat T1"));
}

/// A tool wanted sooner after the start than it takes to warm is told once
/// the start G-code waits for no heater any more, so that it is neither
/// told nothing nor stands hot while the bed is probed.
#[test]
fn a_tool_wanted_soon_after_the_start_is_told_at_once() {
    let print = |start: &str, change: &str| {
        let settings = two_tools(Some(change)).map(|tool| PrintSettings {
            machine_start_gcode: Some(start.into()),
            ..slow_and_timed(tool)
        });
        // One layer of 20 s before tool 1 is wanted.
        in_filaments(&[&[0, 1]], &settings).0
    };
    let before = |text: &str| -> String {
        let at = text
            .find("; preheat T1")
            .unwrap_or_else(|| panic!("{text}"));
        let lines: Vec<&str> = text[..at].lines().collect();
        lines[lines.len() - 2].to_owned()
    };
    let start = "G28\nBED_MESH\nM109 S220\nG1 X5 E3 F360\nT0";
    let text = print(start, "T[next_extruder]");
    assert_eq!(text.matches("; preheat T1").count(), 1, "{text}");
    assert_eq!(before(&text), "M109 S220", "{text}");
    // The first tool's change G-code waits after it.
    assert_eq!(before(&print(start, CHANGE)), "M109 S220 T0");
    // The printer's own macro waits for what it needs itself.
    let text = print("PRINT_START\nT0", "T[next_extruder]");
    assert_eq!(before(&text), "PRINT_START", "{text}");
    // Where the printer picks the head, no waiting tool is told.
    let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        any_head: true,
        ..slow_and_timed(tool)
    });
    let text = in_filaments(&[&[0, 1]], &settings).0;
    assert!(!text.contains("; preheat"), "{text}");
}

#[test]
fn a_tool_in_hand_is_not_preheated_to_another_temperature() {
    // Tool 0 is wanted again within its preheat time of being put away:
    // told sooner, it would print its last walls 15 degrees too cold.
    let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        preheat_delta: -15.0,
        preheat_steps: 4,
        ..slow_and_timed(tool)
    });
    let (text, _) = in_filaments(&[&[0], &[0, 1, 0]], &settings);
    let lines: Vec<&str> = text.lines().collect();
    let away = (lines.iter())
        .position(|line| line.starts_with("; Change Tool0 -> Tool1"))
        .unwrap();
    let preheats: Vec<usize> = (0..lines.len())
        .filter(|&index| lines[index].starts_with("M104 S195 T0 ; preheat T0"))
        .collect();
    assert!(!preheats.is_empty(), "{text}");
    // Nothing is laid between it and the change.
    let first = preheats[0].min(away);
    assert!(
        lines[first..away]
            .iter()
            .all(|line| word(line, 'E').is_none_or(|e| e <= 0.0)),
        "{text}"
    );
}

/// A layer by tool 0, then one tool 1 starts on its block on the tower,
/// from 40 to 60 mm across; how the file runs from the change on.
fn onto_the_tower(settings: &[PrintSettings; 2], start: f64) -> Vec<String> {
    let mut lines = over_the_tower(settings, start, None, None, 0);
    let change = (lines.iter())
        .position(|line| line.starts_with("; Change Tool0 -> Tool1"))
        .unwrap();
    // The targets are told before it.
    lines.drain(..change - 6);
    lines
}

/// The same with the row of the tower tool 0 may cool over and what it rams
/// there; tool 0 has `after` layers more to print.
fn over_the_tower(
    settings: &[PrintSettings; 2],
    start: f64,
    cool: Option<[Point2; 2]>,
    ram: Option<Ram<'_>>,
    after: usize,
) -> Vec<String> {
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let part = [wall(100.0, 100.0, 10.0, 0)];
    let strokes = [TowerStroke::Lay(at(50.0, 45.0), 29.7)];
    let layer = one_layer(&part, &[0..1], &[])[0];
    let plan = [
        layer,
        Layer { z: 0.4, ..layer },
        Layer {
            z: 0.4,
            filament: 1,
            ram,
            before: None,
            wipe: Some(TowerWipe {
                cool,
                start: at(start, 45.0),
                load: &[],
                strokes: &strokes,
                flow: Flow::new(0.5, 0.2, 0.4).unwrap(),
                wipe_path: &[],
                sides: Some([40.0, 60.0]),
            }),
            ..layer
        },
    ];
    let more = (0..after).map(|index| Layer {
        z: 0.6 + 0.2 * index as f64,
        ..layer
    });
    let plan: Vec<Layer<'_>> = plan.into_iter().chain(more).collect();
    let mut out = Vec::new();
    write_tools(&mut out, &plan, settings).unwrap();
    let text = String::from_utf8(out).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// `enable_pre_heating` with `ooze_prevention` on a tool changer: the tool
/// put away is told to cool once it is over the tower, before its ram, and
/// goes to and fro there for the time its nozzle needs (WipeTower2.cpp
/// `toolchange_Unload`, GCode.cpp `OozePrevention::tower_precool`).
#[test]
fn the_tool_put_away_cools_over_the_tower_first() {
    use crate::tower_cool::TowerCooling;
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    let cooling = TowerCooling {
        target: 190.0,
        rate: 2.0,
        longest: 15.0,
        travel: 0.0,
        first_travel: 50.0,
    };
    // Tool 0 prints at 210: 20 degrees at 2 a second are 10 s.
    let set = |cooling: TowerCooling, delta: f64| {
        two_tools(Some(CHANGE)).map(|tool| PrintSettings {
            travel_speed: 100.0,
            tower_cooling: Some(cooling),
            standby_temperature_delta: Some(delta),
            prime_tower: true,
            preheat_time: 0.0,
            ..tool
        })
    };
    let lines = [ExtrusionPath {
        points: vec![at(41.0, 45.0), at(44.0, 45.0)],
        role: Role::PrimeTower,
        flow: Flow::new(1.0, 0.2, 0.4).unwrap(),
        in_turn: false,
        part: 0,
    }];
    let ram = Ram {
        lines: &lines,
        speed: 80.0,
        moves: &[],
        park: at(44.0, 45.5),
    };
    let row = [at(44.0, 45.0), at(59.0, 45.0)];
    // Which lines are there, by their first words, up to the change.
    let told = |lines: &[String]| -> Vec<String> {
        let change = (lines.iter())
            .position(|line| line.starts_with("; Change Tool0 -> Tool1"))
            .unwrap();
        (lines[..change].iter())
            .filter(|line| line.contains(" T0 ") && line.contains(";cooldown"))
            .cloned()
            .collect()
    };
    let passes = |lines: &[String]| -> Vec<(f64, Option<f64>)> {
        (lines.iter())
            .skip_while(|line| *line != "; tower pre-cool travel")
            .skip(1)
            .map_while(|line| {
                (line.starts_with("G1 X") && word(line, 'E').is_none() && line.contains("Y45.000"))
                    .then(|| (word(line, 'X').unwrap(), word(line, 'F')))
            })
            .collect()
    };
    let cool = "M104 S190 T0 ; set nozzle temperature ;cooldown tower pre-cool";
    let standby = "M104 S60 T0 ; set nozzle temperature ;cooldown";
    let settings = set(cooling, -150.0);
    let rammed = over_the_tower(&settings, 44.0, Some(row), Some(ram), 1);
    assert_eq!(told(&rammed), [cool, standby], "{rammed:#?}");
    let find = |lines: &[String], text: &str| {
        (lines.iter().position(|line| line == text)).unwrap_or_else(|| panic!("{lines:#?}"))
    };
    // Still when it is told, over the tower, and before the ram.
    let said = find(&rammed, cool);
    assert_eq!(rammed[said - 1], "M400");
    let on_its_way = |line: &&String| word(line, 'X').is_some();
    let before = rammed[..said].iter().rev().find(on_its_way).unwrap();
    assert_eq!(word(before, 'X'), Some(41.0), "{rammed:#?}");
    let laid = (rammed.iter())
        .position(|line| line.contains("X44.000") && word(line, 'E').is_some())
        .unwrap();
    assert!(said < laid, "{rammed:#?}");
    // 20 passes of 15 mm in 10 s: 30 mm/s, back where it started.
    let gone = passes(&rammed);
    assert_eq!(gone.len(), 20, "{rammed:#?}");
    assert_eq!(gone[0], (59.0, Some(1800.0)));
    assert_eq!(gone[19].0, 44.0);
    // No longer than it may take, and the filament's own time on top.
    let slower = |longest: f64, travel: f64| {
        let own = TowerCooling {
            longest,
            travel,
            ..cooling
        };
        let lines = over_the_tower(&set(own, -150.0), 44.0, Some(row), Some(ram), 1);
        passes(&lines).first().and_then(|pass| pass.1)
    };
    assert_eq!(slower(4.0, 0.0), Some(4500.0));
    assert_eq!(slower(4.0, 6.0), Some(1800.0));
    assert_eq!(slower(0.0, 0.0), None);
    // A tool that is not needed again is switched off after: it cools to
    // the filament's temperature, and no time is worked out for it.
    let last = over_the_tower(&settings, 44.0, Some(row), Some(ram), 0);
    let off = "M104 S0 T0 ; set nozzle temperature ;cooldown";
    assert_eq!(told(&last), [cool, off], "{last:#?}");
    assert!(passes(&last).is_empty());
    // Never cooler than it waits at, nor told what is no cooler.
    let warm = over_the_tower(&set(cooling, -10.0), 44.0, Some(row), Some(ram), 1);
    assert!(told(&warm)[0].starts_with("M104 S200 T0"), "{warm:#?}");
    let hot = TowerCooling {
        target: 215.0,
        ..cooling
    };
    let hot = over_the_tower(&set(hot, -150.0), 44.0, Some(row), Some(ram), 1);
    assert_eq!(told(&hot), [standby]);
    // With nothing to ram the tool goes to the tower for it, and only then.
    let from = [at(41.0, 45.0), at(59.0, 45.0)];
    let visit = over_the_tower(&settings, 44.0, Some(from), None, 1);
    assert_eq!(told(&visit), [cool, standby]);
    assert_eq!(passes(&visit).len(), 20, "{visit:#?}");
    assert_eq!(passes(&visit)[1].0, 41.0);
}

/// Where a tool cools over the tower: a printer with a nozzle for each
/// filament and the reference's own tower, idle tools kept cooler, and a
/// temperature for the filament (WipeTower2.cpp `tower_precool_target`,
/// PrintConfig.cpp `tower_precool_printer`).
#[test]
fn a_filament_s_cooling_over_the_tower_is_read_from_the_settings() {
    let read = |more: &str| {
        let json = format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4"], "single_extruder_multi_material": "0",
                "enable_prime_tower": "1", "enable_pre_heating": "1", "ooze_prevention": "1",
                "standby_temperature_delta": "-150", "nozzle_temperature": ["220", "240"],
                "nozzle_temperature_initial_layer": ["225", "250"],
                "filament_pre_cooling_temperature": ["0", "200"], "hotend_cooling_rate": ["2", "1.5"]{more}}}"#
        );
        edge_config::Settings::from_json(&json).unwrap()
    };
    let of = |more: &str, filament: usize| {
        PrintSettings::for_filament(&read(more), filament)
            .unwrap()
            .tower_cooling
    };
    assert_eq!(of("", 0), None);
    let own = of("", 1).unwrap();
    assert_eq!(
        (own.target, own.rate, own.longest, own.travel),
        (200.0, 1.5, 15.0, 0.0)
    );
    for more in [
        r#", "enable_pre_heating": "0""#,
        r#", "ooze_prevention": "0""#,
        r#", "enable_prime_tower": "0""#,
        r#", "standby_temperature_delta": "0""#,
        r#", "single_extruder_multi_material": "1""#,
        r#", "wipe_tower_type": "type1""#,
        r#", "physical_extruder_map": ["0", "1", "0"]"#,
        r#", "printer_model": "Bambu Lab H2D""#,
        r#", "nozzle_diameter": ["0.4"]"#,
    ] {
        assert_eq!(of(more, 1), None, "{more}");
    }
    // What is said of it: what it lacks, and a time cut short, from the
    // hotter of the filament's two temperatures.
    let notes = |more: &str, tower: bool| {
        crate::tower_cool::notes(&read(more), &[0, 1], tower)
            .unwrap()
            .join("|")
    };
    assert!(notes("", true).contains("filament 2 needs about 33 s to cool from 250"));
    assert_eq!(notes(r#", "tower_precool_max_time": "40""#, true), "");
    assert!(notes("", false).ends_with("without a prime tower"));
    assert!(notes(r#", "ooze_prevention": "0""#, true).ends_with("without ooze_prevention"));
    assert_eq!(notes(r#", "enable_pre_heating": "0""#, true), "");
}

#[test]
fn a_new_tool_s_temperature_is_waited_for_beside_the_tower() {
    // A change that leaves the wait to the slicer.
    const PLAIN: &str = "; Change Tool{previous_extruder} -> Tool{next_extruder}\nT{next_extruder}";
    let settings = two_tools(Some(PLAIN)).map(|tool| PrintSettings {
        wait_at_tower: true,
        bed: Some([0.0, 0.0, 200.0, 200.0]),
        ..tool
    });
    let find = |lines: &[String], start: &str| {
        (lines.iter().position(|line| line.starts_with(start)))
            .unwrap_or_else(|| panic!("no {start}: {lines:#?}"))
    };
    let parked = |settings: &[PrintSettings; 2], start: f64| {
        let lines = onto_the_tower(settings, start);
        let wait = find(&lines, "M109 S240 ; _WAIT_FOR_TEMP_ON_WIPE_TOWER");
        let moves = |line: &&String| word(line, 'X').is_some();
        let before = lines[..wait].iter().rev().find(moves).unwrap();
        // The one wait, with the target told ahead of the change, and
        // no filament moved in the tool before it.
        let waits = lines.iter().filter(|line| line.starts_with("M109"));
        assert_eq!(waits.count(), 1, "{lines:#?}");
        let change = find(&lines, "; Change Tool0 -> Tool1");
        assert!(find(&lines, "M104 S240 T1") < change, "{lines:#?}");
        assert!(
            (lines[change..wait].iter()).all(|line| word(line, 'E').is_none()),
            "{lines:#?}"
        );
        // Back to where its block starts afterwards.
        let after = lines[wait..].iter().find(moves).unwrap();
        assert_eq!(word(after, 'X'), Some(start), "{lines:#?}");
        (word(before, 'X').unwrap(), word(before, 'Y').unwrap())
    };
    // Two millimetres off the nearer side.
    assert_eq!(parked(&settings, 41.0), (38.0, 45.0));
    assert_eq!(parked(&settings, 59.0), (62.0, 45.0));
    // Nearer where the bed ends sooner, and on the other side where it
    // ends at the tower.
    let on = |bed: [f64; 4]| {
        settings.clone().map(|tool| PrintSettings {
            bed: Some(bed),
            ..tool
        })
    };
    let (x, _) = parked(&on([39.0, 0.0, 200.0, 200.0]), 41.0);
    assert!((39.0..39.1).contains(&x), "{x}");
    assert_eq!(parked(&on([39.8, 0.0, 200.0, 200.0]), 41.0), (62.0, 45.0));
    // With no room on either side it waits where its block starts.
    assert_eq!(parked(&on([39.8, 0.0, 60.2, 200.0]), 41.0), (41.0, 45.0));
    // RepRapFirmware waits its own way.
    let reprap = settings.clone().map(|tool| PrintSettings {
        reprap: true,
        ..tool
    });
    let lines = onto_the_tower(&reprap, 41.0);
    let wait = find(&lines, "G10 S240 ; _WAIT_FOR_TEMP_ON_WIPE_TOWER");
    assert!(lines[wait + 1].starts_with("M116"), "{lines:#?}");
    // Not asked for, the change waits, and nothing at the tower.
    let usual = settings.map(|tool| PrintSettings {
        wait_at_tower: false,
        ..tool
    });
    let lines = onto_the_tower(&usual, 41.0);
    assert!(!lines.iter().any(|line| line.contains("_WAIT_FOR_TEMP")));
    find(&lines, "M104 S240 T1 ; set nozzle temperature");
}

#[test]
fn the_wipe_before_a_change_may_have_a_speed_and_length_of_its_own() {
    let settings = two_tools(Some(CHANGE)).map(|tool| PrintSettings {
        retraction_length: 0.8,
        wipe: true,
        wipe_distance: 1.0,
        ..tool
    });
    // The speed and the length of the last wipe before the change, and of
    // the first in the file, which is before a usual travel.
    let wipes = |settings: &[PrintSettings]| -> [(f64, f64); 2] {
        let loops = [wall(0.0, 0.0, 10.0, 0), wall(50.0, 0.0, 10.0, 0)];
        let layer = one_layer(&loops, &[0..1, 1..2], &[])[0];
        let plan = [
            layer,
            Layer {
                filament: 1,
                before: None,
                ..layer
            },
        ];
        let mut out = Vec::new();
        write_tools(&mut out, &plan, settings).unwrap();
        let text = String::from_utf8(out).unwrap();
        let before = text.split("; Change Tool0 -> Tool1").next().unwrap();
        let (mut at, mut all) = ((0.0, 0.0), Vec::new());
        let mut wiping: Option<(f64, f64)> = None;
        for line in before.lines() {
            match line {
                ";WIPE_START" => wiping = Some((0.0, 0.0)),
                ";WIPE_END" => all.extend(wiping.take()),
                _ => {}
            }
            let to = (
                word(line, 'X').unwrap_or(at.0),
                word(line, 'Y').unwrap_or(at.1),
            );
            if let Some((feed, far)) = &mut wiping {
                *feed = word(line, 'F').unwrap_or(*feed);
                *far += f64::hypot(to.0 - at.0, to.1 - at.1);
            }
            if line.starts_with("G1 ") {
                at = to;
            }
        }
        [all[0], *all.last().unwrap()]
    };
    let [usual, change] = wipes(&settings);
    assert_eq!(usual, change);
    assert!((usual.1 - 1.0).abs() < 1e-3, "{usual:?}");
    let own = settings.map(|tool| PrintSettings {
        change_wipe_speed: Some(77.0),
        change_wipe_distance: Some(3.0),
        ..tool
    });
    let [first, change] = wipes(&own);
    assert_eq!(first, usual);
    assert_eq!(change.0, 77.0 * 60.0);
    assert!((change.1 - 3.0).abs() < 1e-3, "{change:?}");
}

/// The filaments of `order` primed in lines 20 mm long from x 10.
fn primed_in(order: &[usize], stop: Option<bool>) -> Priming {
    let at = |x: f64, y: f64| Point2::from_mm(x, y);
    Priming {
        lines: (order.iter().enumerate())
            .map(|(index, &filament)| {
                let left = 10.0 + 20.0 * index as f64;
                PrimedFilament {
                    filament,
                    start: at(left, 1.0),
                    load: Vec::new(),
                    strokes: vec![TowerStroke::Lay(at(left + 19.0, 1.0), 20.0)],
                    flow: Flow::new(0.5, 0.2, 0.4).unwrap(),
                    ram: None,
                }
            })
            .collect(),
        stop,
    }
}

#[test]
fn every_filament_is_primed_before_the_first_layer_at_its_own_temperature() {
    let start = "START T{initial_extruder} {has_single_extruder_multi_material_priming}";
    let print = |stop: Option<bool>| {
        let settings = two_tools(Some("T{next_extruder}")).map(|tool| PrintSettings {
            priming: Some(primed_in(&[1, 0], stop)),
            machine_start_gcode: Some(start.into()),
            ..tool
        });
        in_filaments(&[&[0], &[0, 1]], &settings).0
    };
    let text = print(None);
    // The printer starts with the first primed, and is told of it.
    assert!(text.contains("\nSTART T1 true\n"), "{text}");
    let before: Vec<&str> = (text.lines())
        .take_while(|line| *line != ";LAYER_CHANGE")
        .collect();
    let find = |start: &str| {
        (before.iter().rposition(|line| line.starts_with(start)))
            .unwrap_or_else(|| panic!("no {start}: {before:#?}"))
    };
    let first = find("G1 X29.000 Y1.000 E");
    let change = find("T0");
    let wait = find("M109 S220 ; _WAIT_FOR_TEMP_ON_WIPE_TOWER");
    let last = find("G1 X49.000 Y1.000 E");
    assert!(
        first < change && change < wait && wait < last,
        "{before:#?}"
    );
    // The one put away is kept as cool as at any change, and nothing comes
    // out of the next before it is hot.
    assert!(first < find("M104 S100 T1 ; set nozzle temperature ;cooldown"));
    assert!(
        (before[change..wait].iter()).all(|line| word(line, 'E').is_none()),
        "{before:#?}"
    );
    assert!(!before.iter().any(|line| line.starts_with("M1 ")));
    // The print goes on with the last of them, with no change.
    let layer = text.split(";LAYER_CHANGE").nth(1).unwrap();
    assert!(!layer.lines().any(|line| line == "T0"), "{layer}");
    // A printer that can stops for a look, or for the lines to be taken off.
    assert!(print(Some(false)).contains("\nM300 S800 P500\nM1 S10\n"));
    assert!(print(Some(true)).contains("\nM1 Remove priming towers and click button.\n"));
    // Nothing of it otherwise.
    let settings = two_tools(Some("T{next_extruder}")).map(|tool| PrintSettings {
        machine_start_gcode: Some(start.into()),
        ..tool
    });
    let (text, _) = in_filaments(&[&[0], &[0, 1]], &settings);
    assert!(text.contains("\nSTART T0 false\n") && !text.contains("PRIMING"));
}

/// The layers of a file: its text from each `;LAYER_CHANGE` on.
fn layers_of(text: &str) -> Vec<&str> {
    text.split(";LAYER_CHANGE").skip(1).collect()
}

/// What `; CONSISTENT_LAYER_TIME` says of a layer for `key`.
fn said_of(text: &str, key: &str) -> Vec<f64> {
    text.lines()
        .filter(|line| line.starts_with("; CONSISTENT_LAYER_TIME t_raw"))
        .filter_map(|line| {
            let word = line.split(' ').find_map(|word| word.strip_prefix(key));
            word?.strip_prefix('=')?.parse().ok()
        })
        .collect()
}

fn one_time(target: Option<f64>, wait: Wait) -> ConsistentLayerTime {
    ConsistentLayerTime {
        by_object: false,
        target,
        tolerance: 0.4,
        start_layer: 2,
        speedup: 0.5,
        slowdown: 1.0,
        share: 0.9,
        increase: 100.0,
        wait,
        wait_retract: 0.0,
        tower_min_speed: 10.0,
    }
}

#[test]
fn layers_too_short_for_the_one_time_wait_for_it_off_the_print() {
    let plain = PrintSettings {
        bed: Some([0.0, 0.0, 200.0, 200.0]),
        retraction_length: 0.8,
        ..basic()
    };
    let even = PrintSettings {
        even: Some(ConsistentLayerTime {
            wait_retract: 2.0,
            ..one_time(Some(30.0), Wait::Away)
        }),
        ..plain.clone()
    };
    let (text, summary) = printed_with_summary(4, &even);
    let (off, _) = printed_with_summary(4, &plain);
    // Not the first layer, and the last does not wait.
    assert_eq!(said_of(&text, "target"), [30.0, 30.0, 30.0]);
    let brought = said_of(&text, "t_out");
    assert!((brought[0] - 30.0).abs() < 0.02 && (brought[1] - 30.0).abs() < 0.02);
    assert!(brought[2] < 29.0, "{brought:?}");
    assert_eq!(summary.paused_layers, 2);
    let evened = summary.evened.unwrap();
    assert_eq!((evened.within, evened.long, evened.short), (2, 0, 1));
    assert_eq!((evened.target, evened.automatic), (30.0, false));
    assert!(!text.contains("_MIN_LAYER_TIME_PAUSE"));
    assert!(!text.contains(";MIN_LAYER_TIME_PAUSE"));
    assert_eq!(text.matches("; CONSISTENT_LAYER_TIME_SUMMARY ").count(), 1);
    // Parked, then pulled back 2 mm further; the wait; given back before
    // the way back.
    let second = layers_of(&text)[1];
    let lines: Vec<&str> = second.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with(";CONSISTENT_LAYER_TIME_WAIT "))
        .unwrap();
    assert!(lines[at - 2].starts_with("G1 X5.000 Y"), "{second}");
    assert!(lines[at - 1].starts_with("G1 E-2.00000 F"), "{second}");
    assert!(lines[at + 1].starts_with("G4 P"), "{second}");
    assert!(lines[at + 2].starts_with("G1 E2.00000 F"), "{second}");
    assert!(lines[at + 3].starts_with("G1 X"), "{second}");
    // The outer walls are as without it: the settings' speed throughout.
    let outer = |text: &str| -> Vec<String> {
        let mut on = false;
        text.lines()
            .filter(|line| {
                if let Some(kind) = line.strip_prefix(";TYPE:") {
                    on = kind == "Outer wall";
                }
                on && line.starts_with("G1 X") && line.contains(" E")
            })
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(outer(&text), outer(&off));
    // The first layer is as it was, but for the next one's fan.
    let moves = |text: &str| -> Vec<String> {
        (layers_of(text)[0]
            .lines()
            .filter(|line| line.starts_with("G1")))
        .map(str::to_owned)
        .collect()
    };
    assert_eq!(moves(&text), moves(&off));
}

#[test]
fn long_layers_go_faster_to_the_one_time_or_stay_as_they_are() {
    // An outer wall, which keeps its speed, and an inner one beside it.
    let loops = [wall(0.0, 0.0, 30.0, 0), wall(0.5, 0.5, 29.0, 1)];
    let islands: [Range<usize>; 1] = [0..2];
    let layers = [0.2, 0.4, 0.6, 0.8].map(|z| {
        let [mut layer] = one_layer(&loops, &islands, &[]);
        layer.z = z;
        layer
    });
    let plain = PrintSettings {
        outer_wall_speed: 60.0,
        inner_wall_speed: 40.0,
        ..basic()
    };
    let to = |target: f64, plain: &PrintSettings| PrintSettings {
        even: Some(one_time(Some(target), Wait::Off)),
        ..plain.clone()
    };
    let raw = said_of(&print(&layers, &to(1000.0, &plain)).0, "t_raw")[1];
    // 120 mm at 60 mm/s and 116 at 40: 2.9 s of it may be made shorter.
    assert!(raw > 4.9 && raw < 5.2, "{raw}");
    let smooth = PrintSettings {
        rate_smoothing: Some(RateSmoothing {
            slope: 20.0,
            piece: 2.0,
            outer_only: false,
        }),
        ..plain.clone()
    };
    for settings in [&plain, &smooth] {
        let (text, summary) = print(&layers, &to(raw - 0.6, settings));
        let (out, speed) = (said_of(&text, "t_out"), said_of(&text, "speed"));
        for (out, speed) in out.iter().zip(&speed) {
            assert!((out - raw + 0.6).abs() <= 0.11, "{out} for {raw} - 0.6");
            assert!(*speed > 1.1 && *speed < 1.5, "{speed}");
        }
        assert_eq!(summary.evened.unwrap().within, 3);
        assert!(!text.contains("CONSISTENT_LAYER_TIME_WAIT"));
        // As much shorter in the file as was said.
        let off = print(&layers, settings).1.seconds;
        let saved = off - summary.seconds;
        assert!((saved - 1.8).abs() < 0.3, "{saved}");
        assert!((saved + summary.evened.unwrap().longer).abs() < 0.05);
    }
    // The outer wall's speed is its own still.
    let (text, _) = print(&layers, &to(raw - 0.6, &plain));
    assert_eq!(text.matches(" F3600\n").count(), 3, "{text}");
    // Half the time is out of reach: nothing is made faster for nothing.
    let (text, summary) = print(&layers, &to(0.5 * raw, &plain));
    assert!(said_of(&text, "speed").iter().all(|speed| *speed == 1.0));
    assert_eq!(summary.evened.unwrap().long, 3);
    let moves = |text: &str| -> Vec<String> {
        (text.lines().filter(|line| line.starts_with("G1")))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(moves(&text), moves(&print(&layers, &plain).0));
}

#[test]
fn the_one_time_is_worked_out_where_none_is_set() {
    let even = PrintSettings {
        bed: Some([0.0, 0.0, 200.0, 200.0]),
        even: Some(one_time(None, Wait::Away)),
        ..basic()
    };
    let (text, summary) = printed_with_summary(5, &even);
    let evened = summary.evened.unwrap();
    assert!(evened.automatic && !evened.ramp && !evened.over_budget);
    // Every layer the same square: the target is within reach of all.
    assert_eq!(evened.long + evened.short, 0, "{evened:?}\n{text}");
    assert!(text.contains(" mode=auto"));
    // Set to what was worked out, the layers are the same.
    let set = PrintSettings {
        even: Some(one_time(Some(evened.target), Wait::Away)),
        ..even.clone()
    };
    let without = |text: &str| -> String {
        (text.split_inclusive('\n'))
            .filter(|line| !line.starts_with("; CONSISTENT_LAYER_TIME_SUMMARY"))
            .collect()
    };
    assert_eq!(without(&text), without(&printed(5, &set)));
    // Two filaments: as if it were off.
    let two = |even: Option<ConsistentLayerTime>| {
        let tools = two_tools(None).map(|tool| PrintSettings { even, ..tool });
        in_filaments(&[&[0, 1], &[1, 0]], &tools).0
    };
    assert_eq!(two(one_time(None, Wait::Away).into()), two(None));
}

/// With more filaments than one the layers are laid as without it, and a
/// short one waits for what it lacks (`consistent_layer_time_wait_only`);
/// not the first or the last, nor one before the first retimed.
#[test]
fn with_two_filaments_short_layers_only_wait() {
    let print = |even: Option<ConsistentLayerTime>| {
        let mut tools = two_tools(None).map(|tool| PrintSettings { even, ..tool });
        for tool in &mut tools {
            tool.bed = Some([0.0, 0.0, 200.0, 200.0]);
            tool.plate.objects = vec![[90.0, 90.0, 110.0, 110.0]];
        }
        in_filaments(&[&[0, 1], &[1, 0], &[0, 1], &[1, 0]], &tools).0
    };
    let waits = |text: &str| -> Vec<usize> {
        (layers_of(text).iter())
            .map(|layer| layer.matches(";CONSISTENT_LAYER_TIME_WAIT ").count())
            .collect()
    };
    let plain = print(None);
    let text = print(one_time(Some(500.0), Wait::Away).into());
    assert_eq!(waits(&text), [0, 1, 1, 0]);
    let late = ConsistentLayerTime {
        start_layer: 3,
        ..one_time(Some(500.0), Wait::Away)
    };
    assert_eq!(waits(&print(Some(late))), [0, 0, 1, 0]);
    // Turned off, or with nothing to wait for, it is as without.
    assert_eq!(print(one_time(Some(500.0), Wait::Off).into()), plain);
    // Every line but the waits' is there as without it.
    let speeds = |text: &str| {
        (text.lines())
            .filter(|line| line.starts_with("G1 X") && line.contains(" E"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(speeds(&text), speeds(&plain));
    assert!(!text.contains("; CONSISTENT_LAYER_TIME t_raw"));
}

/// The printer goes on at the speed its template last named, whatever the
/// writer last wrote: an A1's photo leaves 4000 mm/min, at which the way
/// back from it would be crept.
#[test]
fn after_a_template_with_a_speed_of_its_own_the_next_move_says_its_speed() {
    assert!(crate::sets_speed("M400\n  G0 Z5.6 F4000 ; up\n"));
    assert!(crate::sets_speed("g1 x0 f18000"));
    assert!(!crate::sets_speed("G1 X0 ; F18000\nM106 F255\nG4 P300\n"));
}

/// GCodeProcessor.cpp `remaining_filament_change_lines`: a Bambu Lab
/// printer's screen counts the changes down, from the end of its own start
/// G-code to where its end G-code starts.
#[test]
fn a_bambu_printer_is_told_the_filament_changes_left() {
    let bambu = PrintSettings {
        bambu: true,
        progress: true,
        ..profile(&[
            ("start", "T1\nG28\nT0"),
            ("after", "T{layer_num % 2} H-1"),
            ("end", "T5"),
        ])
    };
    let told = |settings: &PrintSettings| -> Vec<(String, String)> {
        let text = printed(4, settings);
        assert!(!text.contains("_COUNT_CHANGES"));
        let lines: Vec<&str> = text.lines().collect();
        lines
            .windows(2)
            .filter(|pair| pair[1].starts_with("M73 E"))
            .map(|pair| (pair[0].to_owned(), pair[1].to_owned()))
            .collect()
    };
    let said = told(&bambu);
    assert_eq!(said.len(), 3, "{said:?}");
    for (index, (change, left)) in said.iter().enumerate() {
        assert_eq!(change, &format!("T{} H-1", (index + 1) % 2));
        assert_eq!(left, &format!("M73 E{}", 2 - index));
    }
    // No other printer, nor one that is to be told nothing (`disable_m73`).
    for other in [
        PrintSettings {
            bambu: false,
            ..bambu.clone()
        },
        PrintSettings {
            progress: false,
            ..bambu.clone()
        },
    ] {
        assert!(told(&other).is_empty());
    }
}

/// The kinds of lines `lifted` and the speeds are told on: a line, a long
/// way off another, on each of two layers.
fn two_layers<'a>(first: &'a [ExtrusionPath], second: &'a [ExtrusionPath]) -> [Layer<'a>; 2] {
    let [bottom] = one_layer(&[], &[], first);
    let [top] = one_layer(&[], &[], second);
    [bottom, Layer { z: 0.4, ..top }]
}

/// GCode.cpp `retract`, `retract_lift_enforce`: off a top surface alone, on
/// the first layer alone, or both; gap fill after a top surface does not
/// change where the nozzle has been.
#[test]
fn the_nozzle_lifts_after_the_surfaces_asked_for() {
    let of = |role: Role| {
        [
            line((0.0, 0.0), (20.0, 0.0), role),
            line((60.0, 0.0), (80.0, 0.0), role),
        ]
    };
    let over_a_gap = [
        line((0.0, 0.0), (20.0, 0.0), Role::TopSolidInfill),
        line((20.0, 0.5), (0.0, 0.5), Role::GapFill),
        line((60.0, 0.0), (80.0, 0.0), Role::GapFill),
    ];
    let lifted = |over: LiftOver, second: &[ExtrusionPath]| {
        let settings = PrintSettings {
            lift_over: over,
            ..basic()
        };
        let first = of(Role::BottomSurface);
        let (text, _) = print(&two_layers(&first, second), &settings);
        let (first, second) = text.split_once(";Z:0.400").unwrap();
        [first.contains(" Z0.600"), second.contains(" Z0.800")]
    };
    let (fill, top) = (of(Role::SparseInfill), of(Role::TopSolidInfill));
    let ironed = of(Role::Ironing);
    assert_eq!(lifted(LiftOver::All, &fill), [true, true]);
    assert_eq!(lifted(LiftOver::Bottom, &top), [true, false]);
    assert_eq!(lifted(LiftOver::Top, &fill), [false, false]);
    assert_eq!(lifted(LiftOver::Top, &top), [false, true]);
    assert_eq!(lifted(LiftOver::Top, &ironed), [false, true]);
    assert_eq!(lifted(LiftOver::Top, &over_a_gap), [false, true]);
    assert_eq!(lifted(LiftOver::TopAndBottom, &fill), [true, false]);
    assert_eq!(lifted(LiftOver::TopAndBottom, &top), [true, true]);
}

/// GCodeWriter.cpp `active_travel_speed` and `z_travel_speed`: across, up
/// and down at the first layer's speeds, and at the usual ones above it.
#[test]
fn the_first_layer_is_travelled_at_its_own_speed() {
    let settings = PrintSettings {
        travel_speed: 200.0,
        z_speed: 20.0,
        first_layer_travel_speed: 100.0,
        first_layer_z_speed: 10.0,
        ..basic()
    };
    let lines = [
        line((0.0, 0.0), (20.0, 0.0), Role::SolidInfill),
        line((60.0, 0.0), (80.0, 0.0), Role::SolidInfill),
    ];
    let (text, _) = print(&two_layers(&lines, &lines), &settings);
    let (first, second) = text.split_once(";Z:0.400").unwrap();
    for (layer, up, across) in [
        (first, "G1 Z0.600 F600", "G1 X60.000 Y0.000 F6000"),
        // From the end the first layer came to.
        (second, "G1 Z0.800 F1200", "G1 X20.000 Y0.000 F12000"),
    ] {
        assert!(layer.contains(up), "{layer}");
        assert!(layer.contains(across), "{layer}");
    }
}

/// CoolingBuffer.cpp, `initial_layer_fan_speed` and
/// `internal_bridge_fan_speed`: one speed for all of the first layer, and
/// bridges over fill at their own, below the layer's too.
#[test]
fn the_first_layer_and_bridges_over_fill_have_fan_speeds_of_their_own() {
    let settings = PrintSettings {
        close_fan_the_first_x_layers: 0,
        full_fan_speed_layer: 0,
        fan_min_speed: 80.0,
        fan_max_speed: 80.0,
        reduce_fan_stop_start_freq: true,
        initial_layer_fan_speed: Some(20.0),
        internal_bridge_fan_speed: Some(40.0),
        ironing_fan_speed: Some(60.0),
        ..basic()
    };
    let fill = [
        line((0.0, 0.0), (10.0, 0.0), Role::Ironing),
        line((10.0, 1.0), (0.0, 1.0), Role::InternalBridge),
        line((0.0, 2.0), (10.0, 2.0), Role::SolidInfill),
    ];
    let (text, _) = print(&two_layers(&fill, &fill[1..]), &settings);
    let (first, second) = text.split_once(";Z:0.400").unwrap();
    let fans = |text: &str| -> Vec<f64> {
        (text.lines())
            .filter(|line| line.starts_with("M106 S"))
            .filter_map(|line| word(line, 'S'))
            .collect()
    };
    // 20 % all along; then 80 %, 40 % for the bridge and 80 % again.
    assert_eq!(fans(first), [51.0, 204.0]);
    // Off at the end.
    assert_eq!(fans(second), [102.0, 204.0, 0.0]);
}

#[test]
fn each_objects_brim_is_laid_with_its_own_share() {
    let brim = |x: f64| ExtrusionLoop {
        role: Role::Brim,
        ..wall(x - 1.0, -1.0, 12.0, 0)
    };
    let around = [brim(0.0), brim(30.0)];
    // A stretch cut out by the wall it lies nearest, laid with supports.
    let stretch = [line((29.5, 2.0), (29.5, 8.0), Role::Brim)];
    let layer = Layer {
        around: &around,
        support: &stretch,
        ..one_layer(&[], &[], &[])[0]
    };
    // How much filament is fed for each mm, by the half of the bed.
    let fed = |settings: &PrintSettings| -> [f64; 2] {
        let (text, _) = print(&[layer], settings);
        let (mut x, mut y) = (0.0, 0.0);
        let mut most = [0.0f64; 2];
        for line in moves(&text) {
            let (to_x, to_y) = (word(line, 'X').unwrap_or(x), word(line, 'Y').unwrap_or(y));
            let long = f64::hypot(to_x - x, to_y - y);
            if let Some(feed) = word(line, 'E').filter(|feed| *feed > 0.0)
                && long > 1.0
            {
                let half = &mut most[usize::from(to_x > 20.0)];
                *half = half.max(feed / long);
            }
            (x, y) = (to_x, to_y);
        }
        most
    };
    let mut settings = basic();
    settings.plate.labels = vec![copy_at("a", 0, 1, 0.0), copy_at("b", 1, 2, 30.0)];
    let alike = fed(&settings);
    assert!(
        alike[0] > 0.0 && (alike[1] / alike[0] - 1.0).abs() < 1e-2,
        "{alike:?}"
    );
    settings.plate.brim_flow = vec![1.0, 0.5];
    let own = fed(&settings);
    assert!((own[0] / alike[0] - 1.0).abs() < 1e-2, "{own:?}");
    assert!((own[1] / alike[1] - 0.5).abs() < 1e-2, "{own:?}");
}

#[test]
fn waves_go_down_before_the_walls_that_hold_on_to_them() {
    let loops = [wall(0.0, 0.0, 10.0, 0)];
    let bridge = |part: u32, y: f64| ExtrusionPath {
        part,
        ..line((1.0, y), (9.0, y), Role::BridgeInfill)
    };
    let kept = ExtrusionPath::KEPT_WAY;
    let paths = [
        bridge(1 | kept, 2.0),
        bridge(1 | kept | ExtrusionPath::WAVES, 5.0),
    ];
    let settings = PrintSettings {
        bridge_speed: 40.0,
        wave_bridge_speed: FloatOrPercent::Percent(20.0),
        slow_down_layer_time: 0.0,
        ..PrintSettings::default()
    };
    let layers = [
        one_layer(&loops, &[0..1], &[])[0],
        Layer {
            z: 0.4,
            ..one_layer(&loops, &[0..1], &paths)[0]
        },
    ];
    let (text, _) = print(&layers, &settings);
    let upper = &text[text.rfind(";LAYER_CHANGE").unwrap()..];
    let at = |wanted: &str| {
        (upper.lines().position(|line| line.starts_with(wanted)))
            .unwrap_or_else(|| panic!("no {wanted} in {upper}"))
    };
    let (waves, outer, lines) = (
        at("G1 X9.000 Y5.000 E"),
        at(";TYPE:Outer wall"),
        at("G1 X9.000 Y2.000 E"),
    );
    assert!(waves < outer && outer < lines, "{waves} {outer} {lines}");
    let feed = |line: usize| {
        upper
            .lines()
            .nth(line)
            .unwrap()
            .split(" F")
            .nth(1)
            .map(str::to_owned)
    };
    assert_eq!(feed(waves).as_deref(), Some("480"));
    assert_eq!(feed(lines).as_deref(), Some("2400"));
}

#[test]
fn an_outer_wall_has_the_lower_acceleration_where_it_slows_for_an_overhang() {
    let settings = |ramp: Option<f64>| PrintSettings {
        default_acceleration: 10000.0,
        outer_wall_acceleration: 5000.0,
        overhang_ramp: ramp.map(|acceleration| crate::OverhangRamp {
            acceleration,
            corner: 9.0,
        }),
        ..overhanging()
    };
    let plain = wall_over_a_smaller_plate(&settings(None), true);
    let ramped = wall_over_a_smaller_plate(&settings(Some(1000.0)), true);
    // What it is laid at, and how long that is; the end of a cut move lies
    // on it.
    let laid = |text: &str| {
        let (mut acceleration, mut at, mut found) = (0.0, (0.0, 0.0), Vec::new());
        for line in text.lines() {
            if let Some(set) = word(line, 'S').filter(|_| line.starts_with("M204")) {
                acceleration = set;
            } else if line.starts_with("G1 ")
                && let (Some(x), Some(y)) = (word(line, 'X'), word(line, 'Y'))
            {
                let feed = word(line, 'E').unwrap_or(0.0);
                if feed > 0.0 {
                    found.push((acceleration, (x - at.0).hypot(y - at.1), feed));
                }
                at = (x, y);
            }
        }
        found
    };
    let sum = |found: &[(f64, f64, f64)], of: Option<f64>| {
        (found.iter())
            .filter(|one| of.is_none_or(|of| of == one.0))
            .fold((0.0, 0.0), |sum, one| (sum.0 + one.1, sum.1 + one.2))
    };
    // What follows finds the acceleration the wall leaves without it.
    let last = |text: &str| {
        text.lines()
            .rfind(|line| line.starts_with("M204"))
            .map(str::to_owned)
    };
    assert!(
        last(&ramped).is_some_and(|line| line.contains("5000")),
        "{ramped}"
    );
    let (plain, ramped) = (laid(&plain), laid(&ramped));
    assert_eq!(sum(&plain, Some(1000.0)), (0.0, 0.0));
    let (all, of_old) = (sum(&ramped, None), sum(&plain, None));
    assert!((all.0 - of_old.0).abs() < 0.01 && (all.1 - of_old.1).abs() < 1e-3);
    // Some of it, and not all.
    let low = sum(&ramped, Some(1000.0)).0;
    assert!(low > 2.0 && low < 0.9 * all.0, "{low} of {}", all.0);
    // It has no other where nothing slows it.
    assert_eq!(
        wall_over_a_smaller_plate(&settings(Some(1000.0)), false),
        wall_over_a_smaller_plate(&settings(None), false)
    );
}

#[test]
fn a_print_says_what_each_filament_went_into() {
    // Two filaments: a wall of each, a support of the first, and the
    // tower's lines on the second, which is also flushed by the change
    // G-code.
    let line = |y: f64, length: f64, role| {
        let mut loops = wall(0.0, y, length, 0);
        loops.role = role;
        loops
    };
    let first = [
        line(0.0, 10.0, Role::ExternalPerimeter),
        line(20.0, 5.0, Role::Support),
    ];
    let second = [
        line(0.0, 10.0, Role::ExternalPerimeter),
        line(40.0, 7.0, Role::PrimeTower),
    ];
    let layers = [
        one_layer(&first, &[0..2], &[])[0],
        Layer {
            z: 0.4,
            filament: 1,
            ..one_layer(&second, &[0..2], &[])[0]
        },
    ];
    let settings = PrintSettings {
        tools: 1,
        nozzle_volume: 0.0,
        change_filament_gcode: Some(
            "T{next_extruder}\n; FLUSH_START\nG1 E10 F300\n; FLUSH_END".into(),
        ),
        ..basic()
    };
    let summary = write_tools(&mut Vec::new(), &layers, &[settings.clone(), settings]).unwrap();
    let [one, two] = summary.filaments[..] else {
        panic!("{:?}", summary.filaments);
    };
    // The lines are alike in width and height, so their volumes go by
    // their lengths: 40 mm of wall, 20 of support, 28 of tower.
    let near = |found: f64, expected: f64| (found - expected).abs() < 1e-3 * expected.max(1.0);
    assert!(near(one.support, one.total / 3.0), "{one:?}");
    assert_eq!((one.tower, one.flushed), (0.0, 0.0));
    let flushed = 10.0 * PI * (basic().filament_diameter / 2.0).powi(2);
    assert!(near(two.flushed, flushed), "{two:?}");
    assert!(
        near(two.tower, (two.total - two.flushed) * 28.0 / 68.0),
        "{two:?}"
    );
    assert_eq!(two.support, 0.0);
    // And together what the file says it uses.
    let all = one.total + two.total;
    assert!(near(all, summary.filament_mm3 + summary.templates_mm3));
}

/// Every mark of a figure known only at the end is found in one go, one
/// that begins as another does and one that nothing is known by included.
#[test]
fn late_marks_are_found_in_one_go() {
    let figures = [
        ("print_time_day", "1".to_owned()),
        ("print_time", "1d2h".to_owned()),
        ("total_weight", "3.50".to_owned()),
    ];
    let text = "M117 @_LATE_print_time@ @_LATE_print_time_day@\n\
                ; @_LATE_@_LATE_total_weight@ @_LATE_print_time_@ @_LATE_none@ @_LATE_print_time@";
    let found = late_marks(text.as_bytes(), &figures);
    let places = |name: &str| {
        let mark = late_mark(name);
        (text.match_indices(&mark))
            .map(|(at, _)| (at, at + mark.len()))
            .collect::<Vec<_>>()
    };
    let mut looked_for: Vec<(usize, usize, String)> = (figures.iter())
        .flat_map(|(name, value)| {
            (places(name).into_iter()).map(move |(from, to)| (from, to, value.clone()))
        })
        .collect();
    looked_for.sort();
    assert_eq!(found, looked_for);
    assert_eq!(found.len(), 4);
}

/// Object by object, a start G-code that asks which tools are in use has
/// heated those of the later objects too (aceRage/EdgeSlicer#1784).
#[test]
fn tools_only_later_objects_use_are_off_until_their_turn() {
    const CHANGE: &str = "T{next_extruder}\nM109 S{new_filament_temp}";
    const START: &str = "{if is_extruder_used[1]}M104 S200 T1{endif}\nT0";
    // The layers' filaments, two to a copy; what is switched off ahead of
    // the first object.
    let off = |filaments: [usize; 4], set: &dyn Fn(&mut PrintSettings)| -> Vec<String> {
        let loops = [wall(0.0, 0.0, 10.0, 0)];
        let layers: Vec<Layer<'_>> = (filaments.iter().enumerate())
            .map(|(at, filament)| Layer {
                z: 0.2 * (at % 2 + 1) as f64,
                filament: *filament,
                loops: &loops,
                islands: std::slice::from_ref(&(0..1)),
                ..one_layer(&[], &[], &[])[0]
            })
            .collect();
        let settings = two_tools(Some(CHANGE)).map(|mut own| {
            own.machine_start_gcode = Some(START.into());
            own.plate.labels = (0..2)
                .map(|at| copy_at("a", at, at as u32 + 1, 60.0 * at as f64))
                .collect();
            own.plate.by_object = (0..2)
                .map(|copy| ObjectRun {
                    copy,
                    entries: copy * 2..(copy + 1) * 2,
                    tower: None,
                    nozzles: Vec::new(),
                })
                .collect();
            set(&mut own);
            own
        });
        let mut out = Vec::new();
        write_tools(&mut out, &layers, &settings).unwrap();
        let text = String::from_utf8(out).unwrap();
        (text.lines())
            .take_while(|line| !line.starts_with(";LAYER_CHANGE"))
            .filter(|line| line.starts_with("M104 S0 "))
            .map(str::to_owned)
            .collect()
    };
    let cold = ["M104 S0 T1 ; set nozzle temperature"];
    assert_eq!(off([0, 0, 1, 1], &|_| {}), cold);
    assert_eq!(off([0, 0, 0, 1], &|_| {}), cold);
    // Waited for after the change, whatever the printer's own G-code does.
    assert_eq!(
        off([0, 0, 1, 1], &|own| {
            own.change_filament_gcode = None;
            own.tool_change_temperature_wait = true;
        }),
        cold
    );
    let none = Vec::<String>::new();
    // The first object prints with it too.
    assert_eq!(off([0, 1, 0, 1], &|_| {}), none);
    let unless: [&dyn Fn(&mut PrintSettings); 5] = [
        // Nothing has heated it, nothing would wait for it, one nozzle
        // for both, a head picked at the change.
        &|own| own.machine_start_gcode = Some("T0".into()),
        &|own| own.change_filament_gcode = Some("T{next_extruder}".into()),
        &|own| own.single_nozzle = true,
        &|own| own.any_head = true,
        // Both filaments on one heater.
        &|own| {
            (own.variables).set_list("physical_extruder_map", vec![Value::Int(0), Value::Int(0)]);
        },
    ];
    for (at, set) in unless.into_iter().enumerate() {
        assert_eq!(off([0, 0, 1, 1], set), none, "{at}");
    }
}
