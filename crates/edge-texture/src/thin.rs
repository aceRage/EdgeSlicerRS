//! Fewer triangles where the finely cut surface came out flat
//! (TextureBakeDecimate.cpp).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::Cancelled;
use crate::fine::Fine;
use crate::vec3::{Vec3, across, dot, length};

/// The planes a corner has stood for, as the sum of the squares of the
/// distances to them (Garland and Heckbert's quadric).
#[derive(Clone, Copy, Default)]
struct Planes([f64; 10]);

impl Planes {
    fn of(corners: [Vec3; 3]) -> Self {
        let normal = across(corners);
        let long = length(normal);
        if long <= 0.0 {
            return Self::default();
        }
        let [a, b, c] = normal.map(|c| c / long);
        let d = -(a * corners[0][0] + b * corners[0][1] + c * corners[0][2]);
        Self([
            a * a,
            a * b,
            a * c,
            a * d,
            b * b,
            b * c,
            b * d,
            c * c,
            c * d,
            d * d,
        ])
    }

    fn and(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] + other.0[k]))
    }

    fn at(&self, [x, y, z]: Vec3) -> f64 {
        let m = &self.0;
        let square = m[0] * x * x + m[4] * y * y + m[7] * z * z + m[9];
        let mixed = m[1] * x * y + m[2] * x * z + m[3] * x + m[5] * y * z + m[6] * y + m[8] * z;
        (square + 2.0 * mixed).max(0.0)
    }
}

/// A corner that may go: what it costs (as the bits of a number that is not
/// below zero, which sort as it does), the corner, and which look at it
/// this was.
type Candidate = Reverse<(u64, u32, u32)>;

impl Fine {
    /// Takes corners away, the one that is missed least first, each laid
    /// onto a neighbour: all that leave the surface within `slack` mm of
    /// where it was, and more while there are more than `most` triangles
    /// that move. What does not move stays as it is, and so does its edge,
    /// and the edge between triangles of different `marks` (one for each).
    /// `stop` is asked now and then. Answers how many that move there would
    /// be with nothing but `slack` lost.
    pub fn thin(
        &mut self,
        marks: &mut Vec<u32>,
        slack: f64,
        most: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<usize, Cancelled> {
        let mut left = self.moves.iter().filter(|moves| **moves).count();
        let mut round: Vec<Vec<u32>> = vec![Vec::new(); self.at.len()];
        let mut planes = vec![Planes::default(); self.at.len()];
        let mut held = vec![false; self.at.len()];
        let mut seen: Vec<Option<u32>> = vec![None; self.at.len()];
        for (t, triangle) in self.triangles.iter().enumerate() {
            let plane = Planes::of(triangle.map(|v| self.at[v as usize]));
            for v in triangle.map(|v| v as usize) {
                if self.moves[t] {
                    round[v].push(t as u32);
                    planes[v] = planes[v].and(&plane);
                    held[v] |= *seen[v].get_or_insert(marks[t]) != marks[t];
                } else {
                    held[v] = true;
                }
            }
        }
        let mut gone = vec![false; self.triangles.len()];
        let mut looks = vec![0u32; self.at.len()];
        let mut heap: BinaryHeap<Candidate> = BinaryHeap::new();
        let mut near = Vec::new();
        for (v, held) in held.iter().enumerate() {
            if !held
                && let Some((cost, _)) = self.onto(v as u32, &round, &planes, &mut near)
            {
                heap.push(Reverse((cost.to_bits(), v as u32, 0)));
            }
        }
        let mut takes = None;
        let mut turns = 0u32;
        while let Some(Reverse((cost, v, look))) = heap.pop() {
            turns = turns.wrapping_add(1);
            if turns.is_multiple_of(4096) && stop() {
                return Err(Cancelled);
            }
            if looks[v as usize] != look || round[v as usize].is_empty() {
                continue;
            }
            if f64::from_bits(cost) > slack * slack {
                takes.get_or_insert(left);
                if left <= most {
                    break;
                }
            }
            let Some((_, to)) = self.onto(v, &round, &planes, &mut near) else {
                continue;
            };
            let ring = std::mem::take(&mut round[v as usize]);
            for t in ring {
                let triangle = self.triangles[t as usize];
                if triangle.contains(&to) {
                    gone[t as usize] = true;
                    left -= 1;
                    for other in triangle {
                        round[other as usize].retain(|of| *of != t);
                    }
                } else {
                    self.triangles[t as usize] = triangle.map(|c| if c == v { to } else { c });
                    round[to as usize].push(t);
                }
            }
            planes[to as usize] = planes[to as usize].and(&planes[v as usize]);
            // What it cost its neighbours to go has changed.
            let mut around: Vec<u32> = (round[to as usize].iter())
                .flat_map(|t| self.triangles[*t as usize])
                .collect();
            around.sort_unstable();
            around.dedup();
            for v in around {
                looks[v as usize] += 1;
                if !held[v as usize]
                    && let Some((cost, _)) = self.onto(v, &round, &planes, &mut near)
                {
                    heap.push(Reverse((cost.to_bits(), v, looks[v as usize])));
                }
            }
        }
        let mut kept = gone.iter().map(|gone| !gone);
        self.triangles.retain(|_| kept.next() == Some(true));
        let mut kept = gone.iter().map(|gone| !gone);
        self.of.retain(|_| kept.next() == Some(true));
        let mut kept = gone.iter().map(|gone| !gone);
        self.moves.retain(|_| kept.next() == Some(true));
        let mut kept = gone.iter().map(|gone| !gone);
        marks.retain(|_| kept.next() == Some(true));
        Ok(takes.unwrap_or(left))
    }

    /// The neighbour a corner is laid onto for the least, and what that
    /// costs: none where it would open the surface, lay two sheets on each
    /// other, turn a triangle over or leave a needle.
    fn onto(
        &self,
        v: u32,
        round: &[Vec<u32>],
        planes: &[Planes],
        near: &mut Vec<(u32, u32)>,
    ) -> Option<(f64, u32)> {
        /// How far a triangle may turn, as a cosine, and how flat one may
        /// be: twice its area to the square of its longest side.
        const TURN: f64 = 0.5;
        const NEEDLE: f64 = 0.02;
        /// How many triangles may meet at a corner: on a flat face all the
        /// corners would else be laid onto one.
        const MEET: usize = 16;
        /// What a millimetre costs besides, squared: next to nothing, so
        /// that where it is flat the short edges go first.
        const FAR: f64 = 1e-9;
        let ring = &round[v as usize];
        // How many of its triangles each neighbour has: two each, or the
        // surface ends or meets another sheet here.
        near.clear();
        for other in ring.iter().flat_map(|t| self.triangles[*t as usize]) {
            if other == v {
                continue;
            }
            match near.iter_mut().find(|(of, _)| *of == other) {
                Some((_, many)) => *many += 1,
                None => near.push((other, 1)),
            }
        }
        if near.len() < 3 || near.len() != ring.len() || near.iter().any(|(_, many)| *many != 2) {
            return None;
        }
        let mut order: Vec<(f64, u32)> = (near.iter())
            .filter(|(to, _)| round[*to as usize].len() + ring.len() <= MEET + 4)
            .map(|(to, _)| {
                let there = self.at[*to as usize];
                let cost = planes[v as usize].and(&planes[*to as usize]).at(there);
                let away = crate::vec3::sub(there, self.at[v as usize]);
                (cost + FAR * dot(away, away), *to)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        order.into_iter().find(|(_, to)| {
            // Neighbours both have: only the two beside the edge.
            let both = |other: u32| {
                other != *to
                    && (round[*to as usize].iter())
                        .any(|t| self.triangles[*t as usize].contains(&other))
            };
            if near.iter().filter(|(other, _)| both(*other)).count() != 2 {
                return false;
            }
            ring.iter().all(|t| {
                let triangle = self.triangles[*t as usize];
                if triangle.contains(to) {
                    return true;
                }
                let at = |v: u32| self.at[v as usize];
                let was = across(triangle.map(at));
                let now = triangle.map(|c| at(if c == v { *to } else { c }));
                let normal = across(now);
                let (l0, l1) = (length(was), length(normal));
                let side = (0..3)
                    .map(|k| crate::vec3::sub(now[k], now[(k + 1) % 3]))
                    .map(|side| dot(side, side))
                    .fold(0.0, f64::max);
                l1 > NEEDLE * side && dot(was, normal) >= TURN * l0 * l1
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_sheet_is_thinned_and_a_bump_on_it_stays() {
        // 20 by 20 squares, one corner of them raised.
        let many = 21u32;
        let at: Vec<Vec3> = (0..many * many)
            .map(|k| {
                let up = if k == 10 * many + 10 { 1.0 } else { 0.0 };
                [f64::from(k % many), f64::from(k / many), up]
            })
            .collect();
        let triangles: Vec<[u32; 3]> = (0..(many - 1) * (many - 1))
            .flat_map(|k| {
                let a = k / (many - 1) * many + k % (many - 1);
                [[a, a + 1, a + many + 1], [a, a + many + 1, a + many]]
            })
            .collect();
        let make = |holds: bool| Fine {
            at: at.clone(),
            of: vec![0; triangles.len()],
            // The first row does not move.
            moves: (0..triangles.len()).map(|t| !holds || t >= 40).collect(),
            triangles: triangles.clone(),
        };
        let volume = |fine: &Fine| -> f64 {
            let corners = |t: &[u32; 3]| t.map(|v| fine.at[v as usize]);
            (fine.triangles.iter())
                .map(|t| across(corners(t))[2] / 2.0 * corners(t).iter().map(|c| c[2]).sum::<f64>())
                .sum()
        };
        let mut fine = make(true);
        let before = volume(&fine);
        let mut marks = vec![0; fine.triangles.len()];
        assert!(fine.thin(&mut marks, 0.01, usize::MAX, &|| false).is_ok());
        assert_eq!(marks.len(), fine.triangles.len());
        assert!(fine.triangles.len() < 250, "{}", fine.triangles.len());
        assert!((volume(&fine) - before).abs() < 1e-9);
        assert_eq!(fine.moves.iter().filter(|moves| !**moves).count(), 40);
        // Down to a number of triangles, whatever that costs.
        let mut few = make(false);
        let mut marks = vec![0; few.triangles.len()];
        assert!(few.thin(&mut marks, 0.0, 100, &|| false).is_ok());
        assert!(few.triangles.len() <= 160, "{}", few.triangles.len());
        // The line between two marks stays where it is.
        let mut two = make(false);
        let mut marks: Vec<u32> = (0..two.triangles.len() as u32).map(|t| t / 400).collect();
        assert!(two.thin(&mut marks, 0.01, usize::MAX, &|| false).is_ok());
        let area = |mark: u32| -> f64 {
            (two.triangles.iter().zip(&marks))
                .filter(|(_, of)| **of == mark)
                .map(|(t, _)| across(t.map(|v| two.at[v as usize]))[2] / 2.0)
                .sum()
        };
        assert_eq!((area(0), area(1)), (200.0, 200.0));
    }
}
