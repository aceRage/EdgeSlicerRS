//! Which triangles are flattened together (`segment_into_charts`).

use std::collections::{BTreeMap, HashMap};

use super::Patch;
use crate::vec3::{Vec3, across, add, dot, length, sub, unit};

/// How often a piece that cannot be laid flat is cut in two at most.
const MOST_CUTS: u32 = 8;
/// A hundred degrees: past that from the middle way a piece would fold
/// over itself.
const FOLDS: f64 = -0.17;

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Whether triangles make one disk: one rim, no hole, and no edge of three.
/// `corners` is more than any number in them.
pub(super) fn is_disk(corners: usize, triangles: &[[u32; 3]]) -> bool {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::with_capacity(triangles.len() * 2);
    let mut seen = vec![false; corners];
    for [a, b, c] in triangles {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            *edges.entry(key(*from, *to)).or_default() += 1;
            seen[*from as usize] = true;
        }
    }
    let used = seen.iter().filter(|seen| **seen).count();
    if used + triangles.len() != edges.len() + 1 || edges.values().any(|many| *many > 2) {
        return false;
    }
    // Along the rim from one of its corners all of it is met.
    let mut rim: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut long = 0;
    for ((a, b), _) in edges.iter().filter(|(_, many)| **many == 1) {
        rim.entry(*a).or_default().push(*b);
        rim.entry(*b).or_default().push(*a);
        long += 1;
    }
    if long == 0 || rim.values().any(|next| next.len() != 2) {
        return false;
    }
    let Some(start) = rim.keys().copied().next() else {
        return false;
    };
    let (mut before, mut now, mut walked) = (u32::MAX, start, 0);
    loop {
        let next = &rim[&now];
        let to = if next[0] == before { next[1] } else { next[0] };
        (before, now) = (now, to);
        walked += 1;
        if now == start || walked > long {
            return walked == long;
        }
    }
}

/// The way in which places differ most, and by how much of their square.
fn widest(of: &[Vec3]) -> (Vec3, Vec3, f64) {
    let many = of.len() as f64;
    let middle = of
        .iter()
        .fold([0.0; 3], |sum, at| add(sum, *at))
        .map(|c| c / many);
    let mut m = [[0.0; 3]; 3];
    for at in of {
        let by = sub(*at, middle);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += by[i] * by[j] / many;
            }
        }
    }
    // Turned until nothing is beside the diagonal (Jacobi).
    let mut ways = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-15 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for row in &mut m {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
            let (a, b) = (m[p], m[q]);
            m[p] = std::array::from_fn(|k| c * a[k] - s * b[k]);
            m[q] = std::array::from_fn(|k| s * a[k] + c * b[k]);
            let (a, b): (Vec3, Vec3) = (ways[p], ways[q]);
            ways[p] = std::array::from_fn(|k| c * a[k] - s * b[k]);
            ways[q] = std::array::from_fn(|k| s * a[k] + c * b[k]);
        }
    }
    let most = (0..3).fold(0, |most, k| if m[k][k] > m[most][most] { k } else { most });
    (middle, ways[most], m[most][most])
}

struct Flat<'a> {
    patch: &'a Patch,
    normals: Vec<Option<Vec3>>,
}

impl Flat<'_> {
    fn corners(&self, face: u32) -> [Vec3; 3] {
        self.patch.triangles[face as usize].map(|v| self.patch.at[v as usize])
    }

    /// `chart_is_flattenable`: a disk no way of which is far from the
    /// middle one.
    fn lies(&self, faces: &[u32]) -> bool {
        let mut number = HashMap::new();
        let own: Vec<[u32; 3]> = (faces.iter())
            .map(|face| {
                self.patch.triangles[*face as usize].map(|v| {
                    let next = number.len() as u32;
                    *number.entry(v).or_insert(next)
                })
            })
            .collect();
        if !is_disk(number.len(), &own) {
            return false;
        }
        let normals = || faces.iter().filter_map(|face| self.normals[*face as usize]);
        let sum = normals().fold([0.0; 3], add);
        match unit(sum).filter(|_| length(sum) > 1e-6) {
            Some(middle) => normals().all(|normal| dot(normal, middle) >= FOLDS),
            None => false,
        }
    }

    /// `split_chart_sides`: a tube lengthwise, a ball in two halves; what
    /// is flat, as a ring, across its longest way.
    fn sides(&self, faces: &[u32]) -> Vec<bool> {
        let facing: Vec<Vec3> = (faces.iter())
            .map(|face| self.normals[*face as usize].unwrap_or([0.0, 0.0, 1.0]))
            .collect();
        let (mut of, mut found) = (facing.clone(), widest(&facing));
        if found.2 < 1e-3 {
            of = (faces.iter())
                .map(|face| {
                    let [a, b, c] = self.corners(*face);
                    add(add(a, b), c).map(|c| c / 3.0)
                })
                .collect();
            found = widest(&of);
        }
        let (middle, way, _) = found;
        of.iter()
            .map(|at| dot(sub(*at, middle), way) > 0.0)
            .collect()
    }
}

/// The triangles of each piece, those of each in order, the pieces by the
/// first of theirs. Triangles go together over an edge that is no sharper
/// than `angle` degrees and no seam; a piece that could not be laid flat is
/// cut in two until it can.
pub(super) fn pieces(patch: &Patch, angle: f64) -> Vec<Vec<u32>> {
    let many = patch.triangles.len();
    let mut on: BTreeMap<(u32, u32), (u32, Option<u32>)> = BTreeMap::new();
    for (face, [a, b, c]) in patch.triangles.iter().enumerate() {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            on.entry(key(*from, *to))
                .and_modify(|(_, other)| *other = Some(face as u32))
                .or_insert((face as u32, None));
        }
    }
    let flat = Flat {
        patch,
        normals: (0..many)
            .map(|face| {
                let own = patch.triangles[face].map(|v| patch.at[v as usize]);
                unit(across(own)).filter(|_| length(across(own)) > 1e-12)
            })
            .collect(),
    };
    let least = angle.clamp(0.0, 180.0).to_radians().cos() - 1e-9;
    let mut beside: Vec<Vec<u32>> = vec![Vec::new(); many];
    for (edge, (one, other)) in &on {
        let Some(other) = other.filter(|other| other != one) else {
            continue;
        };
        // One with no area is as flat as what it is beside.
        let bend = match (flat.normals[*one as usize], flat.normals[other as usize]) {
            (Some(a), Some(b)) => dot(a, b),
            _ => 1.0,
        };
        if bend >= least && !patch.seams.contains(edge) {
            beside[*one as usize].push(other);
            beside[other as usize].push(*one);
        }
    }

    let mut group = vec![0u32; many];
    let mut next_group = 1;
    let mut met = vec![0u32; many];
    let mut pass = 0;
    let mut together = |faces: &[u32], group: &[u32]| -> Vec<Vec<u32>> {
        pass += 1;
        let mut out = Vec::new();
        for seed in faces {
            if met[*seed as usize] == pass {
                continue;
            }
            met[*seed as usize] = pass;
            let mut piece = vec![*seed];
            let mut done = 0;
            while let Some(face) = piece.get(done).copied() {
                done += 1;
                for to in &beside[face as usize] {
                    if met[*to as usize] != pass && group[*to as usize] == group[face as usize] {
                        met[*to as usize] = pass;
                        piece.push(*to);
                    }
                }
            }
            piece.sort_unstable();
            out.push(piece);
        }
        out
    };
    let all: Vec<u32> = (0..many as u32).collect();
    let mut left: Vec<(Vec<u32>, u32)> = (together(&all, &group).into_iter())
        .map(|piece| (piece, 0))
        .collect();
    let mut out = Vec::new();
    while let Some((faces, cuts)) = left.pop() {
        if faces.len() < 2 || cuts >= MOST_CUTS || flat.lies(&faces) {
            out.push(faces);
            continue;
        }
        let sides = flat.sides(&faces);
        let half = |of: bool| -> Vec<u32> {
            (faces.iter().zip(&sides))
                .filter(|(_, side)| **side == of)
                .map(|(face, _)| *face)
                .collect()
        };
        let halves = [half(false), half(true)];
        if halves.iter().any(Vec::is_empty) {
            out.push(faces);
            continue;
        }
        for half in halves {
            for face in &half {
                group[*face as usize] = next_group;
            }
            next_group += 1;
            left.extend((together(&half, &group).into_iter()).map(|piece| (piece, cuts + 1)));
        }
    }
    out.sort_by_key(|faces| faces[0]);
    out
}
