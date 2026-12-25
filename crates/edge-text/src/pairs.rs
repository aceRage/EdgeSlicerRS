//! Which of many segments come near each other, without trying every
//! pair: a tree of boxes over the segments in the order they are given
//! (segments of a contour follow each other, so their boxes stay small),
//! met with itself.

use edge_geom::{Coord, Point2};

type Segment = (Point2, Point2);
type Rect = [Coord; 4];

/// Segments in one leaf.
const LEAF: usize = 8;

fn around(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn apart(a: &Rect, b: &Rect) -> bool {
    a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3]
}

fn rect((a, b): &Segment) -> Rect {
    [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]
}

/// Calls `visit` with every pair `i < j` of segments whose boxes, `reach`
/// wider each way, touch, until it answers false or `work` pairs of boxes were looked at. Whether
/// it came to the end.
pub(crate) fn each_pair(
    segments: &[Segment],
    reach: Coord,
    work: usize,
    mut visit: impl FnMut(usize, usize) -> bool,
) -> bool {
    if segments.len() < 2 {
        return true;
    }
    let leaves = segments.len().div_ceil(LEAF).next_power_of_two();
    let rect = |segment: &Segment| {
        let [x0, y0, x1, y1] = rect(segment);
        [x0 - reach, y0 - reach, x1 + reach, y1 + reach]
    };
    // A heap: node `n`'s children are `2n` and `2n + 1`, the leaves last.
    // An empty node's box touches nothing.
    let mut boxes: Vec<Rect> = vec![[Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN]; 2 * leaves];
    for (at, chunk) in segments.chunks(LEAF).enumerate() {
        for segment in chunk {
            boxes[leaves + at] = around(boxes[leaves + at], rect(segment));
        }
    }
    for node in (1..leaves).rev() {
        boxes[node] = around(boxes[2 * node], boxes[2 * node + 1]);
    }
    let span = |node: usize| {
        let from = (node - leaves) * LEAF;
        from.min(segments.len())..(from + LEAF).min(segments.len())
    };
    let mut looked = 0usize;
    let mut open = vec![(1usize, 1usize)];
    while let Some((a, b)) = open.pop() {
        looked += 1;
        if looked > work {
            return false;
        }
        if apart(&boxes[a], &boxes[b]) {
            continue;
        }
        if a < leaves {
            // Both are on one level.
            open.push((2 * a, 2 * b));
            open.push((2 * a, 2 * b + 1));
            open.push((2 * a + 1, 2 * b + 1));
            if a != b {
                open.push((2 * a + 1, 2 * b));
            }
            continue;
        }
        for i in span(a) {
            let own = rect(&segments[i]);
            let from = if a == b { i + 1 } else { span(b).start };
            for (j, other) in segments[from..span(b).end].iter().enumerate() {
                let j = from + j;
                if !apart(&own, &rect(other)) && !visit(i.min(j), i.max(j)) {
                    return false;
                }
            }
        }
    }
    true
}

/// Whether the closed `rings` cross each other and themselves at no more
/// than `most` places, found out with a bounded amount of work: what
/// uniting them costs grows with that, and a file of a few kilobytes can
/// ask for billions.
pub fn crossings_within<'a>(rings: impl IntoIterator<Item = &'a [Point2]>, most: usize) -> bool {
    let mut segments: Vec<Segment> = Vec::new();
    for ring in rings {
        for k in 0..ring.len() {
            segments.push((ring[k], ring[(k + 1) % ring.len()]));
        }
    }
    let mut found = 0usize;
    let mut tried = 0usize;
    let work = 100_000_000;
    each_pair(&segments, 0, work, |i, j| {
        tried += 1;
        let ((a, b), (c, d)) = (segments[i], segments[j]);
        if a != c && a != d && b != c && b != d && crate::heal::meet(a, b, c, d).is_some() {
            found += 1;
        }
        found <= most && tried <= work
    })
}

/// Whether no more than `most` pairs of the segments of `lines` come
/// within `reach` of each other each way (by their boxes): what drawing
/// the lines that wide costs.
pub fn near_within<'a>(
    lines: impl IntoIterator<Item = &'a [Point2]>,
    reach: Coord,
    most: usize,
) -> bool {
    let segments: Vec<Segment> = lines
        .into_iter()
        .flat_map(|line| line.windows(2).map(|p| (p[0], p[1])))
        .collect();
    let mut found = 0usize;
    each_pair(&segments, reach, 100_000_000, |_, _| {
        found += 1;
        found <= most
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pairs_are_those_of_trying_all() {
        // Segments strewn by a small generator.
        let mut seed = 7u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as Coord % 1000
        };
        let segments: Vec<Segment> = (0..303)
            .map(|_| {
                let a = Point2 {
                    x: next(),
                    y: next(),
                };
                let b = Point2 {
                    x: a.x + next() / 20,
                    y: a.y - next() / 20,
                };
                (a, b)
            })
            .collect();
        let mut found = Vec::new();
        assert!(each_pair(&segments, 0, usize::MAX, |i, j| {
            found.push((i, j));
            true
        }));
        found.sort_unstable();
        let mut all = Vec::new();
        for i in 0..segments.len() {
            for j in i + 1..segments.len() {
                if !apart(&rect(&segments[i]), &rect(&segments[j])) {
                    all.push((i, j));
                }
            }
        }
        assert!(all.len() > 100);
        assert_eq!(found, all);
    }

    #[test]
    fn a_ring_wound_many_times_is_too_much() {
        let star: Vec<Point2> = (0..2001)
            .map(|k| {
                let angle = k as f64 * 1000.0 / 2001.0 * std::f64::consts::TAU;
                Point2::from_mm(angle.cos() * 50.0, angle.sin() * 50.0)
            })
            .collect();
        assert!(!crossings_within([star.as_slice()], 100_000));
        assert!(crossings_within([&star[..3]], 0));
    }
}
