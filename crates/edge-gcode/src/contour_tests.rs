//! Lines contoured in height, as the writer lays them (`contour.rs`).

// A list holding one island reads as `&[0..1]`, which is what is meant.
#![allow(clippy::single_range_in_vec_init)]

use std::sync::Arc;

use edge_contour::{LayerProfiles, Profile};

use super::*;

fn mm(x: f64, y: f64) -> Point2 {
    Point2::from_mm(x, y)
}

fn settings() -> PrintSettings {
    PrintSettings {
        seam: Seam::Nearest,
        seam_gap: 0.0,
        lift: Lift::Normal,
        z_hop: 0.0,
        wipe: true,
        wipe_distance: 1.0,
        retraction_length: 0.8,
        retraction_minimum_travel: 0.5,
        slow_down_for_layer_cooling: false,
        outer_wall_speed: 60.0,
        inner_wall_speed: 80.0,
        top_surface_speed: 100.0,
        initial_layer_speed: 20.0,
        filament_max_volumetric_speed: 0.0,
        enable_overhang_speed: false,
        detect_overhang_wall: false,
        overhang_fan: None,
        small_perimeter_threshold: 0.0,
        ..PrintSettings::default()
    }
}

/// A top surface line 4 mm along x at y = 0, its heights from 0.1 mm
/// below the layer's top at x = 0 up to it at x = 4, in points 0.5 mm
/// apart; and a wall square round it, 0.05 mm below the top all round.
fn contoured() -> (ExtrusionPath, Arc<Profile>, ExtrusionLoop, Arc<Profile>) {
    let points: Vec<Point2> = (0..=8).map(|i| mm(0.5 * i as f64, 0.0)).collect();
    let heights: Vec<f32> = (0..=8).map(|i| (-0.1 + 0.0125 * i as f64) as f32).collect();
    let path = ExtrusionPath {
        points: points.clone(),
        role: Role::TopSolidInfill,
        flow: Flow::new(0.42, 0.2, 0.4).unwrap(),
        in_turn: false,
        part: 1,
    };
    let corners = vec![mm(-2.0, -2.0), mm(6.0, -2.0), mm(6.0, 2.0), mm(-2.0, 2.0)];
    let mut round = corners.clone();
    round.push(corners[0]);
    let wall = ExtrusionLoop {
        starts: None,
        polygon: edge_geom::Polygon { points: corners },
        role: Role::ExternalPerimeter,
        is_hole: false,
        depth: 0,
        flow: Flow::new(0.45, 0.2, 0.4).unwrap(),
        widths: Vec::new(),
        clockwise: false,
        circle_compensation: false,
        no_seam_gap: false,
        brick: Default::default(),
    };
    let wall_heights = vec![-0.05; round.len()];
    (
        path,
        Arc::new(Profile::new(points, heights)),
        wall,
        Arc::new(Profile::new(round, wall_heights)),
    )
}

/// Two layers, the second's line and wall contoured.
fn written(settings: &PrintSettings, speed_scaling: bool) -> String {
    let settings = &PrintSettings {
        contour_speed: speed_scaling,
        ..settings.clone()
    };
    let (path, heights, wall, wall_heights) = contoured();
    let paths = [path];
    let loops = [wall];
    let islands = [0..1];
    let layer = |z: f64| Layer {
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
        islands: &islands,
        paths: &paths,
        shelter: &[],
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let flat = LayerProfiles::default();
    let profiles = LayerProfiles {
        loops: vec![Some(wall_heights)],
        paths: vec![Some(heights)],
    };
    let mut out = Vec::new();
    write_contoured(
        &mut out,
        &[layer(0.2), layer(0.4)],
        &[],
        &SeamScene::default(),
        &Contours {
            layers: &[&flat, &profiles],
        },
        std::slice::from_ref(settings),
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

fn word(line: &str, word: char) -> Option<f64> {
    line.split(';')
        .next()?
        .split(' ')
        .find_map(|part| part.strip_prefix(word)?.parse().ok())
}

/// The moves of the layer at 0.4 mm of one feature: (x, y, z said, E, F in force).
fn moves(text: &str, feature: &str) -> Vec<(f64, f64, Option<f64>, f64, f64)> {
    let mut on = false;
    let mut kind = "";
    let mut feed = 0.0;
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(z) = line.strip_prefix(";Z:") {
            on = z == "0.400";
        }
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = if name == feature { feature } else { "" };
        }
        if let Some(f) = word(line, 'F') {
            feed = f;
        }
        if on
            && kind == feature
            && line.starts_with("G1 X")
            && let Some(e) = word(line, 'E').filter(|e| *e > 0.0)
        {
            out.push((
                word(line, 'X').unwrap(),
                word(line, 'Y').unwrap(),
                word(line, 'Z'),
                e,
                feed,
            ));
        }
    }
    out
}

#[test]
fn every_move_of_a_contoured_line_says_its_height_and_lays_as_much_as_it_is_tall() {
    let text = written(&settings(), false);
    let top = moves(&text, "Top surface");
    assert_eq!(top.len(), 8, "{text}");
    let flow = Flow::new(0.42, 0.2, 0.4).unwrap();
    let area = PI * (1.75f64 / 2.0).powi(2);
    let mut x0: Option<f64> = None;
    for &(x, _, z, e, _) in &top {
        // The line may be laid either way: its height goes by where it is.
        let wanted = 0.4 - 0.1 + 0.0125 * x / 0.5;
        assert!((z.unwrap() - wanted).abs() < 6e-4, "{x}: {z:?}");
        if let Some(from) = x0 {
            let mean = 0.5 * ((-0.1 + 0.025 * from) + (-0.1 + 0.025 * x));
            let per_mm = flow.mm3_per_mm() * (0.2 + mean) / 0.2 / area;
            assert!((e / 0.5 - per_mm).abs() < 2e-4, "{x}: {e}");
        }
        x0 = Some(x);
    }
    // The wall all round 0.05 below the top, and no scarf or arc.
    let wall = moves(&text, "Outer wall");
    assert!(!wall.is_empty());
    assert!(
        wall.iter().all(|&(_, _, z, ..)| z == Some(0.35)),
        "{wall:?}"
    );
    assert!(!text.contains("\nG2 ") && !text.contains("\nG3 "));
    // The first layer is flat.
    let first = text.split(";Z:0.400").next().unwrap();
    assert!(!first.lines().any(|line| line.starts_with("G1 X")
        && line.contains(" Z")
        && line.contains(" E")
        && !line.contains("E-")));
}

#[test]
fn a_thinner_move_goes_slower_with_speed_scaling() {
    let text = written(&settings(), true);
    let top = moves(&text, "Top surface");
    // 100 mm/s at the layer's height; at 0.1 mm below it on a 0.2 mm
    // layer about half that, coming up in steps of 5 % as the line does.
    let slowest = top.iter().map(|m| m.4).fold(f64::MAX, f64::min);
    let fastest = top.iter().map(|m| m.4).fold(0.0, f64::max);
    assert!(
        slowest < 0.6 * 6000.0 && slowest > 0.5 * 6000.0,
        "{slowest}"
    );
    assert!(fastest <= 6000.0 && fastest > 0.9 * 6000.0, "{fastest}");
    // Flat, the line goes at its own speed.
    let plain = moves(&written(&settings(), false), "Top surface");
    assert!(plain.iter().all(|m| m.4 == 6000.0), "{plain:?}");
}

#[test]
fn a_layer_slowed_to_cool_keeps_a_thinner_move_as_much_slower() {
    let free = moves(&written(&settings(), true), "Top surface");
    let cooled = PrintSettings {
        slow_down_for_layer_cooling: true,
        slow_down_layer_time: 4.0,
        slow_down_min_speed: 2.0,
        ..settings()
    };
    let slowed = moves(&written(&cooled, true), "Top surface");
    let shares: Vec<f64> = free.iter().zip(&slowed).map(|(f, s)| s.4 / f.4).collect();
    let (least, most) = (shares.iter()).fold((f64::MAX, 0.0_f64), |(least, most), share| {
        (least.min(*share), most.max(*share))
    });
    assert!(shares.len() == free.len() && free.len() > 4);
    assert!(most < 0.5 && most - least < 0.01, "{shares:?}");
}

#[test]
fn a_wipe_over_a_contoured_line_keeps_to_its_heights() {
    let text = written(&settings(), false);
    let mut in_wipe = false;
    let mut seen = 0;
    // From the second layer's first line on: the wipe at the change of
    // layer is the first layer's, flat.
    let mut layer = "";
    for line in text.lines() {
        if line.strip_prefix(";Z:") == Some("0.400") {
            layer = "changed";
        }
        if layer == "changed"
            && line.starts_with("G1 X")
            && word(line, 'E').is_some_and(|e| e > 0.0)
        {
            layer = "second";
        }
        match line {
            ";WIPE_START" => in_wipe = true,
            ";WIPE_END" => in_wipe = false,
            _ if in_wipe && layer == "second" && line.starts_with("G1 X") => {
                let (x, y) = (word(line, 'X').unwrap(), word(line, 'Y').unwrap());
                let z = word(line, 'Z').unwrap_or_else(|| {
                    panic!("a wipe over a contoured line says its height: {line}\n{text}")
                });
                if y.abs() < 1e-6 && (0.0..=4.0).contains(&x) {
                    assert!((z - (0.3 + 0.025 * x)).abs() < 6e-4, "{line}");
                } else {
                    assert!((z - 0.35).abs() < 6e-4, "{line}");
                }
                seen += 1;
            }
            _ => {}
        }
    }
    assert!(seen > 0, "{text}");
}

#[test]
fn without_contours_the_writer_lays_what_it_always_has() {
    let (path, _, wall, _) = contoured();
    let paths = [path];
    let loops = [wall];
    let islands = [0..1];
    let layer = |z: f64| Layer {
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
        islands: &islands,
        paths: &paths,
        shelter: &[],
        below: &[],
        held_by: None,
        slabs: false,
        hanging: &[],
        outline: &[],
        landing: None,
    };
    let settings = settings();
    let mut plain = Vec::new();
    write(&mut plain, &[layer(0.2), layer(0.4)], &settings).unwrap();
    let flat = LayerProfiles::default();
    let mut empty = Vec::new();
    write_contoured(
        &mut empty,
        &[layer(0.2), layer(0.4)],
        &[],
        &SeamScene::default(),
        &Contours {
            layers: &[&flat, &flat],
        },
        std::slice::from_ref(&settings),
    )
    .unwrap();
    assert_eq!(plain, empty);
}

#[test]
fn a_contoured_line_keeps_to_the_flow_fitted_to_it() {
    // The most the filament melts, given for every line or by the line's
    // height and width, holds a line sped up where it is thinner alike.
    let capped = written(
        &PrintSettings {
            filament_max_volumetric_speed: 3.0,
            ..settings()
        },
        true,
    );
    let fitted = written(
        &PrintSettings {
            volumetric_fit: Some([0.0, 0.0, 0.0, 0.0, 0.0, 3.0]),
            ..settings()
        },
        true,
    );
    assert_ne!(capped, written(&settings(), true));
    assert_eq!(fitted, capped);
}

/// The second layer's line as three of a curved top's, from 1 mm under the
/// layer's top up to it, the last two end to end.
fn curved(settings: &PrintSettings) -> String {
    let lines = [
        [(0.0, 0.0), (4.0, 0.0)],
        [(4.0, 3.0), (2.0, 3.0)],
        [(2.0, 3.0), (0.0, 3.0)],
    ];
    let of = |line: &[(f64, f64); 2]| ExtrusionPath {
        points: line.iter().map(|(x, y)| mm(*x, *y)).collect(),
        role: Role::SolidInfill,
        flow: Flow::new(0.42, 0.2, 0.4).unwrap(),
        in_turn: line[0].1 > 0.0,
        part: 1 | ExtrusionPath::KEPT_WAY,
    };
    let paths: Vec<ExtrusionPath> = lines.iter().map(of).collect();
    let height = |x: f64| (0.25 * x - 1.0) as f32;
    let profiles = LayerProfiles {
        loops: Vec::new(),
        paths: (paths.iter().enumerate())
            .map(|(index, path)| {
                let x = |p: &Point2| edge_geom::unscaled(p.x);
                let own = edge_contour::Curved {
                    flow: path
                        .points
                        .iter()
                        .map(|p| if x(p) < 3.0 { 2.0 } else { 1.0 })
                        .collect(),
                    safe: 1.0,
                    speed: 40.0,
                    wipe_speed: 30.0,
                    last: index + 1 == lines.len(),
                    comment: if index == 0 {
                        "; the block begins\n".to_owned()
                    } else {
                        String::new()
                    },
                };
                let heights = path.points.iter().map(|p| height(x(p))).collect();
                Some(Arc::new(Profile::curved(path.points.clone(), heights, own)))
            })
            .collect(),
    };
    let first = [of(&lines[0])];
    let (low, high) = (
        Layer {
            paths: &first,
            ..Layer::empty(0.2, 0.2)
        },
        Layer {
            paths: &paths,
            ..Layer::empty(2.0, 0.2)
        },
    );
    let flat = LayerProfiles::default();
    let mut out = Vec::new();
    write_contoured(
        &mut out,
        &[low, high],
        &[],
        &SeamScene::default(),
        &Contours {
            layers: &[&flat, &profiles],
        },
        std::slice::from_ref(settings),
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

/// Over a curved top every way goes straight up, across at one height clear
/// of it all, and straight down; and after the last line up again.
#[test]
fn a_curved_tops_lines_are_come_to_from_above() {
    for hop in [Lift::Normal, Lift::Slope, Lift::Spiral] {
        let settings = PrintSettings {
            lift: hop,
            z_hop: 0.4,
            internal_solid_infill_speed: 200.0,
            ..settings()
        };
        let text = curved(&settings);
        let block = &text[text.find("; the block begins").unwrap()..];
        let moves: Vec<&str> = (block.lines())
            .filter(|line| {
                line.starts_with("G1 X")
                    || line.starts_with("G1 Z")
                    || line.starts_with("G2")
                    || line.starts_with("G3")
            })
            .collect();
        let words = |line: &str| {
            (
                word(line, 'X'),
                word(line, 'Y'),
                word(line, 'Z'),
                word(line, 'E').is_some_and(|e| e > 0.0),
            )
        };
        let gone: Vec<_> = moves.iter().map(|line| words(line)).collect();
        // Up, across to the first line and down to 1 mm under the top.
        let at = gone.iter().position(|to| to.3).unwrap();
        assert_eq!(gone[at - 3].2, Some(3.0), "{hop:?} {moves:?}");
        assert_eq!((gone[at - 2].2, gone[at - 2].0.is_some()), (None, true));
        assert_eq!((gone[at - 1].0, gone[at - 1].2), (None, Some(1.0)));
        assert_eq!(gone[at].2, Some(2.0));
        // The wipe goes back down the line at its heights, at 30 mm/s.
        assert_eq!((gone[at + 1].0, gone[at + 1].2), (Some(3.0), Some(1.75)));
        assert!(block.contains("G1 F1800"));
        assert_eq!(gone[at + 2], (None, None, Some(3.0), false));
        assert_eq!(gone[at + 3], (Some(4.0), Some(3.0), None, false));
        assert_eq!(gone[at + 4], (None, None, Some(2.0), false));
        // Two lines end to end are one motion.
        assert_eq!(gone[at + 5], (Some(2.0), Some(3.0), Some(1.5), true));
        assert_eq!(gone[at + 6], (Some(0.0), Some(3.0), Some(1.0), true));
        // Back along the last line, and straight up off it.
        assert_eq!(gone[at + 7], (Some(1.0), Some(3.0), Some(1.25), false));
        assert_eq!(gone[at + 8], (None, None, Some(3.0), false));
        // No faster than the cap, whatever the fill's speed.
        let fastest = (block.lines())
            .filter(|line| word(line, 'E').is_some_and(|e| e > 0.0))
            .filter_map(|line| word(line, 'F'))
            .fold(0.0, f64::max);
        assert_eq!(fastest, 2400.0);
    }
}

#[test]
fn a_curved_tops_line_lays_the_share_it_is_given() {
    let text = curved(&settings());
    let block = &text[text.find("; the block begins").unwrap()..];
    let fed: Vec<f64> = (block.lines())
        .filter(|line| line.starts_with("G1 X"))
        .filter_map(|line| word(line, 'E').filter(|e| *e > 0.0))
        .collect();
    // 4 mm at one and a half times on average, 2 mm at the same, 2 at two.
    let whole = Flow::new(0.42, 0.2, 0.4).unwrap().mm3_per_mm()
        / (std::f64::consts::PI * 0.25 * 1.75 * 1.75);
    for (fed, meant) in fed.iter().zip([4.0 * 1.5, 2.0 * 1.5, 2.0 * 2.0]) {
        assert!(
            (fed - meant * whole).abs() < 2e-5,
            "{fed} {}",
            meant * whole
        );
    }
    assert_eq!(fed.len(), 3);
}
