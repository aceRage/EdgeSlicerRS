//! Arrangements checked for what must hold whatever the objective does:
//! nothing nearer anything else than the spacing, nothing off the bed,
//! what does not fit on the next bed, the same answer every time.

use std::time::Instant;

use edge_arrange::{
    Ground, Params, Piece, arrange, shrunk_bed, update_arrange_params,
    update_selected_items_inflation, update_unselected_items_inflation,
};
use edge_geom::{Point2, Polygon, scaled};

const BED: [f64; 4] = [0.0, 0.0, 270.0, 270.0];

fn rect(x: f64, y: f64, w: f64, h: f64) -> Polygon {
    Polygon {
        points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
    }
}

fn disc(x: f64, y: f64, r: f64) -> Polygon {
    Polygon {
        points: (0..24)
            .map(|k| {
                let a = f64::from(k) * std::f64::consts::TAU / 24.0;
                Point2::from_mm(x + r * a.cos(), y + r * a.sin())
            })
            .collect(),
    }
}

fn piece(outline: Polygon, name: &str) -> Piece {
    Piece {
        outline,
        brim_width: 1.0,
        filaments: vec![1],
        height: 10.0,
        name: name.to_owned(),
        ..Piece::default()
    }
}

/// Arranges as the reference's job does: the parameters, the growth of
/// each item, then the arrangement on the shrunk bed.
fn run(items: &mut [Piece], fixed: &mut [Piece], mut params: Params) -> [i64; 4] {
    update_arrange_params(&mut params, 0.0, items);
    let bed = shrunk_bed(BED, &params);
    update_selected_items_inflation(items, bed, &mut params);
    update_unselected_items_inflation(fixed, &params);
    arrange(items, fixed, bed, &params);
    bed
}

fn segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt()
}

fn inside(poly: &Polygon, p: Point2) -> bool {
    let pts = &poly.points;
    (0..pts.len()).all(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        i128::from(b.x - a.x) * i128::from(p.y - a.y)
            - i128::from(b.y - a.y) * i128::from(p.x - a.x)
            >= 0
    })
}

/// The gap between two convex outlines, in mm; 0 when they overlap.
fn gap(a: &Polygon, b: &Polygon) -> f64 {
    if a.points.iter().any(|p| inside(b, *p)) || b.points.iter().any(|p| inside(a, *p)) {
        return 0.0;
    }
    let mut least = f64::MAX;
    for (u, v) in [(a, b), (b, a)] {
        for p in &u.points {
            for i in 0..v.points.len() {
                let (s, t) = (v.points[i], v.points[(i + 1) % v.points.len()]);
                least = least.min(segment_distance(*p, s, t));
            }
        }
    }
    least / 1e6
}

fn check(items: &[Piece], bed: [i64; 4], spacing: f64) {
    for (i, a) in items.iter().enumerate() {
        if a.bed < 0 {
            continue;
        }
        let shape = a.transformed();
        for p in &shape.points {
            assert!(
                p.x >= bed[0] && p.x <= bed[2] && p.y >= bed[1] && p.y <= bed[3],
                "{} is off the bed at {p:?}",
                a.name
            );
        }
        for b in &items[i + 1..] {
            if b.bed != a.bed {
                continue;
            }
            let g = gap(&shape, &b.transformed());
            assert!(
                g >= spacing - 1e-3,
                "{} and {} are {g} mm apart",
                a.name,
                b.name
            );
        }
    }
}

#[test]
fn cubes_of_one_size_are_spaced_on_the_bed() {
    let mut items: Vec<Piece> = (0..9)
        .map(|k| {
            piece(
                rect(f64::from(k) * 3.0, 0.0, 20.0, 20.0),
                &format!("cube{k}"),
            )
        })
        .collect();
    let bed = run(&mut items, &mut [], Params::default());
    assert!(items.iter().all(|p| p.bed == 0));
    // Auto spacing: a millimetre round each.
    check(&items, bed, 2.0);
    // The pile is in the middle of the bed.
    let shapes: Vec<Point2> = items.iter().flat_map(|p| p.transformed().points).collect();
    let (x0, x1) = (
        shapes.iter().map(|p| p.x).min().unwrap(),
        shapes.iter().map(|p| p.x).max().unwrap(),
    );
    let middle = (x0 + x1) as f64 / 2.0 / 1e6;
    assert!((middle - 135.0).abs() < 2.0, "{middle}");
}

#[test]
fn a_spacing_given_is_kept() {
    let mut items: Vec<Piece> = (0..6)
        .map(|k| {
            piece(
                rect(0.0, 0.0, 15.0 + f64::from(k) * 5.0, 30.0),
                &format!("p{k}"),
            )
        })
        .collect();
    let params = Params {
        min_obj_distance: scaled(12.0),
        ..Params::default()
    };
    let bed = run(&mut items, &mut [], params);
    check(&items, bed, 12.0);
}

#[test]
fn what_one_bed_cannot_hold_goes_to_the_next() {
    let mut items: Vec<Piece> = (0..12)
        .map(|k| piece(rect(0.0, 0.0, 80.0, 80.0), &format!("big{k}")))
        .collect();
    let bed = run(&mut items, &mut [], Params::default());
    let on_first = items.iter().filter(|p| p.bed == 0).count();
    let on_second = items.iter().filter(|p| p.bed == 1).count();
    assert_eq!(on_first, 9, "three by three fit a 268 mm bed");
    assert_eq!(on_second, 3);
    check(&items, bed, 2.0);
}

#[test]
fn something_bigger_than_the_bed_goes_nowhere() {
    let mut items = vec![
        piece(rect(0.0, 0.0, 300.0, 20.0), "long"),
        piece(rect(0.0, 0.0, 20.0, 20.0), "small"),
    ];
    run(&mut items, &mut [], Params::default());
    assert_eq!(items[0].bed, -1);
    assert_eq!(items[1].bed, 0);
}

#[test]
fn turning_lets_a_long_part_fit() {
    let mut items = vec![piece(rect(0.0, 0.0, 300.0, 20.0), "long")];
    let params = Params {
        allow_rotations: true,
        ..Params::default()
    };
    let bed = run(&mut items, &mut [], params);
    assert_eq!(items[0].bed, 0);
    check(&items, bed, 0.0);
}

#[test]
fn fixed_objects_are_kept_clear_of() {
    let mut fixed = vec![Piece {
        bed: 0,
        ..piece(rect(100.0, 100.0, 70.0, 70.0), "fixed")
    }];
    let mut items: Vec<Piece> = (0..10)
        .map(|k| piece(disc(0.0, 0.0, 12.0), &format!("disc{k}")))
        .collect();
    let bed = run(&mut items, &mut fixed, Params::default());
    let mut all = items.clone();
    all.push(fixed[0].clone());
    check(&all, bed, 2.0);
    assert!(items.iter().all(|p| p.bed == 0));
}

#[test]
fn two_like_parts_by_object_stand_where_the_reference_has_them() {
    // Two 20 mm cubes printed one by one with 60 mm between them, on the
    // Snapmaker U1's bed: beside one another. In front of and behind one
    // another is as good, but the reference comes to that place last.
    let mut items: Vec<Piece> = (0..2)
        .map(|k| Piece {
            height: 20.0,
            ..piece(rect(-10.0, -10.0, 20.0, 20.0), &format!("cube {k}"))
        })
        .collect();
    let mut params = Params {
        is_seq_print: true,
        clearance_radius: 60.0,
        clearance_height_to_rod: 27.5,
        clearance_height_to_lid: 140.0,
        ..Params::default()
    };
    update_arrange_params(&mut params, 0.0, &items);
    let bed = shrunk_bed([0.5, 1.0, 270.5, 271.0], &params);
    update_selected_items_inflation(&mut items, bed, &mut params);
    arrange(&mut items, &[], bed, &params);
    let mut at: Vec<[f64; 2]> = (items.iter())
        .map(|item| [item.translation.x, item.translation.y].map(|v| v as f64 / 1e6))
        .collect();
    at.sort_by(|a, b| a[0].total_cmp(&b[0]));
    // As in the reference's file: 95.5 and 175.5 across, 136 deep.
    for (at, x) in at.iter().zip([95.5, 175.5]) {
        assert!((at[0] - x).abs() < 0.002, "{at:?}");
        assert!((at[1] - 136.0).abs() < 0.002, "{at:?}");
    }
}

#[test]
fn the_same_arrangement_every_time() {
    let make = || -> Vec<Piece> {
        (0..15)
            .map(|k| {
                let w = 10.0 + f64::from(k % 5) * 7.0;
                piece(rect(0.0, 0.0, w, 40.0 - w / 2.0), &format!("m{k}"))
            })
            .collect()
    };
    let (mut a, mut b) = (make(), make());
    run(&mut a, &mut [], Params::default());
    run(&mut b, &mut [], Params::default());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            (x.translation, x.rotation, x.bed),
            (y.translation, y.rotation, y.bed)
        );
    }
}

#[test]
fn fifty_parts_arrange_quickly() {
    let mut items: Vec<Piece> = (0..50)
        .map(|k| {
            let s = 8.0 + f64::from(k % 7) * 3.0;
            if k % 3 == 0 {
                piece(disc(0.0, 0.0, s / 2.0), &format!("d{k}"))
            } else {
                piece(rect(0.0, 0.0, s, s * 1.5), &format!("r{k}"))
            }
        })
        .collect();
    let start = Instant::now();
    let bed = run(&mut items, &mut [], Params::default());
    let took = start.elapsed();
    check(&items, bed, 2.0);
    eprintln!("50 parts: {took:?}");
}

/// How far from the middle the furthest corner of what is on bed `bed` is.
fn furthest(items: &[Piece], bed: i32) -> f64 {
    (items.iter().filter(|item| item.bed == bed))
        .flat_map(|item| item.transformed().points)
        .map(|p| (p.x as f64 / 1e6).hypot(p.y as f64 / 1e6))
        .fold(0.0, f64::max)
}

/// A bed of 100 mm round, as a printer's profile has it: 72 corners.
fn round() -> Vec<Point2> {
    disc_of(100.0, 72)
}

fn disc_of(r: f64, corners: u32) -> Vec<Point2> {
    (0..corners)
        .map(|k| {
            let a = f64::from(k) * std::f64::consts::TAU / f64::from(corners);
            Point2::from_mm(r * a.cos(), r * a.sin())
        })
        .collect()
}

fn on_a_round_bed(items: &mut [Piece], fixed: &mut [Piece], by_object: bool) {
    let mut params = Params {
        is_seq_print: by_object,
        clearance_radius: 40.0,
        clearance_height_to_rod: 100.0,
        clearance_height_to_lid: 100.0,
        ..Params::default()
    };
    // Tall enough that the head's room is kept round them.
    params.nozzle_height = 5.0;
    update_arrange_params(&mut params, 0.0, items);
    let bed = shrunk_bed([-100.0, -100.0, 100.0, 100.0], &params);
    update_selected_items_inflation(items, bed, &mut params);
    update_unselected_items_inflation(fixed, &params);
    let ground = Ground::with_edge(bed, &round(), scaled(params.bed_shrink_x));
    arrange(items, fixed, ground, &params);
}

/// Eighty blocks of 20 mm on a round bed: no corner of any is off it, and
/// it takes more than the 36 the reference puts on it.
#[test]
fn a_round_bed_is_filled_to_its_edge_and_no_further() {
    let mut items: Vec<Piece> = (0..80)
        .map(|k| piece(rect(0.0, 0.0, 20.0, 20.0), &format!("b{k}")))
        .collect();
    on_a_round_bed(&mut items, &mut [], false);
    let on_first = items.iter().filter(|item| item.bed == 0).count();
    assert!(on_first > 40, "{on_first}");
    for bed in 0..2 {
        let far = furthest(&items, bed);
        assert!(far > 60.0 && far <= 100.0 - 0.9, "{far}");
    }
    for (k, a) in items.iter().enumerate() {
        for b in items[k + 1..].iter().filter(|b| b.bed == a.bed) {
            assert!(gap(&a.transformed(), &b.transformed()) > 1.99);
        }
    }
}

/// Round something that stays where it is, the pile is not put off the bed
/// either (the reference leaves it where it was packed then).
#[test]
fn round_a_tower_nothing_goes_off_a_round_bed() {
    let mut items: Vec<Piece> = (0..8)
        .map(|k| piece(rect(0.0, 0.0, 40.0, 40.0), &format!("b{k}")))
        .collect();
    let mut tower = piece(rect(-5.0, 45.0, 60.0, 30.0), "tower");
    tower.bed = 0;
    tower.is_wipe_tower = true;
    tower.is_virtual = true;
    let mut fixed = [tower];
    on_a_round_bed(&mut items, &mut fixed, false);
    assert!(items.iter().filter(|item| item.bed == 0).count() >= 5);
    assert!(furthest(&items, 0) <= 99.1, "{}", furthest(&items, 0));
    for item in items.iter().filter(|item| item.bed == 0) {
        assert!(gap(&item.transformed(), &fixed[0].outline) > 0.99);
    }
}

/// Printed by object the bed is let out by half the room kept between
/// them, for the box round it; what is printed stays on the round bed, and
/// has all of that.
#[test]
fn by_object_a_round_bed_is_used_to_its_edge() {
    let mut items: Vec<Piece> = (0..8)
        .map(|k| piece(rect(0.0, 0.0, 20.0, 20.0), &format!("b{k}")))
        .collect();
    on_a_round_bed(&mut items, &mut [], true);
    let first: Vec<&Piece> = items.iter().filter(|item| item.bed == 0).collect();
    assert!(first.len() >= 4, "{}", first.len());
    assert!(furthest(&items, 0) <= 100.0);
    for (k, a) in first.iter().enumerate() {
        for b in &first[k + 1..] {
            assert!(gap(&a.transformed(), &b.transformed()) >= 39.99);
        }
    }
}
