//! EdgeSlicerRS: which loops and small triangles of a result are regions of their own
//! (`IsTwistARegion`), from Clipper2 3.0.0; the crate was made from 2.0.1, which drops them all.

use super::ClipperBase;
use super::types::*;
use crate::core::{
    ClipType, FillRule, MAX_COORD, MIN_COORD, Point64, PointD, cross_product_sign_t as cps,
    distance_sqr, get_closest_point_on_segment, perpendic_dist_from_line_sqrd,
};

/// A point nearer than this to an input edge may lie on either side of the rounded result.
const NEAR_DIST: f64 = 0.7;
/// Below this, doubles give distances to within a thousandth of a unit.
const LOCAL_LIMIT: i64 = 1 << 40;

fn is_in_range(pt: Point64) -> bool {
    (MIN_COORD..=MAX_COORD).contains(&pt.x) && (MIN_COORD..=MAX_COORD).contains(&pt.y)
}

/// `AddEdgeWinding`: adds the winding of the edge `a` to `b` around `q`, given in half units.
/// `None` when `q` lies on the edge, or an end is out of range.
fn add_edge_winding(a: Point64, b: Point64, q: Point64) -> Option<i32> {
    if !is_in_range(a) || !is_in_range(b) {
        return None;
    }
    let (a2, b2) = (
        Point64::new(2 * a.x, 2 * a.y),
        Point64::new(2 * b.x, 2 * b.y),
    );
    if (a2.y <= q.y) == (b2.y <= q.y) {
        let on =
            a2.y == q.y && (a2.x == q.x || (b2.y == q.y && (a2.x < q.x) != (b2.x < q.x)));
        return if on { None } else { Some(0) };
    }
    match cps(a2, b2, q) {
        0 => None,
        side if (b2.y > a2.y) == (side > 0) => Some(side),
        _ => Some(0),
    }
}

/// `SegmentEntersTriangle`: whether `a` to `b` meets the inside of `t` or runs along a side of it.
fn segment_enters_triangle(t: &[Point64; 3], a: Point64, b: Point64) -> bool {
    if a == b {
        return false;
    }
    let orient = cps(t[0], t[1], t[2]);
    let (mut along_side, mut below, mut above) = (false, false, false);
    for i in 0..3 {
        let side_a = cps(t[i], t[(i + 1) % 3], a);
        let side_b = cps(t[i], t[(i + 1) % 3], b);
        if side_a == 0 && side_b == 0 {
            along_side = true;
        } else if side_a != orient && side_b != orient {
            return false;
        }
        let side = cps(a, b, t[i]);
        below |= side < 0;
        above |= side > 0;
    }
    along_side || (below && above)
}

/// The loop judged, with what is asked about it over and over.
struct Loop {
    corners: [Point64; 3],
    orient: i32,
    /// The loop's middle, in half units.
    q: Point64,
    left: i64,
    right: i64,
    top: i64,
    bottom: i64,
}

impl Loop {
    fn is_local(&self, pt: Point64) -> bool {
        let ip = self.corners[0];
        (pt.x - ip.x).abs() < LOCAL_LIMIT && (pt.y - ip.y).abs() < LOCAL_LIMIT
    }

    fn is_near(&self, pt: Point64, s0: Point64, s1: Point64) -> bool {
        let ip = self.corners[0];
        let local = |p: Point64| PointD::new((p.x - ip.x) as f64, (p.y - ip.y) as f64);
        let p = local(pt);
        distance_sqr(p, get_closest_point_on_segment(p, local(s0), local(s1)))
            < NEAR_DIST * NEAR_DIST
    }

    fn is_strictly_inside(&self, pt: Point64) -> bool {
        let c = &self.corners;
        (0..3).all(|i| cps(c[i], c[(i + 1) % 3], pt) == self.orient)
    }

    /// Whether what `u` to `v` cuts off the loop, as seen from `q`, is all near `s0` to `s1`.
    fn cut_is_near(&self, u: Point64, v: Point64, s0: Point64, s1: Point64) -> bool {
        let q_side = cps(
            Point64::new(2 * u.x, 2 * u.y),
            Point64::new(2 * v.x, 2 * v.y),
            self.q,
        );
        !self.is_strictly_inside(u)
            && !self.is_strictly_inside(v)
            && self.is_near(u, s0, s1)
            && self.is_near(v, s0, s1)
            && self
                .corners
                .iter()
                .all(|&c| cps(u, v, c) * q_side > 0 || self.is_near(c, s0, s1))
    }

    fn is_deep(&self, pt: Point64) -> bool {
        let c = &self.corners;
        pt.x > self.left
            && pt.x < self.right
            && pt.y > self.top
            && pt.y < self.bottom
            && self.is_strictly_inside(pt)
            && (0..3).all(|i| {
                perpendic_dist_from_line_sqrd(pt, c[i], c[(i + 1) % 3]) >= NEAR_DIST * NEAR_DIST
            })
    }

    /// Whether the edge comes within reach of the loop.
    fn is_by(&self, a: Point64, b: Point64) -> bool {
        a.x.max(b.x) >= self.left
            && a.x.min(b.x) <= self.right
            && a.y.max(b.y) >= self.top
            && a.y.min(b.y) <= self.bottom
    }
}

/// What [`ClipperBase::is_twist_a_region`] finds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Region {
    Yes,
    No,
    /// Not before this twist around it is judged.
    WaitsFor(Idx),
}

impl ClipperBase {
    /// `IsTwistARegion`. Rounding a neck narrower than a unit can twist it into an X and leave a
    /// triangular loop beyond it. The loop is a region of the result when, at a point inside it,
    /// the input says what the loop claims, and nothing else of the input or the result enters it.
    pub(crate) fn is_twist_a_region(&self, twist: Idx) -> Region {
        let outrec = if self.or(twist).is_twist {
            self.or(twist).owner
        } else {
            NONE
        };
        let first = self.or(twist).pts;
        let second = self.op(first).next;
        let corners = [
            self.op(first).pt,
            self.op(second).pt,
            self.op(self.op(second).next).pt,
        ];
        let ip = corners[0];
        let third = |a: i64, b: i64, o: i64| {
            2 * o + (2.0 * (a - o + b - o) as f64 / 3.0).round() as i64
        };
        if !corners.iter().all(|&c| is_in_range(c)) {
            return Region::No;
        }
        let (xs, ys) = (corners.map(|c| c.x), corners.map(|c| c.y));
        let tri = Loop {
            corners,
            orient: cps(corners[0], corners[1], corners[2]),
            q: Point64::new(third(xs[1], xs[2], ip.x), third(ys[1], ys[2], ip.y)),
            left: xs[0].min(xs[1]).min(xs[2]) - 1,
            right: xs[0].max(xs[1]).max(xs[2]) + 1,
            top: ys[0].min(ys[1]).min(ys[2]) - 1,
            bottom: ys[0].max(ys[1]).max(ys[2]) + 1,
        };
        if !tri.is_local(corners[1]) || !tri.is_local(corners[2]) {
            return Region::No;
        }

        // A small triangle must have room for a point `NEAR_DIST` from each of its sides.
        if self.is_very_small_triangle(first) {
            let close = |a: Point64, b: Point64| (a.x - b.x).abs() < 2 && (a.y - b.y).abs() < 2;
            let k = if close(corners[0], corners[1]) {
                0
            } else if close(corners[1], corners[2]) {
                1
            } else {
                2
            };
            let (a, b, c) = (corners[k], corners[(k + 1) % 3], corners[(k + 2) % 3]);
            let twice_area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            let perimeter = distance_sqr(a, b).sqrt()
                + distance_sqr(b, c).sqrt()
                + distance_sqr(c, a).sqrt();
            if (twice_area.abs() as f64) < NEAR_DIST * perimeter {
                return Region::No;
            }
        }

        let mut loop_wind = 0;
        for i in 0..3 {
            match add_edge_winding(corners[i], corners[(i + 1) % 3], tri.q) {
                Some(w) => loop_wind += w,
                None => return Region::No,
            }
        }

        let mut near_edges: Vec<(Point64, Point64)> = Vec::new();
        let mut wind = [0i32; 2];
        for lm in &self.minima {
            if lm.is_open {
                continue;
            }
            let w = &mut wind[(lm.polytype == PathType::Clip) as usize];
            // A closed path's edges run from one local minimum to the next.
            let mut v = lm.vertex;
            loop {
                let next = self.v(v).next;
                let (u0, u1) = (self.v(v).pt, self.v(next).pt);
                if !(tri.is_deep(u0) && tri.is_deep(u1)) {
                    match add_edge_winding(u0, u1, tri.q) {
                        Some(d) => *w += d,
                        None => return Region::No,
                    }
                    if tri.is_by(u0, u1) {
                        let local = tri.is_local(u0) && tri.is_local(u1);
                        if segment_enters_triangle(&corners, u0, u1)
                            && (!local || !tri.cut_is_near(u0, u1, u0, u1))
                        {
                            return Region::No;
                        }
                        if local {
                            near_edges.push((u0, u1));
                        }
                    }
                }
                v = next;
                if self.v(v).flags & VF_LOCAL_MIN != 0 {
                    break;
                }
            }
        }

        let (mut rest_wind, mut other_wind) = (0, 0);
        let mut waits_for = NONE;
        for ring in 0..self.outrecs.len() as Idx {
            let r = self.or(ring);
            if ring == twist || r.is_open || !self.is_valid_closed_path(r.pts) {
                continue;
            }
            let mut ring_wind = 0;
            let mut op = r.pts;
            loop {
                let next = self.op(op).next;
                let (u, v) = (self.op(op).pt, self.op(next).pt);
                let deep = ring != outrec
                    && !self.using_polytree
                    && tri.is_deep(u)
                    && tri.is_deep(v);
                if !deep {
                    match add_edge_winding(u, v, tri.q) {
                        Some(d) => ring_wind += d,
                        None => return Region::No,
                    }
                    if segment_enters_triangle(&corners, u, v)
                        && (ring != outrec
                            || !tri.is_local(u)
                            || !tri.is_local(v)
                            || !near_edges
                                .iter()
                                .any(|&(s0, s1)| tri.cut_is_near(u, v, s0, s1)))
                    {
                        return Region::No;
                    }
                }
                op = next;
                if op == r.pts {
                    break;
                }
            }
            if ring == outrec {
                rest_wind += ring_wind;
            } else if !r.is_pending {
                other_wind += ring_wind;
            } else if ring_wind != 0 {
                // It may still go, so a small triangle waits for it.
                waits_for = ring;
            }
        }
        if waits_for != NONE {
            return Region::WaitsFor(waits_for);
        }

        if loop_wind == 0 {
            return Region::No;
        }
        if outrec == NONE {
            // A lone triangle is an island where nothing else is filled, or a hole in one ring.
            if other_wind != if loop_wind > 0 { 0 } else { 1 } {
                return Region::No;
            }
            rest_wind = -loop_wind;
        } else if rest_wind != -loop_wind
            || other_wind != if rest_wind > 0 { 0 } else { 1 }
            || (self.using_polytree
                && (self.or(outrec).polypath == NONE
                    || self.or(outrec).is_hole != (rest_wind < 0)))
        {
            return Region::No;
        }

        let filled = |wind: i32| match self.fillrule {
            FillRule::EvenOdd => wind & 1 != 0,
            FillRule::NonZero => wind != 0,
            FillRule::Positive => wind > 0,
            FillRule::Negative => wind < 0,
        };
        let (subj, clip) = (filled(wind[0]), filled(wind[1]));
        let is_filled = match self.cliptype {
            ClipType::Intersection => subj && clip,
            ClipType::Union => subj || clip,
            ClipType::Difference => subj && !clip,
            ClipType::Xor => subj != clip,
            ClipType::NoClip => return Region::No,
        };
        if is_filled == (rest_wind < 0) {
            Region::Yes
        } else {
            Region::No
        }
    }
}
