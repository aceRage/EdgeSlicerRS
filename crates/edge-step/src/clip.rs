//! Cuts a polygon into triangles by taking off its ears.
//!
//! Corners are put on a grid fine enough to lose nothing that matters and
//! coarse enough for whole numbers to decide which side a point is on.
//! Whatever the polygon, every one of its sides ends up on exactly one
//! triangle, so a face cut this way leaves no gap to its neighbours even
//! where its outline touches itself.

use crate::math::P2;
use crate::outline::{Corner, Side};

/// Half the width of the grid.
const GRID: f64 = (1u64 << 29) as f64;

pub const NOBODY: u32 = u32::MAX;

/// A triangle by its corners in the polygon, and what is over each side
/// (from corner `k` to `k + 1`): another triangle's side, `3 * t + k`.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub corners: [u32; 3],
    pub over: [u32; 3],
    /// Whether the side is one of the polygon's along an edge.
    pub fixed: [bool; 3],
}

pub struct Clipped {
    pub cuts: Vec<Cut>,
    /// How many triangles had to be taken off though something was in the
    /// way: none for an outline that does not cross itself.
    pub forced: usize,
}

fn turn(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// What a side of the shrinking polygon is.
#[derive(Clone, Copy)]
enum Way {
    /// The polygon's own, by its first corner.
    Own(u32),
    /// Cut off with a triangle.
    Cut(u32),
}

/// Corners that turn right, by where they are.
struct Cells {
    low: [i64; 2],
    size: i64,
    wide: usize,
    cells: Vec<Vec<u32>>,
}

impl Cells {
    fn new(points: &[[i64; 2]], held: impl Iterator<Item = u32>, count: usize) -> Self {
        let low = [0, 1].map(|c| points.iter().map(|p| p[c]).min().unwrap_or(0));
        let high = [0, 1].map(|c| points.iter().map(|p| p[c]).max().unwrap_or(0));
        let wide = ((count as f64).sqrt().ceil() as usize).clamp(1, 512);
        let size = ((high[0] - low[0]).max(high[1] - low[1]) / wide as i64 + 1).max(1);
        let mut cells = vec![Vec::new(); wide * wide];
        for k in held {
            let at = [0, 1].map(|c| ((points[k as usize][c] - low[c]) / size) as usize);
            cells[at[1] * wide + at[0]].push(k);
        }
        Self {
            low,
            size,
            wide,
            cells,
        }
    }

    /// Whether any held corner in the box of a triangle passes the test.
    fn any(&self, three: [[i64; 2]; 3], mut test: impl FnMut(u32) -> bool) -> bool {
        let reach = |c: usize| {
            let (mut from, mut to) = (three[0][c], three[0][c]);
            for p in &three[1..] {
                from = from.min(p[c]);
                to = to.max(p[c]);
            }
            let cell = |at: i64| ((at - self.low[c]) / self.size) as usize;
            cell(from)..=cell(to)
        };
        let across = reach(0);
        reach(1).any(|row| {
            across
                .clone()
                .any(|at| self.cells[row * self.wide + at].iter().any(|&k| test(k)))
        })
    }
}

/// Cuts a polygon whose inside is to the left. `scale` is how long a unit of
/// each parameter is in space.
pub fn clip(polygon: &[Corner], scale: P2) -> Clipped {
    let count = polygon.len();
    let mut clipped = Clipped {
        cuts: Vec::with_capacity(count.saturating_sub(2)),
        forced: 0,
    };
    if count < 3 {
        return clipped;
    }
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for corner in polygon {
        for c in 0..2 {
            low[c] = low[c].min(corner.at[c] * scale[c]);
            high[c] = high[c].max(corner.at[c] * scale[c]);
        }
    }
    let size = (high[0] - low[0]).max(high[1] - low[1]).max(1e-300);
    let points: Vec<[i64; 2]> = polygon
        .iter()
        .map(|corner| {
            [0, 1].map(|c| {
                (((corner.at[c] * scale[c] - low[c]) / size * 2.0 - 1.0) * GRID).round() as i64
            })
        })
        .collect();
    let mut next: Vec<u32> = (1..=count as u32).map(|k| k % count as u32).collect();
    let mut before: Vec<u32> = (0..count as u32)
        .map(|k| (k + count as u32 - 1) % count as u32)
        .collect();
    let mut way: Vec<Way> = (0..count as u32).map(Way::Own).collect();
    let mut gone = vec![false; count];
    // On which triangle each side of the polygon came to lie.
    let mut owner = vec![NOBODY; count];
    let bent =
        |a: u32, b: u32, c: u32| turn(points[a as usize], points[b as usize], points[c as usize]);
    let cells = Cells::new(
        &points,
        (0..count as u32).filter(|&k| bent(before[k as usize], k, next[k as usize]) <= 0),
        count,
    );
    let same = |a: u32, b: u32| {
        let (a, b) = (&polygon[a as usize], &polygon[b as usize]);
        a.id == b.id && !(a.pole.is_some() && b.pole.is_some())
    };
    let is_ear = |k: u32, next: &[u32], before: &[u32], gone: &[bool], loose: bool| {
        let (a, c) = (before[k as usize], next[k as usize]);
        if bent(a, k, c) <= 0 || (!loose && same(a, c)) {
            return false;
        }
        let three = [a, k, c].map(|at| points[at as usize]);
        !cells.any(three, |p| {
            if gone[p as usize] || p == a || p == k || p == c {
                return false;
            }
            let at = points[p as usize];
            if three.contains(&at) {
                // A corner on another one, as at the foot of a bridge. It is
                // in the way only when the polygon goes on from it into the
                // triangle.
                let place = three.iter().position(|&t| t == at).unwrap_or(0);
                let (from, tip, to) = (three[(place + 2) % 3], at, three[(place + 1) % 3]);
                let into = |q: [i64; 2]| turn(tip, to, q) > 0 && turn(tip, q, from) > 0;
                return into(points[next[p as usize] as usize])
                    || into(points[before[p as usize] as usize]);
            }
            turn(three[0], three[1], at) >= 0
                && turn(three[1], three[2], at) >= 0
                && turn(three[2], three[0], at) >= 0
        })
    };
    let mut left = count;
    let mut at = 0u32;
    let mut idle = 0;
    let link = |cuts: &mut Vec<Cut>, owner: &mut Vec<u32>, way: Way, side: u32| match way {
        Way::Own(corner) => {
            owner[corner as usize] = side;
            cuts[side as usize / 3].fixed[side as usize % 3] =
                polygon[corner as usize].side == Side::Edge;
        }
        Way::Cut(over) => {
            cuts[side as usize / 3].over[side as usize % 3] = over;
            cuts[over as usize / 3].over[over as usize % 3] = side;
        }
    };
    while left > 3 {
        let mut ear = is_ear(at, &next, &before, &gone, idle >= left).then_some(at);
        if ear.is_none() {
            idle += 1;
            // Twice around: then also with two corners that are one point on
            // both sides of a seam. In this plane that is a triangle like
            // others, which is turned later or falls out as a flat one.
            if idle <= 2 * left {
                at = next[at as usize];
                continue;
            }
            // Nothing comes off cleanly: the smallest corner has to.
            clipped.forced += 1;
            let mut k = at;
            let mut best = (true, i64::MAX);
            for _ in 0..left {
                let (a, c) = (before[k as usize], next[k as usize]);
                let size = bent(a, k, c);
                let key = (same(a, c), if size >= 0 { size } else { -size });
                if ear.is_none() || key < best {
                    best = key;
                    ear = Some(k);
                }
                k = next[k as usize];
            }
        }
        let mut ear = ear.expect("one was chosen");
        // The next corner instead where that cut is shorter: a long strip
        // comes apart across, not in one fan from its end.
        let long = |k: u32| {
            let (a, c) = (before[k as usize], next[k as usize]);
            let (a, c) = (points[a as usize], points[c as usize]);
            (a[0] - c[0]).pow(2) + (a[1] - c[1]).pow(2)
        };
        for other in [next[ear as usize], before[ear as usize]] {
            if long(other) < long(ear) && is_ear(other, &next, &before, &gone, false) {
                ear = other;
            }
        }
        let (a, c) = (before[ear as usize], next[ear as usize]);
        let number = clipped.cuts.len() as u32;
        clipped.cuts.push(Cut {
            corners: [a, ear, c],
            over: [NOBODY; 3],
            fixed: [false; 3],
        });
        link(&mut clipped.cuts, &mut owner, way[a as usize], 3 * number);
        link(
            &mut clipped.cuts,
            &mut owner,
            way[ear as usize],
            3 * number + 1,
        );
        way[a as usize] = Way::Cut(3 * number + 2);
        next[a as usize] = c;
        before[c as usize] = a;
        gone[ear as usize] = true;
        left -= 1;
        idle = 0;
        // Skipping one spreads the triangles instead of fanning them.
        at = next[c as usize];
    }
    let (a, b, c) = (before[at as usize], at, next[at as usize]);
    if bent(a, b, c) <= 0 {
        clipped.forced += 1;
    }
    let number = clipped.cuts.len() as u32;
    clipped.cuts.push(Cut {
        corners: [a, b, c],
        over: [NOBODY; 3],
        fixed: [false; 3],
    });
    for (side, corner) in [a, b, c].into_iter().enumerate() {
        let side = 3 * number + side as u32;
        link(&mut clipped.cuts, &mut owner, way[corner as usize], side);
    }
    // The two sides of a bridge are one.
    let mut bridges: Vec<(u32, u32)> = (polygon.iter().enumerate())
        .filter_map(|(k, corner)| match corner.side {
            Side::Bridge(number) => Some((number, owner[k])),
            _ => None,
        })
        .collect();
    bridges.sort_unstable();
    for pair in bridges.windows(2) {
        if pair[0].0 == pair[1].0 {
            let (a, b) = (pair[0].1, pair[1].1);
            clipped.cuts[a as usize / 3].over[a as usize % 3] = b;
            clipped.cuts[b as usize / 3].over[b as usize % 3] = a;
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(points: &[P2]) -> Vec<Corner> {
        (points.iter().enumerate())
            .map(|(k, &at)| Corner {
                id: k as u32,
                at,
                pole: None,
                side: Side::Edge,
            })
            .collect()
    }

    fn area(points: &[P2], cuts: &[Cut]) -> (f64, bool) {
        let mut sum = 0.0;
        let mut upright = true;
        for cut in cuts {
            let [a, b, c] = cut.corners.map(|k| points[k as usize]);
            let own = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]));
            upright &= own > 0.0;
            sum += own;
        }
        (sum, upright)
    }

    #[test]
    fn a_star_is_cut_whole() {
        let points: Vec<P2> = (0..200)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::TAU / 200.0;
                let far = if k % 2 == 0 { 10.0 } else { 4.0 };
                [far * turn.cos(), far * turn.sin()]
            })
            .collect();
        let clipped = clip(&polygon(&points), [1.0, 1.0]);
        assert_eq!((clipped.cuts.len(), clipped.forced), (198, 0));
        let wanted = 0.5 * 200.0 * 40.0 * (std::f64::consts::TAU / 200.0).sin();
        let (sum, upright) = area(&points, &clipped.cuts);
        assert!((sum - wanted).abs() < 1e-6 && upright);
        // Every side is there once, and what is over a side is over it back.
        for (t, cut) in clipped.cuts.iter().enumerate() {
            for side in 0..3 {
                let over = cut.over[side];
                assert_eq!(over == NOBODY, cut.fixed[side]);
                if over != NOBODY {
                    let back = clipped.cuts[over as usize / 3].over[over as usize % 3];
                    assert_eq!(back as usize, 3 * t + side);
                }
            }
        }
    }

    #[test]
    fn corners_in_a_row_make_no_flat_triangles() {
        // A square with nine more points on each side.
        let points: Vec<P2> = (0..40)
            .map(|k| {
                let along = f64::from(k % 10);
                match k / 10 {
                    0 => [along, 0.0],
                    1 => [10.0, along],
                    2 => [10.0 - along, 10.0],
                    _ => [0.0, 10.0 - along],
                }
            })
            .collect();
        let clipped = clip(&polygon(&points), [1.0, 1.0]);
        let (sum, upright) = area(&points, &clipped.cuts);
        assert!(clipped.forced == 0 && upright && (sum - 100.0).abs() < 1e-5);
    }

    #[test]
    fn an_outline_that_crosses_itself_is_still_cut_and_told() {
        let points = [[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0], [-3.0, 2.0]];
        let clipped = clip(&polygon(&points), [1.0, 1.0]);
        assert_eq!(clipped.cuts.len(), 3);
        assert!(clipped.forced > 0);
        let sides = (clipped.cuts.iter().flat_map(|cut| cut.fixed))
            .filter(|&fixed| fixed)
            .count();
        assert_eq!(sides, 5);
    }
}
