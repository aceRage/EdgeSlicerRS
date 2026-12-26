//! Closed outlines moved outward or inward, point for point as the
//! reference's Clipper2 moves them: a port of the closed half of
//! `clipper.offset.cpp` (Clipper2 3.0.0 with OrcaSlicer's changes, in the
//! reference's `deps_src/clipper2`) and of what `ClipperUtils.cpp` does
//! before it (`append_offset_path`, `c2_offset_setup`).
//!
//! The clipping library's own offset is of an earlier Clipper2. At a
//! corner that turns against the way the outline moves it lays a small
//! loop of three points for the union after it to take away, and where
//! the union cuts the loop off it rounds a crossing of two nearly
//! parallel lines: on a cylinder of 183 sides a corner came out up to 49
//! units (nanometres) along its side. The reference puts the corner where the two
//! moved sides cross, within a unit. That little decides which points of a round
//! outline are left out when it is simplified, and which ends of a round
//! part's sparse lines are joined.

use clipper2_rs::{Path64, Paths64, Point64};

/// Clipper2's `floating_point_tolerance`.
const NIL: f64 = 1e-12;
/// Clipper2's `arc_const`: how far off a true arc one may be drawn, for
/// its radius, where nothing says so.
const ARC: f64 = 0.002;

/// How a corner that opens as the outline moves is filled.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Corner {
    Miter { limit: f64 },
    Round { tolerance: f64 },
    Square,
}

type Vector = (f64, f64);

/// `append_offset_path`: `path` without points nearer than `shortest` to
/// the last one kept; none when too little is left to be an outline.
fn without_short(path: &[Point64], shortest: f64) -> Option<Path64> {
    let within = shortest * shortest;
    let same = |a: &Point64, b: &Point64| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        if within > 0.0 {
            dx * dx + dy * dy < within
        } else {
            dx == 0.0 && dy == 0.0
        }
    };
    let first = path.first()?;
    let mut high = path.len() - 1;
    while high > 0 && same(&path[high], first) {
        high -= 1;
    }
    let mut kept: Path64 = Vec::with_capacity(high + 1);
    kept.push(*first);
    let mut last = 0;
    for (index, point) in path.iter().enumerate().take(high + 1).skip(1) {
        if !same(point, &path[last]) {
            kept.push(*point);
            last = index;
        }
    }
    (kept.len() >= 3).then_some(kept)
}

/// Twice the area `path` goes round, positive counter-clockwise.
fn doubled_area(path: &[Point64]) -> i128 {
    let last = path.last().copied().unwrap_or(Point64::new(0, 0));
    let mut before = last;
    let mut sum = 0i128;
    for point in path {
        sum += i128::from(before.x) * i128::from(point.y);
        sum -= i128::from(point.x) * i128::from(before.y);
        before = *point;
    }
    sum
}

/// The rings of regions, contours counter-clockwise and holes clockwise,
/// each moved by `delta` (outward when positive). They may cross
/// themselves and one another, and are to be united where they wind
/// positively.
pub(crate) fn moved(rings: &Paths64, delta: f64, corner: Corner) -> Paths64 {
    // `ClipperOffsetShortestEdgeFactor`.
    let shortest = (delta * 0.005).abs();
    let corner = match corner {
        // `c2_offset_setup`.
        Corner::Miter { limit } => Corner::Miter {
            limit: limit.max(2.0),
        },
        Corner::Round { tolerance } => Corner::Round {
            tolerance: tolerance.min(delta.abs() * 0.25),
        },
        Corner::Square => Corner::Square,
    };
    let mut mover = Mover::new(delta, corner);
    (rings.iter())
        .filter_map(|ring| without_short(ring, shortest))
        // A ring without area can only grow.
        .filter(|ring| delta > 0.0 || doubled_area(ring) != 0)
        .map(|ring| mover.ring(&ring))
        .collect()
}

struct Mover {
    delta: f64,
    corner: Corner,
    /// `temp_lim_`.
    sharpest: f64,
    steps_per_rad: f64,
    step: Vector,
    normals: Vec<Vector>,
    out: Path64,
}

impl Mover {
    fn new(delta: f64, corner: Corner) -> Self {
        let sharpest = match corner {
            Corner::Miter { limit } if limit > 1.0 => 2.0 / (limit * limit),
            _ => 2.0,
        };
        // `SetArcSteps`.
        let size = delta.abs();
        let tolerance = match corner {
            Corner::Round { tolerance } if tolerance > NIL => size.min(tolerance),
            _ => size * ARC,
        };
        let around = std::f64::consts::PI;
        let steps = (around / (1.0 - tolerance / size).acos()).min(size * around);
        let (sin, cos) = (2.0 * around / steps).sin_cos();
        Self {
            delta,
            corner,
            sharpest,
            steps_per_rad: steps / (2.0 * around),
            step: (if delta < 0.0 { -sin } else { sin }, cos),
            normals: Vec::new(),
            out: Vec::new(),
        }
    }

    fn push(&mut self, x: f64, y: f64) {
        self.out
            .push(Point64::new(x.round() as i64, y.round() as i64));
    }

    /// `GetPerpendic`: `at` moved square to the side whose normal is given.
    fn push_beside(&mut self, at: Point64, normal: Vector) {
        self.push(
            at.x as f64 + normal.0 * self.delta,
            at.y as f64 + normal.1 * self.delta,
        );
    }

    /// `OffsetPolygon` and `OffsetPolygonCrossings`.
    fn ring(&mut self, path: &[Point64]) -> Path64 {
        let count = path.len();
        self.normals.clear();
        self.normals
            .extend((0..count).map(|at| normal(path[at], path[(at + 1) % count])));
        self.out = Vec::with_capacity(count);
        // Shrinking, a corner is made from the crossing wherever its two
        // sides are long enough for it. Growing with arcs Clipper2 does so
        // too, but only when told that no outline runs the wrong way
        // (`NonNegativeInput`), which the reference never says: there a
        // corner that closes is left to the union, whose crossing of the
        // rounded sides may lie a unit from the one worked out here.
        if self.delta > 0.0 {
            for at in 0..count {
                self.point(path, at, (at + count - 1) % count);
            }
            return std::mem::take(&mut self.out);
        }
        let first = self.reach(0, count - 1);
        let mut reach_before = self.reach(count - 1, count - 2);
        let mut reach = first;
        for at in 0..count {
            let before = (at + count - 1) % count;
            let next = (at + 1) % count;
            let reach_next = if next == 0 {
                first
            } else {
                self.reach(next, at)
            };
            if reach > 0.0
                && reach_before + reach <= distance_sq(path[before], path[at]).sqrt()
                && reach + reach_next <= distance_sq(path[at], path[next]).sqrt()
            {
                self.miter(path, at, before);
            } else {
                self.point(path, at, before);
            }
            reach_before = reach;
            reach = reach_next;
        }
        std::mem::take(&mut self.out)
    }

    /// How far each side must reach past corner `at` for the corner to be
    /// made from the crossing of the moved sides; 0 where it is not.
    fn reach(&self, at: usize, before: usize) -> f64 {
        let (sin, cos) = turn(self.normals[at], self.normals[before]);
        if sin * self.delta >= 0.0 || cos < 0.0 {
            return 0.0;
        }
        // Only where rounding can move a tip across the other side.
        if self.delta.abs() * (1.0 - cos) >= 2.0 {
            return 0.0;
        }
        (self.delta * sin).abs() + 1.0
    }

    /// `OffsetPoint`.
    fn point(&mut self, path: &[Point64], at: usize, before: usize) {
        if path[at] == path[before] {
            return;
        }
        let (normal, normal_before) = (self.normals[at], self.normals[before]);
        let (sin, cos) = turn(normal, normal_before);
        let sin = sin.clamp(-1.0, 1.0);
        let next = path[(at + 1) % path.len()];
        if self.delta.abs() <= NIL {
            self.out.push(path[at]);
            return;
        }
        let concave = if cos > -0.999 {
            sin * self.delta < 0.0
        } else {
            // At near a reversal the points themselves tell the turn.
            f64::from(turning(path[before], path[at], next)) * self.delta < 0.0
        };
        if concave && self.short_join(path[before], path[at], next, sin, cos) {
            self.miter(path, at, before);
        } else if concave {
            self.push_beside(path[at], normal_before);
            self.out.push(path[at]);
            self.push_beside(path[at], normal);
        } else {
            match self.corner {
                Corner::Miter { .. } | Corner::Square if cos > 0.999 => {
                    self.miter(path, at, before);
                }
                Corner::Miter { .. } if cos > self.sharpest - 1.0 => self.miter(path, at, before),
                Corner::Miter { .. } | Corner::Square => self.square(path, at, before),
                Corner::Round { .. } => self.round(path[at], normal_before, normal, sin.atan2(cos)),
            }
        }
    }

    /// `IsShortConcaveJoin`: whether the two moved sides cross within half
    /// of either side.
    fn short_join(&self, before: Point64, at: Point64, next: Point64, sin: f64, cos: f64) -> bool {
        if cos <= -0.999 {
            return false;
        }
        let x = (self.delta * sin).abs() / (1.0 + cos);
        4.0 * x * x <= distance_sq(before, at) && 4.0 * x * x <= distance_sq(at, next)
    }

    /// `DoMiter`: where the two moved sides cross.
    fn miter(&mut self, path: &[Point64], at: usize, before: usize) {
        let (a, b) = (self.normals[before], self.normals[at]);
        let q = self.delta / (dot(b, a) + 1.0);
        self.push(
            path[at].x as f64 + (a.0 + b.0) * q,
            path[at].y as f64 + (a.1 + b.1) * q,
        );
    }

    /// `DoSquare`: the corner cut off square, the offset away from it.
    fn square(&mut self, path: &[Point64], at: usize, before: usize) {
        let (a, b) = (self.normals[before], self.normals[at]);
        let ahead = unit((-a.1 + b.1, a.0 - b.0));
        let size = self.delta.abs();
        let middle = (
            path[at].x as f64 + size * ahead.0,
            path[at].y as f64 + size * ahead.1,
        );
        let along = (self.delta * ahead.1, self.delta * -ahead.0);
        let cut = (
            (middle.0 + along.0, middle.1 + along.1),
            (middle.0 - along.0, middle.1 - along.1),
        );
        let beside = |point: Point64| {
            (
                point.x as f64 + a.0 * self.delta,
                point.y as f64 + a.1 * self.delta,
            )
        };
        let side = (beside(path[before]), beside(path[at]));
        let meet = crossing(cut, side).unwrap_or(middle);
        self.push(meet.0, meet.1);
        // And the other, its reflection in the middle.
        self.push(
            middle.0 + (middle.0 - meet.0),
            middle.1 + (middle.1 - meet.1),
        );
    }

    /// `DoRound`: an arc round the corner, its steps rounded to a whole
    /// number.
    fn round(&mut self, at: Point64, before: Vector, after: Vector, angle: f64) {
        let steps = (self.steps_per_rad * angle.abs()).round();
        let mut arm = (before.0 * self.delta, before.1 * self.delta);
        self.push(at.x as f64 + arm.0, at.y as f64 + arm.1);
        let (sin, cos) = self.step;
        let mut step = 1.0;
        while step < steps {
            arm = (arm.0 * cos - sin * arm.1, arm.0 * sin + arm.1 * cos);
            self.push(at.x as f64 + arm.0, at.y as f64 + arm.1);
            step += 1.0;
        }
        self.push_beside(at, after);
    }
}

/// `GetUnitNormal`: out of the outline, for one that runs counter-clockwise.
fn normal(from: Point64, to: Point64) -> Vector {
    if from == to {
        return (0.0, 0.0);
    }
    let (dx, dy) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
    let inverse = 1.0 / (dx * dx + dy * dy).sqrt();
    (dy * inverse, -(dx * inverse))
}

fn unit(v: Vector) -> Vector {
    let size = (v.0 * v.0 + v.1 * v.1).sqrt();
    if size.abs() < 0.001 {
        return (0.0, 0.0);
    }
    let inverse = 1.0 / size;
    (v.0 * inverse, v.1 * inverse)
}

fn dot(a: Vector, b: Vector) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// The sine and cosine of the turn from the side before to the one after,
/// by their normals.
fn turn(after: Vector, before: Vector) -> Vector {
    (after.1 * before.0 - before.1 * after.0, dot(after, before))
}

fn distance_sq(a: Point64, b: Point64) -> f64 {
    let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
    dx * dx + dy * dy
}

/// `CrossProductSign`: 1 where the way through the three points turns
/// left, -1 right.
fn turning(a: Point64, b: Point64, c: Point64) -> i8 {
    let turn = i128::from(b.x - a.x) * i128::from(c.y - b.y)
        - i128::from(b.y - a.y) * i128::from(c.x - b.x);
    turn.signum() as i8
}

/// `GetLineIntersectPt`: where the line through `b` crosses `a`, kept
/// within `a`; none when they run alike.
fn crossing(a: (Vector, Vector), b: (Vector, Vector)) -> Option<Vector> {
    let (dx1, dy1) = (a.1.0 - a.0.0, a.1.1 - a.0.1);
    let (dx2, dy2) = (b.1.0 - b.0.0, b.1.1 - b.0.1);
    let det = dy1 * dx2 - dy2 * dx1;
    if det == 0.0 {
        return None;
    }
    let t = ((a.0.0 - b.0.0) * dy2 - (a.0.1 - b.0.1) * dx2) / det;
    Some(if t <= 0.0 {
        a.0
    } else if t >= 1.0 {
        a.1
    } else {
        (a.0.0 + t * dx1, a.0.1 + t * dy1)
    })
}

#[cfg(test)]
mod tests {
    use edge_geom::{ExPolygon, Point2, Polygon};

    use crate::{Join, closing, offset};

    fn region(points: &[(i64, i64)]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
            },
            holes: Vec::new(),
        }
    }

    fn rings(regions: &[ExPolygon]) -> Vec<Vec<(i64, i64)>> {
        (regions.iter().flat_map(ExPolygon::rings))
            .map(|ring| ring.points.iter().map(|p| (p.x, p.y)).collect())
            .collect()
    }

    /// Growing, a corner that turns inward is left to the union: its two
    /// rounded sides cross at (876302, 935439), a unit from where the sides
    /// themselves do, which is where Clipper2 puts it only when told that
    /// no outline runs the wrong way.
    #[test]
    fn a_hollow_corner_grown_round_lies_where_the_references_does() {
        let hook = region(&[
            (0, 0),
            (1323360, 35590),
            (1310952, 496967),
            (438564, 473506),
            (415382, 1335488),
            (-35590, 1323360),
        ]);
        let round = offset(&[hook], 449_999, Join::Round { tolerance: 12_500 }).unwrap();
        let ring = rings(&round).remove(0);
        assert_eq!(
            ring[6..10],
            [
                (1564633, 868646),
                (1298855, 946803),
                (876302, 935439),
                (865218, 1347586),
            ]
        );
    }

    /// What the reference's own Clipper2 makes of the same outlines, to
    /// the unit and from the same first point.
    #[test]
    fn outlines_move_as_the_references_clipper_moves_them() {
        let square = region(&[
            (143712584, 137979240),
            (142020760, 135712584),
            (144287416, 134020760),
            (145979240, 136287416),
        ]);
        let round = offset(&[square], 210_000, Join::Round { tolerance: 12_500 }).unwrap();
        assert_eq!(
            rings(&round),
            [[
                (144455707, 133895148),
                (146147531, 136161804),
                (146188952, 136298403),
                (146104852, 136455707),
                (143838196, 138147531),
                (143701597, 138188952),
                (143544293, 138104852),
                (141852469, 135838196),
                (141811048, 135701597),
                (141895148, 135544293),
                (144161804, 133852469),
                (144298403, 133811048),
            ]]
        );
        let small = region(&[
            (143803340, 136459701),
            (143540299, 135803340),
            (144196660, 135540299),
            (144459701, 136196660),
        ]);
        let cut = offset(&[small], 400_000, Join::Square).unwrap();
        assert_eq!(
            rings(&cut),
            [[
                (144506319, 135237706),
                (144892629, 136201656),
                (144762294, 136506319),
                (143798344, 136892629),
                (143493681, 136762294),
                (143107371, 135798344),
                (143237706, 135493681),
                (144201656, 135107371),
            ]]
        );
        let two = [
            region(&[
                (143912877, 128000474),
                (151999526, 135912877),
                (144087123, 143999526),
                (136000474, 136087123),
            ]),
            region(&[
                (142187007, 138636865),
                (140931947, 135090577),
                (143916832, 132801081),
                (147016652, 134932382),
                (145947562, 138539095),
            ]),
        ];
        let inner = offset(&two[..1], -49_000, Join::MITER).unwrap();
        assert_eq!(
            rings(&inner),
            [[
                (151930234, 135913632),
                (144086368, 143930234),
                (136069766, 136086368),
                (143913632, 128069766),
            ]]
        );
        let inner = offset(&two[1..], -49_000, Join::MITER).unwrap();
        assert_eq!(
            rings(&inner),
            [[
                (146959555, 134952589),
                (145910700, 138491037),
                (142221322, 138586956),
                (140990017, 135107790),
                (143918406, 132861628),
            ]]
        );
    }

    /// Closing the small gaps of a round outline leaves its corners where
    /// they are, within a unit. They moved by up to 49 along it, which decided
    /// what simplifying it left out.
    #[test]
    fn closing_a_round_outline_leaves_its_corners_where_they_are() {
        let corners: Vec<(i64, i64)> = (0..183)
            .map(|at| {
                let (sin, cos) = (f64::from(at) * std::f64::consts::TAU / 183.0).sin_cos();
                (
                    (13_500_000.0 * cos).round() as i64,
                    (13_500_000.0 * sin).round() as i64,
                )
            })
            .collect();
        let closed = closing(&[region(&corners)], 49_000, Join::MITER).unwrap();
        let [ring] = &rings(&closed)[..] else {
            panic!("one ring stays one");
        };
        assert_eq!(ring.len(), corners.len());
        for (x, y) in &corners {
            assert!(
                (ring.iter()).any(|(a, b)| (a - x).abs() <= 1 && (b - y).abs() <= 1),
                "{x}, {y} moved"
            );
        }
    }
}
