//! What is painted on a part to have fins, stabilizers or anchors there: the
//! patches of painted triangles that hang together, and the spots they ask
//! for (a port of the reference's `painted_patches`,
//! Support/Stabilizers.cpp, and `fin_spots_of_patches`, Support/Fins.cpp).

use std::collections::HashMap;

use super::{EPSILON, length};

type Vec3 = [f64; 3];

fn plus(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn less(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: Vec3, by: f64) -> Vec3 {
    a.map(|at| at * by)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A place painted on a part and which way its surface looks there
/// (`PaintedSpot`), in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: Vec3,
    pub normal: Vec3,
}

impl Spot {
    /// On a face that looks at the bed (`is_downward_spot`).
    pub(crate) fn looks_down(&self) -> bool {
        length([self.normal[0], self.normal[1]]) < 0.3 && self.normal[2] < 0.0
    }
}

/// A painted triangle: its corners, which way it looks and its area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Painted {
    corners: [Vec3; 3],
    normal: Vec3,
    area: f64,
}

impl Painted {
    fn middle(&self) -> Vec3 {
        let [a, b, c] = self.corners;
        times(plus(plus(a, b), c), 1.0 / 3.0)
    }
}

/// The painted triangles of one part, in patches of those that share a
/// corner, to a thousandth of a millimetre; patches come in the order of
/// their first triangles.
pub(crate) fn patches(triangles: &[[Vec3; 3]]) -> Vec<Vec<Painted>> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let mut parents: Vec<usize> = Vec::new();
    let mut known: HashMap<[i64; 3], usize> = HashMap::new();
    let numbered: Vec<[usize; 3]> = (triangles.iter())
        .map(|corners| {
            let of = corners.map(|corner| {
                let key = corner.map(|at| (at * 1000.0).round() as i64);
                *known.entry(key).or_insert_with(|| {
                    parents.push(parents.len());
                    parents.len() - 1
                })
            });
            let first = root(&mut parents, of[0]);
            for other in &of[1..] {
                let other = root(&mut parents, *other);
                parents[other] = first;
            }
            of
        })
        .collect();
    let mut found: Vec<Vec<Painted>> = Vec::new();
    let mut patch_of: HashMap<usize, usize> = HashMap::new();
    for (corners, of) in triangles.iter().zip(&numbered) {
        let [a, b, c] = *corners;
        let normal = cross(less(b, a), less(c, a));
        let long = dot(normal, normal).sqrt();
        if long <= 0.0 {
            continue;
        }
        let patch = *(patch_of.entry(root(&mut parents, of[0]))).or_insert_with(|| {
            found.push(Vec::new());
            found.len() - 1
        });
        found[patch].push(Painted {
            corners: *corners,
            normal: times(normal, 1.0 / long),
            area: 0.5 * long,
        });
    }
    found
}

/// The way a patch is longest: the main axis of its triangles' middles, each
/// by its area. The reference has it from Eigen's solver; here it comes of
/// Jacobi's turns, which end at the same.
fn long_axis(patch: &[Painted], middle: Vec3) -> Vec3 {
    let mut spread = [[0.0; 3]; 3];
    for triangle in patch {
        let off = less(triangle.middle(), middle);
        for (row, a) in spread.iter_mut().zip(off) {
            for (cell, b) in row.iter_mut().zip(off) {
                *cell += triangle.area * a * b;
            }
        }
    }
    let mut axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let most = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|a, b| spread[a.0][a.1].abs().total_cmp(&spread[b.0][b.1].abs()))
            .unwrap_or((0, 1));
        let (p, q) = most;
        let scale = spread[0][0] + spread[1][1] + spread[2][2];
        if spread[p][q].abs() <= 1e-15 * scale {
            break;
        }
        let turn = 0.5 * f64::atan2(2.0 * spread[p][q], spread[q][q] - spread[p][p]);
        let (sin, cos) = turn.sin_cos();
        for row in &mut spread {
            (row[p], row[q]) = (cos * row[p] - sin * row[q], sin * row[p] + cos * row[q]);
        }
        let (rows_p, rows_q) = (spread[p], spread[q]);
        for k in 0..3 {
            spread[p][k] = cos * rows_p[k] - sin * rows_q[k];
            spread[q][k] = sin * rows_p[k] + cos * rows_q[k];
        }
        for row in &mut axes {
            (row[p], row[q]) = (cos * row[p] - sin * row[q], sin * row[p] + cos * row[q]);
        }
    }
    let longest = (0..3)
        .max_by(|a, b| spread[*a][*a].total_cmp(&spread[*b][*b]))
        .unwrap_or(2);
    let axis = [axes[0][longest], axes[1][longest], axes[2][longest]];
    // From the bottom up; level, toward +X, then +Y.
    let [x, y, z] = axis;
    let back =
        z < -EPSILON || z.abs() <= EPSILON && (x < -EPSILON || x.abs() <= EPSILON && y < 0.0);
    if back { times(axis, -1.0) } else { axis }
}

/// The spots `patches` ask for, from the bottom up: one each, and one per
/// `spacing` of its length for one that is longer than that.
pub(crate) fn spots_along(patches: &[Vec<Painted>], spacing: f64) -> Vec<Spot> {
    let mut found = Vec::new();
    for patch in patches {
        let area: f64 = patch.iter().map(|triangle| triangle.area).sum();
        if area <= 0.0 {
            continue;
        }
        let sum = (patch.iter()).fold([0.0; 3], |sum, triangle| {
            plus(sum, times(triangle.middle(), triangle.area))
        });
        let middle = times(sum, 1.0 / area);
        let axis = long_axis(patch, middle);
        let along = |at: Vec3| dot(less(at, middle), axis);
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for at in patch
            .iter()
            .flat_map(|triangle| triangle.corners)
            .map(along)
        {
            low = low.min(at);
            high = high.max(at);
        }
        let long = high - low;
        let stretches = if spacing > EPSILON && long > spacing + EPSILON {
            (long / spacing - EPSILON).ceil() as usize
        } else {
            1
        };
        found.extend(averages(patch, stretches, |triangle| {
            (along(triangle.middle()) - low) / (long / stretches as f64)
        }));
    }
    sort(&mut found);
    found
}

/// The middle and the normal of each of `count` stretches of a patch, by the
/// area of the triangles `of` puts there; none for one that has none.
fn averages(patch: &[Painted], count: usize, of: impl Fn(&Painted) -> f64) -> Vec<Spot> {
    let mut sums = vec![([0.0; 3], [0.0; 3], 0.0); count];
    for triangle in patch {
        let at = if count == 1 {
            0
        } else {
            (of(triangle).max(0.0) as usize).min(count - 1)
        };
        let (middle, normal, area) = &mut sums[at];
        *middle = plus(*middle, times(triangle.middle(), triangle.area));
        *normal = plus(*normal, times(triangle.normal, triangle.area));
        *area += triangle.area;
    }
    (sums.into_iter())
        .filter(|(_, _, area)| *area > 0.0)
        .map(|(middle, normal, area)| {
            let long = dot(normal, normal).sqrt();
            Spot {
                at: times(middle, 1.0 / area),
                normal: match long > EPSILON {
                    true => times(normal, 1.0 / long),
                    false => [0.0; 3],
                },
            }
        })
        .collect()
}

/// From the bottom up, then by place.
fn sort(spots: &mut [Spot]) {
    spots.sort_by(|a, b| {
        let key = |spot: &Spot| [spot.at[2], spot.at[0], spot.at[1]];
        let (a, b) = (key(a), key(b));
        (a.iter().zip(&b))
            .map(|(a, b)| a.total_cmp(b))
            .find(|order| order.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}
