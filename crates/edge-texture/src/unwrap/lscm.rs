//! A curved piece laid flat with its angles kept as well as they can be
//! (least squares conformal maps; Lévy and others, 2002). What is to be as
//! small as it can is the stretching that is not the same all ways: half
//! of the squared slopes of both coordinates less the area covered. Two
//! corners are held, as it has no place, turn or size of its own.

use std::collections::HashMap;

use rayon::prelude::*;

use super::Place;
use crate::vec3::{Vec3, across, dot, length, sub};

/// It is solved when what is left is this small against what was there.
const LEFT: f64 = 1e-9;

struct System {
    /// For each corner where its neighbours begin in `beside`.
    first: Vec<usize>,
    beside: Vec<(u32, f64)>,
    own: Vec<f64>,
    /// The rim, along the triangles.
    rim: Vec<[u32; 2]>,
    /// How much a corner's place counts: 0 for one that is held.
    free: Vec<f64>,
}

impl System {
    /// What the places `x` cost, for each corner how much for its own.
    fn times(&self, x: &[Place], out: &mut [Place]) {
        out.par_iter_mut().enumerate().for_each(|(v, out)| {
            let mut sum = x[v].map(|c| c * self.own[v]);
            for (to, weight) in &self.beside[self.first[v]..self.first[v + 1]] {
                for k in 0..2 {
                    sum[k] -= weight * x[*to as usize][k];
                }
            }
            *out = sum;
        });
        for [a, b] in &self.rim {
            let (a, b) = (*a as usize, *b as usize);
            out[a][0] -= 0.5 * x[b][1];
            out[b][1] -= 0.5 * x[a][0];
            out[b][0] += 0.5 * x[a][1];
            out[a][1] += 0.5 * x[b][0];
        }
        for (out, free) in out.iter_mut().zip(&self.free) {
            *out = out.map(|c| c * free);
        }
    }
}

fn product(a: &[Place], b: &[Place]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a[0] * b[0] + a[1] * b[1])
        .sum()
}

/// The corners laid flat, turned as they are `seen` from outside, right
/// and down; `None` within when there is no such map, without when it was
/// called off.
#[allow(clippy::option_option)]
pub(super) fn flatten(
    at: &[Vec3],
    triangles: &[[u32; 3]],
    seen: &[Place],
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<Option<Vec<Place>>> {
    let many = at.len();
    let mut weights: HashMap<(u32, u32), f64> = HashMap::with_capacity(triangles.len() * 2);
    let mut rims: HashMap<[u32; 2], u32> = HashMap::with_capacity(triangles.len() * 3);
    for t in triangles {
        let corners = t.map(|v| at[v as usize]);
        let twice = length(across(corners));
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            *rims.entry([a, b]).or_default() += 1;
            let (from, to) = (
                sub(corners[k], corners[(k + 2) % 3]),
                sub(corners[(k + 1) % 3], corners[(k + 2) % 3]),
            );
            debug_assert_ne!(c, a);
            // One that is all but a line says nothing of angles.
            if twice > 1e-7 * dot(from, from).max(dot(to, to)) {
                *weights.entry((a.min(b), a.max(b))).or_default() += dot(from, to) / twice / 2.0;
            }
        }
    }
    let mut rim: Vec<[u32; 2]> = (rims.keys())
        .filter(|[a, b]| !rims.contains_key(&[*b, *a]))
        .copied()
        .collect();
    rim.sort_unstable();
    // The two held: the ends of about the longest way across the rim.
    let far = |from: Vec3| {
        let by = |v: &u32| length(sub(at[*v as usize], from));
        (rim.iter().map(|[a, _]| *a)).max_by(|a, b| by(a).total_cmp(&by(b)).then(b.cmp(a)))
    };
    let Some(one) = rim.first().and_then(|[a, _]| far(at[*a as usize])) else {
        return Some(None);
    };
    let Some(other) = far(at[one as usize]).filter(|other| *other != one) else {
        return Some(None);
    };

    let mut pairs: Vec<((u32, u32), f64)> = weights.into_iter().collect();
    pairs.sort_unstable_by_key(|(edge, _)| *edge);
    let mut lists: Vec<Vec<(u32, f64)>> = vec![Vec::new(); many];
    for ((a, b), weight) in pairs {
        lists[a as usize].push((b, weight));
        lists[b as usize].push((a, weight));
    }
    let mut system = System {
        first: vec![0],
        beside: Vec::new(),
        own: Vec::with_capacity(many),
        rim,
        free: vec![1.0; many],
    };
    for list in lists {
        system.own.push(list.iter().map(|(_, weight)| weight).sum());
        system.beside.extend(list);
        system.first.push(system.beside.len());
    }
    for held in [one, other] {
        system.free[held as usize] = 0.0;
    }
    // One no angle is known at stays where it is seen.
    for (free, own) in system.free.iter_mut().zip(&system.own) {
        if *own <= 0.0 {
            *free = 0.0;
        }
    }

    // To begin with, as it is seen; up instead of down, so that going
    // round a triangle is as it is on the surface.
    let mut x: Vec<Place> = seen.iter().map(|[u, v]| [*u, -v]).collect();
    let (from, to) = (x[one as usize], x[other as usize]);
    let way: Place = std::array::from_fn(|k| to[k] - from[k]);
    let (long, true_long) = (
        way[0].hypot(way[1]),
        length(sub(at[other as usize], at[one as usize])),
    );
    let way = match long > 1e-6 * true_long {
        true => way.map(|c| c / long * true_long),
        false => [true_long, 0.0],
    };
    x[other as usize] = std::array::from_fn(|k| from[k] + way[k]);

    // Conjugate gradients, each corner by its own weight.
    let ready = |rest: &[Place]| -> Vec<Place> {
        (rest.iter().zip(&system.own))
            .map(|(r, own)| r.map(|c| if *own > 0.0 { c / own } else { 0.0 }))
            .collect()
    };
    let mut rest = vec![[0.0; 2]; many];
    system.times(&x, &mut rest);
    rest.iter_mut().for_each(|r| *r = r.map(|c| -c));
    let mut z = ready(&rest);
    let mut step = z.clone();
    let mut left = product(&rest, &z);
    // Against what the size of the piece would cost.
    let small = LEFT * true_long * true_long;
    let mut cost = vec![[0.0; 2]; many];
    let most = 2000 + 40 * (many as f64).sqrt() as usize;
    for turn in 0..most {
        if left <= small * LEFT.sqrt() {
            break;
        }
        if turn % 32 == 0 && stop() {
            return None;
        }
        system.times(&step, &mut cost);
        let by = product(&step, &cost);
        if by <= 0.0 || !by.is_finite() {
            break;
        }
        let far = left / by;
        for v in 0..many {
            for k in 0..2 {
                x[v][k] += far * step[v][k];
                rest[v][k] -= far * cost[v][k];
            }
        }
        z = ready(&rest);
        let now = product(&rest, &z);
        let keep = now / left;
        for (step, z) in step.iter_mut().zip(&z) {
            *step = std::array::from_fn(|k| z[k] + keep * step[k]);
        }
        left = now;
    }
    if x.iter().flatten().any(|c| !c.is_finite()) {
        return Some(None);
    }

    // Down again, and turned to how it is seen.
    let places: Vec<Place> = x.into_iter().map(|[u, v]| [u, -v]).collect();
    let middle = |of: &[Place]| -> Place {
        let sum = of.iter().fold([0.0; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        sum.map(|c| c / many as f64)
    };
    let (own, like) = (middle(&places), middle(seen));
    let (mut along, mut beside) = (0.0, 0.0);
    for (p, s) in places.iter().zip(seen) {
        let (p, s) = (
            [p[0] - own[0], p[1] - own[1]],
            [s[0] - like[0], s[1] - like[1]],
        );
        along += p[0] * s[0] + p[1] * s[1];
        beside += p[0] * s[1] - p[1] * s[0];
    }
    let (sin, cos) = beside.atan2(along).sin_cos();
    Some(Some(
        (places.iter())
            .map(|p| [cos * p[0] - sin * p[1], sin * p[0] + cos * p[1]])
            .collect(),
    ))
}
