//! Points along a region's outline by how far round it they are, 0 at the
//! first corner and 1 back there (libnest2d `nfpplacer.hpp` `EdgeCache`):
//! what the optimiser slides an item along.
//!
//! The reference walks a ring from its first corner to its last and never
//! back to the first (its rings are open, and `createCache` stops at the
//! last corner), so the side from the last corner to the first is never
//! searched and the last corner is no starting point. A free region's
//! every side is a place an item may stand, so that side is walked here
//! too, but apart from the rest: the search along the others is then the
//! reference's to the bit, and the side it leaves out decides only where
//! it holds a better place, not one as good (`Walk::Closing`).

use edge_geom::{Coord, ExPolygon, Point2, Polygon};

struct Ring {
    /// Each side's first corner and its angle to the x axis.
    sides: Vec<(Point2, f64)>,
    /// How far round each side ends.
    distances: Vec<f64>,
    full: f64,
}

impl Ring {
    /// The sides from each of `pts` to the next.
    fn along(pts: &[Point2]) -> Self {
        let n = pts.len().saturating_sub(1);
        let mut sides = Vec::with_capacity(n);
        let mut distances = Vec::with_capacity(n);
        let mut full = 0.0;
        for i in 0..n {
            let (a, b) = (pts[i], pts[i + 1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            // `_Segment::angleToXaxis`: 0 to 2 pi.
            let mut angle = (dy as f64).atan2(dx as f64);
            if angle.is_sign_negative() {
                angle += 2.0 * std::f64::consts::PI;
            }
            full += ((dx as f64) * (dx as f64) + (dy as f64) * (dy as f64)).sqrt();
            sides.push((a, angle));
            distances.push(full);
        }
        Self {
            sides,
            distances,
            full,
        }
    }

    /// Where on the ring `at` (0..=1) of the way round is, rounded to the
    /// nanometre as the reference rounds it.
    fn point(&self, at: f64) -> Point2 {
        if self.sides.is_empty() {
            return Point2::default();
        }
        let at = if at > 1.0 { at % 1.0 } else { at };
        let d = at * self.full;
        let idx = self
            .distances
            .partition_point(|&end| end < d)
            .min(self.sides.len() - 1);
        let before = if idx > 0 {
            self.distances[idx - 1]
        } else {
            0.0
        };
        let along = d - before;
        let (first, angle) = self.sides[idx];
        Point2 {
            x: first.x + (along * angle.cos()).round() as Coord,
            y: first.y + (along * angle.sin()).round() as Coord,
        }
    }

    /// Where the search starts: each corner (`fetchCorners` with the
    /// accuracy at 1, every corner).
    fn corners(&self) -> Vec<f64> {
        let mut corners = Vec::with_capacity(self.sides.len());
        corners.push(0.0);
        if self.full > 0.0 {
            for end in &self.distances[..self.distances.len().saturating_sub(1)] {
                corners.push(end / self.full);
            }
        }
        corners
    }
}

/// Which part of a ring a search goes along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    /// From the first corner to the last, as the reference goes.
    Open,
    /// From the last corner back to the first, which it leaves out.
    Closing,
}

/// A free region's rings: its contour, then its holes.
pub struct EdgeCache {
    /// Each ring without its closing side, and that side alone.
    rings: Vec<(Ring, Ring)>,
}

impl EdgeCache {
    pub fn of(region: &ExPolygon) -> Self {
        let walks = |ring: &Polygon| {
            let pts = &ring.points;
            let closing: Vec<Point2> = pts.last().into_iter().chain(pts.first()).copied().collect();
            (Ring::along(pts), Ring::along(&closing))
        };
        Self {
            rings: region.rings().map(walks).collect(),
        }
    }

    pub fn ring_count(&self) -> usize {
        self.rings.len()
    }

    fn ring(&self, ring: usize, walk: Walk) -> &Ring {
        let (open, closing) = &self.rings[ring];
        match walk {
            Walk::Open => open,
            Walk::Closing => closing,
        }
    }

    pub fn point(&self, ring: usize, walk: Walk, at: f64) -> Point2 {
        self.ring(ring, walk).point(at)
    }

    /// Where the searches along it start: the closing side from both ends.
    pub fn corners(&self, ring: usize, walk: Walk) -> Vec<f64> {
        match walk {
            Walk::Open => self.ring(ring, walk).corners(),
            Walk::Closing => vec![0.0, 1.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_is_walked_round_every_side() {
        let points = [(0, 0), (12, 0), (12, 12), (0, 12)];
        let square = ExPolygon {
            contour: Polygon {
                points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
            },
            holes: Vec::new(),
        };
        let cache = EdgeCache::of(&square);
        let open = |at| cache.point(0, Walk::Open, at);
        assert_eq!(open(0.0), Point2 { x: 0, y: 0 });
        assert_eq!(open(0.25), Point2 { x: 9, y: 0 });
        assert_eq!(open(1.0), Point2 { x: 0, y: 12 });
        // The side the reference leaves out, by itself, and with the last
        // corner a start.
        let closing = |at| cache.point(0, Walk::Closing, at);
        assert_eq!(closing(0.0), Point2 { x: 0, y: 12 });
        assert_eq!(closing(0.5), Point2 { x: 0, y: 6 });
        assert_eq!(closing(1.0), Point2 { x: 0, y: 0 });
        let thirds = cache.corners(0, Walk::Open);
        assert_eq!(thirds, vec![0.0, 12.0 / 36.0, 24.0 / 36.0]);
        assert_eq!(cache.corners(0, Walk::Closing), vec![0.0, 1.0]);
    }
}
