//! Finding the nearest of a set of points, over and over, while points are
//! taken away: a k-d tree, as the reference's KDTreeIndirect.hpp.

type At = (f64, f64);

/// The square of the distance between two points.
pub(crate) fn apart(a: At, b: At) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// Up to how many points are looked at one by one.
const FEW: usize = 8;

/// The points in the tree's order: the middle one of a stretch parts it in
/// two by its `x` or its `y`, those before it being no greater and those
/// after it no less.
pub(crate) struct Nearest {
    points: Vec<Point>,
    /// Where in `points` each point given has come to lie.
    place: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Point {
    at: At,
    /// Which of the points given.
    index: u32,
    /// Whether the stretch this is the middle of is parted by `y`.
    by_y: bool,
    taken: bool,
    /// How many points of that stretch are still there.
    left: u32,
}

impl Nearest {
    pub(crate) fn new(points: &[At]) -> Self {
        let mut tree = Self {
            points: (0..)
                .zip(points)
                .map(|(index, &at)| Point {
                    at,
                    index,
                    by_y: false,
                    taken: false,
                    left: 0,
                })
                .collect(),
            place: vec![0; points.len()],
        };
        part(&mut tree.points);
        for (place, point) in (0..).zip(&tree.points) {
            tree.place[point.index as usize] = place;
        }
        tree
    }

    /// Leaves a point out from now on.
    pub(crate) fn take(&mut self, index: usize) {
        let place = self.place[index] as usize;
        if std::mem::replace(&mut self.points[place].taken, true) {
            return;
        }
        let (mut from, mut to) = (0, self.points.len());
        while to - from > FEW {
            let middle = from + (to - from) / 2;
            self.points[middle].left -= 1;
            match place.cmp(&middle) {
                std::cmp::Ordering::Less => to = middle,
                std::cmp::Ordering::Equal => break,
                std::cmp::Ordering::Greater => from = middle + 1,
            }
        }
    }

    /// The point nearest `from` of those still there that are `allowed`,
    /// and of two equally near the one given first.
    pub(crate) fn to(&self, from: At, mut allowed: impl FnMut(usize) -> bool) -> Option<usize> {
        let mut best = (f64::INFINITY, u32::MAX);
        search(&self.points, from, &mut allowed, &mut best);
        (best.1 != u32::MAX).then_some(best.1 as usize)
    }
}

/// Puts a stretch of points in the tree's order.
fn part(points: &mut [Point]) {
    if points.len() <= FEW {
        return;
    }
    let span = |along: fn(At) -> f64| {
        let (low, high) = points
            .iter()
            .map(|point| along(point.at))
            .fold((f64::MAX, f64::MIN), |(low, high), at| {
                (low.min(at), high.max(at))
            });
        high - low
    };
    let by_y = span(|at| at.1) > span(|at| at.0);
    let along: fn(&Point) -> f64 = if by_y { |p| p.at.1 } else { |p| p.at.0 };
    let (count, middle) = (points.len(), points.len() / 2);
    points.select_nth_unstable_by(middle, |a, b| along(a).total_cmp(&along(b)));
    points[middle].by_y = by_y;
    points[middle].left = count as u32;
    let (before, after) = points.split_at_mut(middle);
    part(before);
    part(&mut after[1..]);
}

fn search(
    points: &[Point],
    from: At,
    allowed: &mut impl FnMut(usize) -> bool,
    best: &mut (f64, u32),
) {
    let mut look = |point: &Point, best: &mut (f64, u32)| {
        if point.taken {
            return;
        }
        let found = (apart(point.at, from), point.index);
        if found < *best && allowed(point.index as usize) {
            *best = found;
        }
    };
    if points.len() <= FEW {
        for point in points {
            look(point, best);
        }
        return;
    }
    let middle = points.len() / 2;
    let parting = &points[middle];
    if parting.left == 0 {
        return;
    }
    look(parting, best);
    let off = if parting.by_y {
        from.1 - parting.at.1
    } else {
        from.0 - parting.at.0
    };
    let (before, after) = (&points[..middle], &points[middle + 1..]);
    let (near, far) = if off < 0.0 {
        (before, after)
    } else {
        (after, before)
    };
    search(near, from, allowed, best);
    // One as near as the best may lie there too, and be an earlier one.
    if off * off <= best.0 {
        search(far, from, allowed, best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points on a coarse lattice, many of them equally far from one
    /// another and some in the same place.
    fn lattice(count: usize) -> Vec<At> {
        let mut seed = 7_u64;
        let mut next = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) % most) as f64
        };
        (0..count)
            .map(|_| (next(20) * 5.0, next(9) * 3.0))
            .collect()
    }

    #[test]
    fn it_finds_what_looking_at_every_point_finds() {
        for count in [1, 7, 8, 9, 30, 400] {
            let points = lattice(count);
            let mut tree = Nearest::new(&points);
            let mut there: Vec<usize> = (0..count).collect();
            let mut round = 0;
            while !there.is_empty() {
                let from = (round as f64 % 103.0 - 1.0, (round * 7) as f64 % 31.0 - 2.0);
                let allowed = |index: usize| !(index + round).is_multiple_of(3);
                let first = |allowed: &dyn Fn(usize) -> bool| {
                    there
                        .iter()
                        .copied()
                        .filter(|&index| allowed(index))
                        .min_by(|&a, &b| apart(points[a], from).total_cmp(&apart(points[b], from)))
                };
                assert_eq!(tree.to(from, allowed), first(&allowed));
                assert_eq!(tree.to(from, |_| true), first(&|_| true));
                let gone = there.remove(round * 5 % there.len());
                tree.take(gone);
                tree.take(gone);
                round += 1;
            }
            assert_eq!(tree.to((0.0, 0.0), |_| true), None);
        }
    }
}
