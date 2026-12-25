//! "Auto-fit": two parts put together face to face still turn freely about
//! the faces' shared normal. The turn is chosen so that the smaller outline
//! lies in the larger (UltraFitGeometry.hpp `roll_by_containment`), then so
//! that the one's body goes into the other's least (`roll_by_collision`).

use edge_mesh::{Transform, raycast::Tree};

use crate::{
    mate::spin,
    vec3::{Vec3, cross, distance, dot, square_to, sub},
};

type Flat = [f64; 2];

/// The most corners of a body tried against the other
/// (`roll_by_collision`, its 1500).
const SAMPLES: usize = 1500;

/// The most sides of an outline tried against each of the other's.
const SIDES: usize = 12;

/// The turn about `face`'s normal, in radians, by which the outline
/// `moving` lies best within `fixed` or round it; both lie in the face's
/// plane. None where one of them is not an outline.
///
/// The reference tries each degree and then each twentieth of one; here
/// the turns that lay a side of the one along a side of the other are
/// tried as well, so that straight sides meet exactly.
pub fn roll_to_outline(face: (Vec3, Vec3), fixed: &[Vec3], moving: &[Vec3]) -> Option<f64> {
    let (normal, at) = face;
    let u = square_to(normal);
    // (u, v, normal) is right-handed: a turn to the left in (u, v) is one
    // about the normal.
    let v = cross(normal, u);
    let flat = |points: &[Vec3]| -> Vec<Flat> {
        points
            .iter()
            .map(|p| sub(*p, at))
            .map(|p| [dot(p, u), dot(p, v)])
            .collect()
    };
    let (fixed, moving) = (flat(fixed), flat(moving));
    let (round_fixed, round_moving) = (hull(&fixed), hull(&moving));
    if round_fixed.len() < 3 || round_moving.len() < 3 {
        return None;
    }
    let smaller = area(&round_moving) <= area(&round_fixed);
    let tried = |angle: f64| -> (f64, f64) {
        let (sin, cos) = angle.sin_cos();
        let turned = |[x, y]: Flat| [cos * x - sin * y, sin * x + cos * y];
        let (mut out, mut clear) = (0.0, f64::INFINITY);
        let mut take = |outside: f64| {
            out += outside.max(0.0).powi(2);
            clear = clear.min(-outside);
        };
        if smaller {
            round_moving
                .iter()
                .for_each(|p| take(outside(turned(*p), &round_fixed)));
        } else {
            let round: Vec<Flat> = round_moving.iter().map(|p| turned(*p)).collect();
            round_fixed.iter().for_each(|p| take(outside(*p, &round)));
        }
        (out, clear)
    };
    let mut best = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
    let mut consider = |angle: f64| {
        let (out, clear) = tried(angle);
        let better = out < best.0 - 1e-3
            || ((out - best.0).abs() <= 1e-3
                && (clear > best.1 + 1e-6
                    || ((clear - best.1).abs() <= 1e-6 && angle.abs() < best.2.abs())));
        if better {
            best = (out, clear, angle);
        }
        best.2
    };
    consider(0.0);
    for a in directions(&round_fixed) {
        for b in directions(&round_moving) {
            consider(within_half(a - b));
        }
    }
    let mut coarse = 0.0;
    for degree in -180..180 {
        coarse = consider(f64::from(degree).to_radians());
    }
    let mut roll = coarse;
    for step in -20..=20 {
        roll = consider(coarse + (f64::from(step) * 0.05).to_radians());
    }
    Some(roll)
}

/// The turn about `face`'s normal, in radians, by which the corners of a
/// body (as it stands) are least within the solid `fixed`, whose own
/// coordinates `back` takes the scene to. None where there is too little
/// to go by.
pub fn roll_out_of(
    face: (Vec3, Vec3),
    fixed: &Tree,
    back: &Transform,
    corners: &[Vec3],
) -> Option<f64> {
    let (normal, at) = face;
    let step = (corners.len() / SAMPLES).max(1);
    // Corners in the shared face itself are on neither side of it.
    let samples: Vec<Vec3> = (corners.iter().step_by(step))
        .filter(|p| dot(sub(**p, at), normal).abs() >= 0.15)
        .copied()
        .collect();
    if samples.len() < 8 {
        return None;
    }
    let scale = back.determinant().abs().cbrt();
    let mirrored = back.is_mirrored();
    let tried = |angle: f64| -> f64 {
        let turn = spin(face, angle).then(back);
        samples
            .iter()
            .map(|p| {
                let p = turn.apply(*p);
                let Some((near, _, out)) = fixed.closest_point(p) else {
                    return 0.0;
                };
                let within = (dot(sub(p, near), out) < 0.0) != mirrored;
                let deep = distance(p, near) / scale;
                if within && deep > 0.05 {
                    deep * deep
                } else {
                    0.0
                }
            })
            .sum()
    };
    let mut best = (f64::INFINITY, 0.0_f64);
    let mut consider = |angle: f64| {
        let deep = tried(angle);
        if deep < best.0 - 1e-6 || ((deep - best.0).abs() <= 1e-6 && angle.abs() < best.1.abs()) {
            best = (deep, angle);
        }
        best
    };
    // Nothing to better where nothing meets.
    if consider(0.0).0 <= 1e-6 {
        return Some(0.0);
    }
    let mut coarse = 0.0;
    for degree in (-180..180).step_by(3) {
        coarse = consider(f64::from(degree).to_radians()).1;
    }
    let mut roll = coarse;
    for step in -6..=6 {
        roll = consider(coarse + (f64::from(step) * 0.5).to_radians()).1;
    }
    Some(roll)
}

fn turned_left(o: Flat, a: Flat, b: Flat) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The convex outline round points, anticlockwise.
fn hull(points: &[Flat]) -> Vec<Flat> {
    let mut sorted: Vec<Flat> = (points.iter())
        .filter(|p| p.iter().all(|c| c.is_finite()))
        .copied()
        .collect();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let mut round: Vec<Flat> = Vec::with_capacity(sorted.len() * 2);
    let mut take = |p: Flat, from: usize| {
        while round.len() >= from + 2
            && turned_left(round[round.len() - 2], round[round.len() - 1], p) <= 0.0
        {
            round.pop();
        }
        round.push(p);
        round.len()
    };
    let mut lower = 0;
    for p in &sorted {
        lower = take(*p, 0);
    }
    for p in sorted.iter().rev().skip(1) {
        take(*p, lower - 1);
    }
    round.pop();
    round
}

fn area(round: &[Flat]) -> f64 {
    let next = round.iter().cycle().skip(1);
    let twice: f64 = (round.iter().zip(next))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice.abs() / 2.0
}

/// How far a point is outside a convex outline; less than nothing within.
fn outside(p: Flat, round: &[Flat]) -> f64 {
    let next = round.iter().cycle().skip(1);
    (round.iter().zip(next))
        .filter_map(|(a, b)| {
            let long = (b[0] - a[0]).hypot(b[1] - a[1]);
            (long > 1e-12).then(|| -turned_left(*a, *b, p) / long)
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Which way an outline's longest sides run.
fn directions(round: &[Flat]) -> Vec<f64> {
    let next = round.iter().cycle().skip(1);
    let mut sides: Vec<(f64, f64)> = (round.iter().zip(next))
        .map(|(a, b)| (b[0] - a[0], b[1] - a[1]))
        .map(|(x, y)| (x.hypot(y), y.atan2(x)))
        .collect();
    sides.sort_by(|a, b| b.0.total_cmp(&a.0));
    sides.truncate(SIDES);
    sides.into_iter().map(|side| side.1).collect()
}

/// An angle within half a turn either way.
fn within_half(angle: f64) -> f64 {
    let turn = std::f64::consts::TAU;
    angle - (angle / turn).round() * turn
}
