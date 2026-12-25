//! A brim lies against the part as it is printed, not as it is modelled:
//! `xy_contour_compensation` and `xy_hole_compensation` move the part's
//! edge, and the brim with it.

use edge_config::Settings;
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

/// How far the nearest lines of the brim are from the outer walls beside
/// them, along the middle of a block 20 mm across with a square hole of 12
/// through it: outside, and inside the hole.
fn gaps(contour: &str, hole: &str) -> [f64; 2] {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frame.stl");
    // Four bars that share a corner's whole side.
    let bars = [
        cuboid([0.0, 0.0, 0.0], [20.0, 4.0, 1.0]),
        cuboid([0.0, 16.0, 0.0], [20.0, 20.0, 1.0]),
        cuboid([0.0, 3.0, 0.0], [4.0, 17.0, 1.0]),
        cuboid([16.0, 3.0, 0.0], [20.0, 17.0, 1.0]),
    ];
    let mesh = Mesh::from_triangle_soup(bars.into_iter().flatten());
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let model = Model::open(&path).unwrap();
    let over = Overrides {
        settings: Settings::from_json(&format!(
            r#"{{"brim_type": "outer_and_inner", "brim_width": "3",
                "xy_contour_compensation": "{contour}", "xy_hole_compensation": "{hole}"}}"#
        ))
        .unwrap(),
        ..Overrides::default()
    };
    let place = model.place(None).unwrap();
    let job = edge_engine::prepare(place, &Chosen::default(), &over).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    // The lines of the first layer's walls and brim.
    let (mut layer, mut kind, mut at) = (0, String::new(), [0.0; 2]);
    let (mut walls, mut brim) = (Vec::new(), Vec::new());
    for line in std::str::from_utf8(&gcode.text).unwrap().lines() {
        layer += usize::from(line.starts_with(";LAYER_CHANGE"));
        if let Some(name) = line.strip_prefix(";TYPE:") {
            kind = name.to_owned();
        }
        if !line.starts_with("G1 ") || layer > 1 {
            continue;
        }
        let word = |letter| {
            let words = line.split_whitespace();
            let mut words = words.filter_map(|word| word.strip_prefix(letter));
            words
                .next()
                .map(|value: &str| value.parse::<f64>().unwrap())
        };
        let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
        if word('E').is_some_and(|amount| amount > 0.0) {
            match kind.as_str() {
                "Outer wall" => walls.push((at, to)),
                "Brim" => brim.push((at, to)),
                _ => {}
            }
        }
        at = to;
    }
    // Where they cross the middle of the frame, left of it.
    let middle = [0, 1].map(|axis| {
        let ends = || walls.iter().flat_map(|(from, to)| [from[axis], to[axis]]);
        (ends().fold(f64::MAX, f64::min) + ends().fold(f64::MIN, f64::max)) / 2.0
    });
    let crossing = |lines: &[([f64; 2], [f64; 2])]| -> Vec<f64> {
        (lines.iter())
            .filter(|(from, to)| {
                (from[1] - middle[1]) * (to[1] - middle[1]) < 0.0 && to[0] < middle[0]
            })
            .map(|(_, to)| to[0])
            .collect()
    };
    let (walls, brim) = (crossing(&walls), crossing(&brim));
    let [outside, inside] =
        [f64::min, f64::max].map(|of| walls.iter().copied().reduce(of).unwrap());
    let nearest = |wall: f64, left: bool| {
        (brim.iter().filter(|line| (**line < wall) == left))
            .map(|line| (line - wall).abs())
            .fold(f64::INFINITY, f64::min)
    };
    [nearest(outside, true), nearest(inside, false)]
}

#[test]
fn a_brim_keeps_to_the_part_as_it_is_printed() {
    let as_modelled = gaps("0", "0");
    assert!(
        as_modelled.iter().all(|gap| (0.3..1.0).contains(gap)),
        "{as_modelled:?}"
    );
    for (contour, hole) in [("-0.5", "0"), ("0.3", "0"), ("0", "0.4"), ("-0.2", "-0.3")] {
        let resized = gaps(contour, hole);
        for (resized, modelled) in resized.iter().zip(&as_modelled) {
            assert!(
                (resized - modelled).abs() < 0.03,
                "{contour} {hole}: {resized} {modelled}"
            );
        }
    }
}
