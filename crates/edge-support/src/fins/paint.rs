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
    pub(crate) corners: [Vec3; 3],
    pub(crate) normal: Vec3,
    pub(crate) area: f64,
}

impl Painted {
    pub(crate) fn middle(&self) -> Vec3 {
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

/// The way a patch is longest: the main axis of its area. The reference
/// weighs each triangle at its middle alone, which for a face of two is not
/// the way the face runs; one a brush went over, of many small triangles,
/// comes out the same.
fn long_axis(patch: &[Painted], middle: Vec3) -> Vec3 {
    let mut spread = [[0.0; 3]; 3];
    for triangle in patch {
        let corners = triangle.corners.map(|corner| less(corner, middle));
        let sum = corners.into_iter().fold([0.0; 3], plus);
        for (r, row) in spread.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                let own: f64 = corners.iter().map(|corner| corner[r] * corner[c]).sum();
                *cell += triangle.area / 12.0 * (own + sum[r] * sum[c]);
            }
        }
    }
    // Jacobi's turns.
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
    // Level where it is as long up as along: a second spot over the first
    // would ask for the same fin.
    let longest = (0..3)
        .rev()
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
/// `spacing` of its height for one that is taller than that
/// (`painted_spots`). The reference takes each triangle whole where its
/// middle is, and so has two at most of a face of two triangles.
pub(crate) fn spots_up(patches: &[Vec<Painted>], spacing: f64) -> Vec<Spot> {
    let mut found = Vec::new();
    for patch in patches {
        spots_of(patch, |at| at[2], spacing, &mut found);
    }
    sort(&mut found);
    found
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
        spots_of(patch, |at| dot(less(at, middle), axis), spacing, &mut found);
    }
    sort(&mut found);
    found
}

/// The spots of one patch, as many as it is `spacing` long by `along`.
fn spots_of(
    patch: &[Painted],
    along: impl Fn(Vec3) -> f64 + Copy,
    spacing: f64,
    found: &mut Vec<Spot>,
) {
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
    for at in 0..stretches {
        let bound = |of: usize| low + long * of as f64 / stretches as f64;
        let piece = match stretches {
            1 => patch.to_vec(),
            _ => stretch(patch, along, [bound(at), bound(at + 1)]),
        };
        found.extend(average(&piece));
    }
}

/// What of a patch lies between two bounds of `along`, its triangles cut
/// there. The reference takes each whole where its middle is, so that a long
/// face of two triangles has two spots however long it is, or one where both
/// middles come to the same stretch.
fn stretch(patch: &[Painted], along: impl Fn(Vec3) -> f64, [low, high]: [f64; 2]) -> Vec<Painted> {
    let cut = |corners: Vec<Vec3>, over: &dyn Fn(Vec3) -> f64| {
        let mut kept = Vec::with_capacity(corners.len() + 1);
        for (at, a) in corners.iter().enumerate() {
            let b = corners[(at + 1) % corners.len()];
            let (over_a, over_b) = (over(*a), over(b));
            if over_a >= 0.0 {
                kept.push(*a);
            }
            if (over_a >= 0.0) != (over_b >= 0.0) {
                kept.push(plus(*a, times(less(b, *a), over_a / (over_a - over_b))));
            }
        }
        kept
    };
    let mut pieces = Vec::new();
    for triangle in patch {
        let corners = cut(triangle.corners.to_vec(), &|at| along(at) - low);
        let corners = cut(corners, &|at| high - along(at));
        for pair in corners.get(1..).unwrap_or_default().windows(2) {
            let corners = [corners[0], pair[0], pair[1]];
            let over = cross(less(corners[1], corners[0]), less(corners[2], corners[0]));
            pieces.push(Painted {
                corners,
                normal: triangle.normal,
                area: 0.5 * dot(over, over).sqrt(),
            });
        }
    }
    pieces
}

/// The middle and the normal of some triangles, by their area; none where
/// they have none.
fn average(piece: &[Painted]) -> Option<Spot> {
    let (mut middle, mut normal, mut area) = ([0.0; 3], [0.0; 3], 0.0);
    for triangle in piece {
        middle = plus(middle, times(triangle.middle(), triangle.area));
        normal = plus(normal, times(triangle.normal, triangle.area));
        area += triangle.area;
    }
    let long = dot(normal, normal).sqrt();
    (area > 0.0).then(|| Spot {
        at: times(middle, 1.0 / area),
        normal: match long > EPSILON {
            true => times(normal, 1.0 / long),
            false => [0.0; 3],
        },
    })
}

/// From the bottom up, then by place, a ten-thousandth of a millimetre
/// taken for the same.
fn sort(spots: &mut [Spot]) {
    spots.sort_by_key(|spot| {
        [spot.at[2], spot.at[0], spot.at[1]].map(|at| (at * 1e4).round() as i64)
    });
}
