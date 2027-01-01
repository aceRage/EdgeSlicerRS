//! "Auto-Fit Assembly" (Plater.cpp `ultra_auto_assemble`): what a part can
//! be put together by, its faces, holes, shafts and balls, and the best
//! pair of them between two parts. The part is given as it stands, so the
//! sizes are the real ones however it is scaled.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use edge_mesh::{Mesh, Transform};

use crate::feature::Feature;
use crate::mate::{face_to_face, spin};
use crate::surface::Surface;
use crate::vec3::{Vec3, add, along, cross, distance, dot, length, scale, square_to, sub, unit};

/// Something of a part another can be put against.
#[derive(Clone, Debug, PartialEq)]
pub enum Fitting {
    /// A face, flat or gently curved: its normal, middle, size in mm² and
    /// the corners round it.
    Face {
        normal: Vec3,
        centre: Vec3,
        area: f64,
        outline: Vec<Vec3>,
    },
    /// The rim of a hole or of a peg.
    Rim {
        axis: Vec3,
        centre: Vec3,
        radius: f64,
    },
    /// The part as a whole is round: a shaft, a pin. Its axis runs either
    /// way.
    Shaft { axis: Vec3, on: Vec3, radius: f64 },
    /// The part as a whole is a ball.
    Ball { centre: Vec3, radius: f64 },
}

/// The smallest face that counts, in mm².
const LEAST_FACE: f64 = 1.0;
/// The smallest radius that counts, in mm.
const LEAST_RADIUS: f64 = 0.2;
/// With more flat faces than this a part's rims are not looked for: it is
/// a scan or a sculpture, not something made to fit.
const MOST_FACES: usize = 4000;
/// About how many corners a shaft or a ball is found by.
const CORNERS: usize = 2000;
/// What a pair of round fittings counts before any two faces.
const ROUND: f64 = 1e6;
/// How many pairs that go together equally well are looked at.
const MOST_ALIKE: usize = 4096;

/// All a part can be put together by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fittings {
    pub all: Vec<Fitting>,
    /// The middle of the box round it.
    pub middle: Vec3,
}

/// What `mesh` has to be put together by.
pub fn fittings(mesh: &Mesh) -> Fittings {
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for corner in &mesh.vertices {
        for k in 0..3 {
            low[k] = low[k].min(f64::from(corner[k]));
            high[k] = high[k].max(f64::from(corner[k]));
        }
    }
    if mesh.triangles.is_empty() {
        return Fittings::default();
    }
    let surface = Surface::new(mesh, None);
    let mut out = faces(&surface);
    if surface.faces.len() <= MOST_FACES {
        for face in 0..surface.faces.len() {
            for feature in &surface.around(face as u32).features {
                if let Feature::Circle {
                    centre,
                    normal,
                    radius,
                } = feature
                {
                    out.push(Fitting::Rim {
                        axis: *normal,
                        centre: *centre,
                        radius: *radius,
                    });
                }
            }
        }
    }
    out.extend(round(&surface));
    Fittings {
        all: out,
        middle: scale(add(low, high), 0.5),
    }
}

/// The faces, each grown over edges that turn by less than 8 degrees and no
/// farther than 20 from where it began, so that a gentle curve is one face
/// and a shaft is none (`ultra_soft_planes`).
fn faces(surface: &Surface) -> Vec<Fitting> {
    let [step, spread] = [8.0_f64, 20.0].map(|degrees| degrees.to_radians().cos());
    let mut seen = vec![false; surface.triangles.len()];
    let mut out = Vec::new();
    for seed in 0..seen.len() {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        let first = surface.normals[seed];
        let (mut stack, mut patch) = (vec![seed as u32], Vec::new());
        while let Some(at) = stack.pop() {
            patch.push(at);
            let normal = surface.normals[at as usize];
            for other in surface.next[at as usize].into_iter().flatten() {
                let o = other as usize;
                let on = surface.normals[o];
                if !seen[o] && dot(on, normal) > step && dot(on, first) > spread {
                    seen[o] = true;
                    stack.push(other);
                }
            }
        }
        patch.sort_unstable();
        let (mut normal, mut centre, mut area) = ([0.0; 3], [0.0; 3], 0.0);
        let mut sides: BTreeMap<[u32; 2], u32> = BTreeMap::new();
        for &t in &patch {
            let corners = surface.corners(t);
            let across = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
            let size = length(across) / 2.0;
            normal = add(normal, across);
            area += size;
            for corner in corners {
                centre = along(centre, corner, size / 3.0);
            }
            let [a, b, c] = surface.triangles[t as usize];
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *sides.entry([from.min(to), from.max(to)]).or_default() += 1;
            }
        }
        let Some(normal) = unit(normal).filter(|_| area >= LEAST_FACE) else {
            continue;
        };
        let mut round: Vec<u32> = (sides.into_iter())
            .filter(|(_, times)| *times == 1)
            .flat_map(|(side, _)| side)
            .collect();
        round.sort_unstable();
        round.dedup();
        out.push(Fitting::Face {
            normal,
            centre: scale(centre, 1.0 / area),
            area,
            outline: (round.into_iter())
                .map(|v| surface.vertices[v as usize])
                .collect(),
        });
    }
    out
}

/// The part as a shaft or a ball, when all of it is one: told by which ways
/// its surface faces (`ultra_fit_cylinder`, `ultra_fit_sphere`).
fn round(surface: &Surface) -> Option<Fitting> {
    let (mut facing, mut middle, mut area) = ([[0.0; 3]; 3], [0.0; 3], 0.0);
    for (t, normal) in surface.normals.iter().enumerate() {
        let corners = surface.corners(t as u32);
        let size = length(cross(
            sub(corners[1], corners[0]),
            sub(corners[2], corners[0]),
        )) / 2.0;
        for (r, row) in facing.iter_mut().enumerate() {
            for (c, value) in row.iter_mut().enumerate() {
                *value += size * normal[r] * normal[c];
            }
        }
        for corner in corners {
            middle = along(middle, corner, size / 3.0);
        }
        area += size;
    }
    if area <= 0.0 {
        return None;
    }
    let middle = scale(middle, 1.0 / area);
    let (values, ways) = own_ways(facing.map(|row| scale(row, 1.0 / area)));
    // Some of the corners of the triangles that face as `faces` has it.
    let corners = |faces: &dyn Fn(Vec3) -> bool| -> Vec<Vec3> {
        let mut on = vec![false; surface.vertices.len()];
        for (triangle, normal) in surface.triangles.iter().zip(&surface.normals) {
            if faces(*normal) {
                triangle.iter().for_each(|v| on[*v as usize] = true);
            }
        }
        let count = on.iter().filter(|on| **on).count();
        (surface.vertices.iter().zip(on))
            .filter(|(_, on)| *on)
            .step_by((count / CORNERS).max(1))
            .map(|(corner, _)| sub(*corner, middle))
            .collect()
    };
    let close = |radius: f64, off: f64| radius >= LEAST_RADIUS && off <= 0.05 * radius + 0.05;
    // Little of it faces along the axis.
    if values[1] >= 8.0 * values[0].max(1e-9) {
        let axis = ways[0];
        // Not those of its ends: a corner in the middle of one is on no
        // circle round the axis (the reference takes every corner, and so
        // misses its own cylinder).
        let corners = corners(&|normal| dot(normal, axis).abs() < 0.5);
        if corners.len() < 8 {
            return None;
        }
        let u = square_to(axis);
        let v = cross(axis, u);
        let flat: Vec<[f64; 2]> = (corners.iter()).map(|p| [dot(*p, u), dot(*p, v)]).collect();
        // x² + y² = a x + b y + c, by least squares.
        let mut sums = [[0.0; 4]; 3];
        for [x, y] in &flat {
            gather(&mut sums, [*x, *y, 1.0], x * x + y * y);
        }
        let [a, b, c] = solved(sums)?;
        let (x0, y0) = (a / 2.0, b / 2.0);
        let radius = (c + x0 * x0 + y0 * y0).max(0.0).sqrt();
        let (mut off, mut angles) = (0.0_f64, Vec::with_capacity(flat.len()));
        for [x, y] in flat {
            off = off.max(((x - x0).hypot(y - y0) - radius).abs());
            angles.push((y - y0).atan2(x - x0));
        }
        angles.sort_by(f64::total_cmp);
        let gap = (angles.windows(2))
            .map(|pair| pair[1] - pair[0])
            .fold(angles[0] + TAU - angles[angles.len() - 1], f64::max);
        // A sheet that is a little bowed is no shaft.
        let goes_round = TAU - gap >= TAU / 3.0;
        return (close(radius, off) && goes_round).then(|| Fitting::Shaft {
            axis,
            on: add(middle, along(scale(u, x0), v, y0)),
            radius,
        });
    }
    if values[0] < 0.3 * values[2] {
        return None;
    }
    let corners = corners(&|_| true);
    if corners.len() < 8 {
        return None;
    }
    let mut sums = [[0.0; 5]; 4];
    for p in &corners {
        gather(
            &mut sums,
            [2.0 * p[0], 2.0 * p[1], 2.0 * p[2], 1.0],
            dot(*p, *p),
        );
    }
    let [x, y, z, c] = solved(sums)?;
    let centre = [x, y, z];
    let radius = (c + dot(centre, centre)).max(0.0).sqrt();
    let off = (corners.iter())
        .map(|p| (distance(*p, centre) - radius).abs())
        .fold(0.0, f64::max);
    close(radius, off).then(|| Fitting::Ball {
        centre: add(middle, centre),
        radius,
    })
}

/// Adds one equation, `row` · x = `is`, to the sums of a least squares fit.
fn gather<const N: usize, const M: usize>(sums: &mut [[f64; M]; N], row: [f64; N], is: f64) {
    for (r, sum) in sums.iter_mut().enumerate() {
        for c in 0..N {
            sum[c] += row[r] * row[c];
        }
        sum[N] += row[r] * is;
    }
}

/// The x of the equations gathered; none when they do not tell.
fn solved<const N: usize, const M: usize>(mut sums: [[f64; M]; N]) -> Option<[f64; N]> {
    for k in 0..N {
        let pivot = (k..N).max_by(|a, b| sums[*a][k].abs().total_cmp(&sums[*b][k].abs()))?;
        sums.swap(k, pivot);
        let lead = sums[k];
        if lead[k].abs() < 1e-9 {
            return None;
        }
        for (r, row) in sums.iter_mut().enumerate() {
            if r != k {
                let by = row[k] / lead[k];
                for (value, lead) in row.iter_mut().zip(lead) {
                    *value -= by * lead;
                }
            }
        }
    }
    Some(std::array::from_fn(|k| sums[k][N] / sums[k][k]))
}

/// The three ways a symmetric matrix stretches along and by how much, the
/// least first (Jacobi's turns).
fn own_ways(mut m: [[f64; 3]; 3]) -> ([f64; 3], [Vec3; 3]) {
    let mut ways = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..32 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-15 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = theta.signum() / (theta.abs() + theta.hypot(1.0));
            let cos = 1.0 / t.hypot(1.0);
            let sin = t * cos;
            for row in &mut m {
                (row[p], row[q]) = (cos * row[p] - sin * row[q], sin * row[p] + cos * row[q]);
            }
            let (a, b) = (m[p], m[q]);
            m[p] = along(scale(a, cos), b, -sin);
            m[q] = along(scale(a, sin), b, cos);
            let (a, b) = (ways[p], ways[q]);
            ways[p] = along(scale(a, cos), b, -sin);
            ways[q] = along(scale(a, sin), b, cos);
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b]));
    (order.map(|k| m[k][k]), order.map(|k| ways[k]))
}

/// How well two fittings go together; none when they do not
/// (`ultra_pair_score`): round ones of nearly one radius before any faces,
/// faces the more the larger and the more alike in size.
fn suits(fixed: &Fitting, moving: &Fitting) -> Option<f64> {
    let radii = match (fixed, moving) {
        (Fitting::Face { area: a, .. }, Fitting::Face { area: b, .. }) => {
            let (least, most) = (a.min(*b), a.max(*b));
            return Some(least * (least / most).powi(2));
        }
        (Fitting::Ball { radius: a, .. }, Fitting::Ball { radius: b, .. }) => (*a, *b),
        (
            Fitting::Rim { radius: a, .. } | Fitting::Shaft { radius: a, .. },
            Fitting::Rim { radius: b, .. } | Fitting::Shaft { radius: b, .. },
        ) => (*a, *b),
        _ => return None,
    };
    let (least, apart) = (radii.0.min(radii.1), (radii.0 - radii.1).abs());
    (least >= LEAST_RADIUS && apart <= (0.15 * least).max(0.6))
        .then_some(ROUND + least * 10.0 - apart * 100.0)
}

/// How the part with the fittings `moving` is put to the one with `fixed`,
/// by the pair that goes together best; none when no pair does.
///
/// Often several pairs do equally: both ends of a hole, the two sides of a
/// lid. The reference takes the first its mesh has. Here it is the one that
/// brings the parts nearest (a peg goes into its hole and does not stand on
/// it), then the higher on the part that stays, then the least turn.
///
/// What was used of `fixed` is taken out of it: the next part put there
/// would be in this one, as it is in the reference.
pub fn fit(fixed: &mut Fittings, moving: &Fittings) -> Option<Transform> {
    let (at, to) = {
        let (one, other) = best_pair(fixed, moving)?;
        (
            fixed.all.iter().position(|held| held == one)?,
            put(one, other),
        )
    };
    let used = fixed.all.swap_remove(at);
    fixed.all.retain(|held| !used.is_at(held));
    Some(to)
}

fn best_pair<'a>(fixed: &'a Fittings, moving: &'a Fittings) -> Option<(&'a Fitting, &'a Fitting)> {
    // Gone through twice and not kept: two scans have a great many.
    let pairs = || {
        (fixed.all.iter()).flat_map(|one| {
            (moving.all.iter()).filter_map(move |other| Some((suits(one, other)?, one, other)))
        })
    };
    let best = pairs().map(|(score, ..)| score).fold(0.0, f64::max);
    let slack = if best >= ROUND { 0.01 } else { best * 1e-4 };
    let mut chosen: Option<([i64; 3], &Fitting, &Fitting)> = None;
    let alike = pairs().filter(|(score, ..)| *score >= best - slack);
    for (_, one, other) in alike.take(MOST_ALIKE) {
        let to = laid(one, other);
        let round = |value: f64| (value * 1e3).round() as i64;
        let apart = round(distance(fixed.middle, to.apply(moving.middle)));
        let turn = -(0..3).map(|k| to.rows[k][k]).sum::<f64>();
        let rank = [apart, -round(one.line().1[2]), round(turn)];
        if chosen.is_none_or(|(least, ..)| rank < least) {
            chosen = Some((rank, one, other));
        }
    }
    chosen.map(|(_, one, other)| (one, other))
}

impl Fitting {
    /// Whether another is of the same hole, shaft or ball: about the same
    /// line, or the same middle.
    fn is_at(&self, other: &Fitting) -> bool {
        let centred = |of: &Fitting| matches!(of, Fitting::Ball { .. });
        if matches!(self, Fitting::Face { .. })
            || matches!(other, Fitting::Face { .. })
            || centred(self) != centred(other)
        {
            return false;
        }
        let ((way, at, _), (theirs, on, _)) = (self.line(), other.line());
        let to = sub(on, at);
        let off = match centred(self) {
            true => to,
            false => along(to, way, -dot(to, way)),
        };
        length(off) < 0.05 && length(cross(way, theirs)) < 0.01
    }

    /// Which way it faces, where it is, and whether it faces the other way
    /// as well.
    fn line(&self) -> (Vec3, Vec3, bool) {
        match self {
            Fitting::Face { normal, centre, .. } => (*normal, *centre, false),
            Fitting::Rim { axis, centre, .. } => (*axis, *centre, false),
            Fitting::Shaft { axis, on, .. } => (*axis, *on, true),
            Fitting::Ball { centre, .. } => ([0.0, 0.0, 1.0], *centre, true),
        }
    }
}

/// `moving` laid against `fixed`, still free to turn there
/// (`ultra_mate_delta`).
fn laid(fixed: &Fitting, moving: &Fitting) -> Transform {
    let ((way, at, one), (mut other, from, two)) = (fixed.line(), moving.line());
    if let Fitting::Ball { .. } = moving {
        return Transform::translation(sub(at, from));
    }
    // A shaft's axis has no way round of its own: the lesser turn.
    if (one || two) && dot(way, other) > 0.0 {
        other = scale(other, -1.0);
    }
    face_to_face((way, at), (other, from))
}

/// The same, faces turned to where their outlines lie one in the other
/// (`ultra_mate_delta_feat`).
fn put(fixed: &Fitting, moving: &Fitting) -> Transform {
    let laid = laid(fixed, moving);
    let (Fitting::Face { outline: a, .. }, Fitting::Face { outline: b, .. }) = (fixed, moving)
    else {
        return laid;
    };
    let (way, at, _) = fixed.line();
    let b: Vec<Vec3> = b.iter().map(|corner| laid.apply(*corner)).collect();
    match crate::fit::roll_to_outline((way, at), a, &b) {
        Some(roll) if roll.abs() > 1e-9 => laid.then(&spin((way, at), roll)),
        _ => laid,
    }
}
