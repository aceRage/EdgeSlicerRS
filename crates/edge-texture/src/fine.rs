//! The surface cut finely enough to carry an image, and moved by it
//! (TextureBakeSubdivide.cpp, TextureBakeFlip.cpp, TextureBakeDisplace.cpp).
//!
//! The reference works on loose triangles whose corners it matches by
//! place at every step, and mends what comes apart at the end. Here a
//! corner is one corner for every triangle that has it, so nothing can.

use rayon::prelude::*;

use crate::vec3::{Vec3, across, add, along, cross, dot, length, middle, sub, unit};

/// How often edges are halved, at most.
const PASSES: usize = 64;
/// How many triangles there may be before a mesh is moved: what fits in
/// memory with all that is worked out for each.
pub(crate) const MOST: usize = 4_000_000;

pub(crate) struct Fine {
    pub at: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// Which of the mesh's triangles each is a piece of.
    pub of: Vec<u32>,
    /// Whether it moves.
    pub moves: Vec<bool>,
}

/// Whether what moves comes within so many mm of a place.
pub(crate) type Near<'a> = dyn Fn(Vec3, f64) -> bool + Sync + 'a;
/// The height at a place, for the normal there.
pub(crate) type Height<'a> = dyn Fn(Vec3, Vec3) -> f64 + Sync + 'a;

fn edge(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// The three edges of a triangle, each from a corner to the next.
fn edges([a, b, c]: [u32; 3]) -> [(u32, u32); 3] {
    [edge(a, b), edge(b, c), edge(c, a)]
}

/// The edges of a mesh by number: one for all the triangles that share it.
struct Sides {
    /// Of each triangle, in the order of [`edges`].
    edges: Vec<[u32; 3]>,
    /// Where each edge begins in `all`, and where the last ends.
    first: Vec<u32>,
    /// The edge, and its triangle.
    all: Vec<(u64, u32)>,
}

impl Sides {
    fn of(triangles: &[[u32; 3]]) -> Self {
        let mut all: Vec<(u64, u32)> = (triangles.par_iter().enumerate())
            .flat_map_iter(|(t, triangle)| {
                edges(*triangle).map(|(a, b)| (u64::from(a) << 32 | u64::from(b), t as u32))
            })
            .collect();
        all.par_sort_unstable();
        let mut first = Vec::new();
        let mut numbers = vec![[0; 3]; triangles.len()];
        for (at, (edge, t)) in all.iter().enumerate() {
            if at == 0 || all[at - 1].0 != *edge {
                first.push(at as u32);
            }
            for (k, (a, b)) in edges(triangles[*t as usize]).into_iter().enumerate() {
                if u64::from(a) << 32 | u64::from(b) == *edge {
                    numbers[*t as usize][k] = first.len() as u32 - 1;
                }
            }
        }
        first.push(all.len() as u32);
        Self {
            edges: numbers,
            first,
            all,
        }
    }

    /// The triangles at an edge.
    fn at(&self, edge: u32) -> impl Iterator<Item = usize> + '_ {
        let edge = edge as usize;
        (self.all[self.first[edge] as usize..self.first[edge + 1] as usize].iter())
            .map(|(_, t)| *t as usize)
    }
}

impl Fine {
    fn corners(&self, triangle: [u32; 3]) -> [Vec3; 3] {
        triangle.map(|v| self.at[v as usize])
    }

    /// Halves the longest edge of every triangle that has one longer than
    /// `most`, until none has. A triangle that would be cut across a
    /// shorter edge is cut across its longest first, and so is the one
    /// behind that: no corner gets sharper than half of what it was, where
    /// the long thin triangles round a cylinder would else become ever
    /// more and ever thinner ones (the reference halves every long edge
    /// at once, and collapses the slivers afterwards).
    ///
    /// Only what comes near what moves is cut, if `near` tells, and what
    /// lies round it by steps, larger the farther it is; without it what
    /// does not move is only cut where an edge it shares is. False when it
    /// stopped for the number of triangles.
    pub fn refine(&mut self, most: f64, near: Option<&Near<'_>>) -> bool {
        for _ in 0..PASSES {
            let sides = Sides::of(&self.triangles);
            let cuts: Vec<(u8, bool)> = (self.triangles.par_iter().zip(&self.moves))
                .map(|(triangle, moves)| {
                    let mut longest = (0.0, (0, 0), 0);
                    let mut want = false;
                    for (k, (a, b)) in edges(*triangle).into_iter().enumerate() {
                        let (from, to) = (self.at[a as usize], self.at[b as usize]);
                        let long = length(sub(from, to));
                        if (long, (a, b)) > (longest.0, longest.1) {
                            longest = (long, (a, b), k as u8);
                        }
                        // Half its length is less for where its nearest
                        // point is: rather halved than not.
                        want |= *moves
                            && long > most
                            && near.is_none_or(|near| {
                                near(middle(from, to), 0.5 * long + (long - most))
                            });
                    }
                    (longest.2, want)
                })
                .collect();
            let longest = |t: usize| sides.edges[t][usize::from(cuts[t].0)];
            let mut halved = vec![false; sides.first.len() - 1];
            let mut reached = Vec::new();
            for (t, (_, want)) in cuts.iter().enumerate() {
                let edge = longest(t);
                if *want && !std::mem::replace(&mut halved[edge as usize], true) {
                    reached.push(edge);
                }
            }
            if reached.is_empty() {
                return true;
            }
            let mut more = 0;
            while let Some(edge) = reached.pop() {
                for t in sides.at(edge) {
                    more += 1;
                    let next = longest(t);
                    if (self.moves[t] || near.is_some())
                        && !std::mem::replace(&mut halved[next as usize], true)
                    {
                        reached.push(next);
                    }
                }
            }
            // All of a pass or none of it.
            if self.triangles.len() + more > MOST {
                return false;
            }
            self.halve(&sides, &halved, more);
        }
        true
    }

    fn halve(&mut self, sides: &Sides, halved: &[bool], more: usize) {
        let many = self.triangles.len() + more;
        let mut triangles = Vec::with_capacity(many);
        let (mut of, mut moves) = (Vec::with_capacity(many), Vec::with_capacity(many));
        let mut places = vec![0; halved.len()];
        let at = &mut self.at;
        for (t, triangle) in self.triangles.iter().enumerate() {
            // The corners in the order of the triangles, so that the same
            // mesh always comes out the same.
            let mut cut = [None; 3];
            for (k, (a, b)) in edges(*triangle).into_iter().enumerate() {
                let edge = sides.edges[t][k] as usize;
                if halved[edge] {
                    if places[edge] == 0 {
                        places[edge] = at.len() as u32;
                        at.push(middle(at[a as usize], at[b as usize]));
                    }
                    cut[k] = Some(places[edge]);
                }
            }
            let [a, b, c] = *triangle;
            let before = triangles.len();
            match cut {
                [None, None, None] => triangles.push([a, b, c]),
                [Some(ab), Some(bc), Some(ca)] => {
                    triangles.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
                }
                [Some(m), None, None] => triangles.extend([[a, m, c], [m, b, c]]),
                [None, Some(m), None] => triangles.extend([[b, m, a], [m, c, a]]),
                [None, None, Some(m)] => triangles.extend([[c, m, b], [m, a, b]]),
                _ => {
                    // The corner between the two halved edges, and the
                    // four-sided rest by its shorter diagonal.
                    let [tip, next, last, on, back] = match cut {
                        [None, Some(bc), Some(ca)] => [c, a, b, ca, bc],
                        [Some(ab), None, Some(ca)] => [a, b, c, ab, ca],
                        [Some(ab), Some(bc), _] => [b, c, a, bc, ab],
                        _ => unreachable!("two edges are halved"),
                    };
                    let far = |a: u32, b: u32| length(sub(at[a as usize], at[b as usize]));
                    triangles.push([tip, on, back]);
                    if far(on, last) <= far(next, back) {
                        triangles.extend([[on, next, last], [on, last, back]]);
                    } else {
                        triangles.extend([[on, next, back], [next, last, back]]);
                    }
                }
            }
            for _ in before..triangles.len() {
                of.push(self.of[t]);
                moves.push(self.moves[t]);
            }
        }
        (self.triangles, self.of, self.moves) = (triangles, of, moves);
    }

    /// Only what is painted moves: pieces of a triangle that is painted in
    /// part are asked for one by one.
    pub fn keep_painted(&mut self, painted: &(dyn Fn(Vec3) -> bool + Sync)) {
        self.moves = (self.triangles.par_iter().zip(&self.moves))
            .map(|(triangle, moves)| {
                let [a, b, c] = self.corners(*triangle);
                *moves && painted(add(add(a, b), c).map(|c| c / 3.0))
            })
            .collect();
    }

    /// Each corner's normal: of the triangles round it, by their areas.
    pub fn normals(&self) -> Vec<Vec3> {
        let mut out = vec![[0.0; 3]; self.at.len()];
        for triangle in &self.triangles {
            let normal = across(self.corners(*triangle));
            for v in triangle {
                out[*v as usize] = add(out[*v as usize], normal);
            }
        }
        (out.into_iter())
            .map(|normal| unit(normal).unwrap_or([0.0, 0.0, 1.0]))
            .collect()
    }

    /// Turns the diagonal two triangles meet at where the other one
    /// follows the heights better, so that a step in the image runs along
    /// edges and does not come out as a saw (`flip_edges_to_height`).
    pub fn follow(&mut self, height: &Height<'_>) {
        const PASSES: usize = 3;
        const LEAST: f64 = 0.02;
        const FLAT: f64 = 0.985;
        let normals = self.normals();
        let heights: Vec<f64> = (self.at.par_iter().zip(&normals))
            .map(|(at, normal)| height(*at, *normal))
            .collect();
        let (low, high) = (heights.iter()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
            (l.min(*v), h.max(*v))
        });
        let least = LEAST * (high - low);
        if least.is_nan() || least <= 0.0 {
            return;
        }
        for _ in 0..PASSES {
            let mut sides: Vec<((u32, u32), u32)> = (self.triangles.iter().enumerate())
                .filter(|(t, _)| self.moves[*t])
                .flat_map(|(t, triangle)| {
                    let of = edges(*triangle);
                    (0..3).map(move |k| (of[k], (t * 3 + k) as u32))
                })
                .collect();
            sides.par_sort_unstable();
            let pairs: Vec<[u32; 2]> = (sides.chunk_by(|a, b| a.0 == b.0))
                .filter(|same| same.len() == 2)
                .map(|same| [same[0].1, same[1].1])
                .collect();
            // Corner a to corner c is the diagonal, b and d the other two.
            let around = |[one, two]: [u32; 2]| {
                let corner = |side: u32, on: u32| {
                    self.triangles[side as usize / 3][(side as usize % 3 + on as usize) % 3]
                };
                [
                    corner(one, 0),
                    corner(two, 2),
                    corner(one, 1),
                    corner(one, 2),
                ]
            };
            let gain = |pair: [u32; 2]| -> Option<f64> {
                let [t1, t2] = pair.map(|side| side as usize / 3);
                if self.of[t1] != self.of[t2] {
                    return None;
                }
                let [a, d, c, b] = around(pair);
                // Round the same way, and not the same triangle twice.
                if b == d || self.triangles[t2][pair[1] as usize % 3] != c {
                    return None;
                }
                let of = [a, b, c, d].map(|v| heights[v as usize]);
                let top = of.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let foot = of.iter().copied().fold(f64::INFINITY, f64::min);
                if top - foot < least {
                    return None;
                }
                let [n1, n2] = [t1, t2].map(|t| across(self.corners(self.triangles[t])));
                let (l1, l2) = (length(n1), length(n2));
                if l1 <= 0.0 || l2 <= 0.0 || dot(n1, n2) < FLAT * l1 * l2 {
                    return None;
                }
                let up = unit(add(n1, n2))?;
                let [pa, pb, pc, pd] = [a, b, c, d].map(|v| self.at[v as usize]);
                let m1 = dot(cross(sub(pd, pa), sub(pb, pa)), up);
                let m2 = dot(cross(sub(pc, pd), sub(pb, pd)), up);
                let old = l1 + l2;
                if m1 < 0.05 * old || m2 < 0.05 * old || (m1 + m2 - old).abs() > 0.02 * old {
                    return None;
                }
                let off = |u: u32, w: u32| {
                    let (u, w) = (u as usize, w as usize);
                    let normal = unit(add(normals[u], normals[w])).unwrap_or(up);
                    let there = height(middle(self.at[u], self.at[w]), normal);
                    (there - (heights[u] + heights[w]) / 2.0).abs()
                };
                Some(off(a, c) - off(b, d)).filter(|gain| *gain >= least)
            };
            let mut found: Vec<(f64, [u32; 2])> = (pairs.par_iter())
                .filter_map(|pair| gain(*pair).map(|gain| (gain, *pair)))
                .collect();
            found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut taken = vec![false; self.triangles.len()];
            let turned: Vec<_> = (found.into_iter())
                .filter_map(|(_, pair)| {
                    let [t1, t2] = pair.map(|side| side as usize / 3);
                    let free = !taken[t1] && !taken[t2];
                    (taken[t1], taken[t2]) = (true, true);
                    free.then(|| (t1, t2, around(pair)))
                })
                .collect();
            if turned.is_empty() {
                break;
            }
            for (t1, t2, [a, d, c, b]) in turned {
                self.triangles[t1] = [a, d, b];
                self.triangles[t2] = [d, c, b];
            }
        }
    }

    /// Moves every corner of what moves along its normal by the height
    /// there; those shared with what does not stay, so that nothing opens
    /// (`apply_displacement`).
    pub fn displace(&mut self, height: &Height<'_>) {
        const SMOOTH: usize = 32;
        let normals = self.normals();
        let mut held = vec![false; self.at.len()];
        let mut free = vec![false; self.at.len()];
        for (triangle, moves) in self.triangles.iter().zip(&self.moves) {
            let of = if *moves { &mut free } else { &mut held };
            for v in triangle {
                of[*v as usize] = true;
            }
        }
        // The normals the image is laid on by, evened out: a crease's
        // middle row would else be half of one side's image and half of
        // the other's, and match neither.
        let mut ends: Vec<(u32, u32)> = (self.triangles.iter())
            .flat_map(|[a, b, c]| [(*a, *b), (*b, *a), (*b, *c), (*c, *b), (*c, *a), (*a, *c)])
            .collect();
        ends.par_sort_unstable();
        let mut start = vec![0usize; self.at.len() + 1];
        for (from, _) in &ends {
            start[*from as usize + 1] += 1;
        }
        for k in 1..start.len() {
            start[k] += start[k - 1];
        }
        let mut even = normals.clone();
        for _ in 0..SMOOTH {
            even = (0..even.len())
                .into_par_iter()
                .map(|v| {
                    let sum = (ends[start[v]..start[v + 1]].iter())
                        .fold([0.0; 3], |sum, (_, to)| add(sum, even[*to as usize]));
                    unit(sum).unwrap_or(even[v])
                })
                .collect();
        }
        self.at = (self.at.par_iter().enumerate())
            .map(|(v, at)| {
                if !free[v] || held[v] {
                    return *at;
                }
                along(*at, normals[v], height(*at, even[v]))
            })
            .collect();
    }

    /// Nothing goes under the model's own foot, and what is within
    /// `close` of it is laid flat on it, unless that would turn a triangle
    /// over (`clamp_below_bottom`, `snap_bottom_to_flat`).
    pub fn stand(&mut self, foot: f64, close: f64) {
        for at in &mut self.at {
            at[2] = at[2].max(foot);
        }
        let mut lay: Vec<bool> = (self.at.iter())
            .map(|at| at[2] > foot && at[2] - foot <= close)
            .collect();
        for triangle in &self.triangles {
            if !triangle.iter().any(|v| lay[*v as usize]) {
                continue;
            }
            let was = self.corners(*triangle);
            let now: [Vec3; 3] = std::array::from_fn(|k| match lay[triangle[k] as usize] {
                true => [was[k][0], was[k][1], foot],
                false => was[k],
            });
            let (before, after) = (across(was), across(now));
            let (l0, l1) = (length(before), length(after));
            if l1 <= 1e-3 * l0 || dot(before, after) < 0.25 * l0 * l1 {
                for v in triangle {
                    lay[*v as usize] = false;
                }
            }
        }
        for (at, lay) in self.at.iter_mut().zip(lay) {
            if lay {
                at[2] = foot;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// A sheet 10 mm square, of two triangles, the second not moving.
    fn sheet() -> Fine {
        Fine {
            at: vec![
                [0.0; 3],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            of: vec![0, 1],
            moves: vec![true, false],
        }
    }

    fn area(fine: &Fine, of: u32) -> f64 {
        (fine.triangles.iter().zip(&fine.of))
            .filter(|(_, from)| **from == of)
            .map(|(t, _)| across(fine.corners(*t))[2] / 2.0)
            .sum()
    }

    /// Every edge is of two triangles, or on the sheet's own edge.
    fn whole(fine: &Fine) {
        let mut count: HashMap<(u32, u32), usize> = HashMap::new();
        for triangle in &fine.triangles {
            for edge in edges(*triangle) {
                *count.entry(edge).or_default() += 1;
            }
        }
        for ((a, b), many) in count {
            let [a, b] = [a, b].map(|v| fine.at[v as usize]);
            let rim = (0..2).any(|k| a[k] == b[k] && (a[k] == 0.0 || a[k] == 10.0));
            assert_eq!(many, if rim { 1 } else { 2 }, "{a:?} {b:?}");
        }
    }

    #[test]
    fn long_edges_are_halved_and_nothing_opens() {
        let mut fine = sheet();
        assert!(fine.refine(1.0, None));
        whole(&fine);
        for (triangle, moves) in fine.triangles.iter().zip(&fine.moves) {
            for (a, b) in edges(*triangle) {
                let long = length(sub(fine.at[a as usize], fine.at[b as usize]));
                assert!(!moves || long <= 1.0);
            }
        }
        assert!((area(&fine, 0) - 50.0).abs() < 1e-9 && (area(&fine, 1) - 50.0).abs() < 1e-9);
        // What does not move is cut by steps when it is told where to.
        let count = |fine: &Fine| fine.moves.iter().filter(|moves| !**moves).count();
        let mut graded = sheet();
        let near = |at: Vec3, by: f64| (at[1] - at[0]) / 2f64.sqrt() <= by;
        assert!(graded.refine(1.0, Some(&near)));
        whole(&graded);
        assert!(count(&graded) > 20, "{} {}", count(&graded), count(&fine));
        assert!((area(&graded, 1) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn a_step_is_followed_and_the_edge_of_what_moves_stays() {
        let step = |at: Vec3, _: Vec3| f64::from(u8::from(at[0] + at[1] > 9.6));
        let mut fine = sheet();
        fine.moves = vec![true; 2];
        fine.refine(1.0, None);
        let before = fine.triangles.clone();
        fine.follow(&step);
        assert_ne!(before, fine.triangles);
        whole(&fine);
        let mut fine = sheet();
        fine.refine(1.0, None);
        fine.displace(&|_, _| 0.5);
        for (v, at) in fine.at.iter().enumerate() {
            let held = (fine.triangles.iter().zip(&fine.moves))
                .any(|(t, moves)| !moves && t.contains(&(v as u32)));
            assert!((at[2] - if held { 0.0 } else { 0.5 }).abs() < 1e-12);
        }
        // Down again it goes no lower than the foot.
        fine.displace(&|_, _| -2.0);
        fine.stand(0.0, 0.1);
        assert!(fine.at.iter().all(|at| at[2] == 0.0));
    }

    #[test]
    fn a_long_thin_triangle_is_not_cut_into_thinner_ones() {
        // One of the side of a cylinder: 1 mm wide, 30 mm high.
        let mut fine = Fine {
            at: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 30.0, 0.0]],
            triangles: vec![[0, 1, 2]],
            of: vec![0],
            moves: vec![true],
        };
        assert!(fine.refine(0.25, None));
        let even = 0.25 * 0.25 * 3f64.sqrt() / 4.0;
        let least = 15.0 / even;
        let many = fine.triangles.len() as f64;
        // Every long edge halved at once made some twenty times as many.
        assert!(many < 6.0 * least, "{many} triangles, at least {least}");
        for t in &fine.triangles {
            let long = |(a, b): (u32, u32)| length(sub(fine.at[a as usize], fine.at[b as usize]));
            assert!(edges(*t).into_iter().all(|edge| long(edge) <= 0.25));
        }
    }
}
