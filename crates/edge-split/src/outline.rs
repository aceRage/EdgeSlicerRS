//! Regions' outlines: what holds a point, and which side of an outline is
//! nearest it.

use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled, unscaled};

use crate::usable::from_segment;

pub(crate) fn mm(p: Point2) -> [f64; 2] {
    [unscaled(p.x), unscaled(p.y)]
}

pub(crate) fn sides(ring: &Polygon) -> impl Iterator<Item = [Point2; 2]> + '_ {
    let n = ring.points.len();
    (0..n).map(move |i| [ring.points[i], ring.points[(i + 1) % n]])
}

/// Whether a ring holds a point: `edge` for one on it.
fn ring_holds(ring: &Polygon, p: Point2, edge: bool) -> bool {
    let mut inside = false;
    for [a, b] in sides(ring) {
        let cross = i128::from(b.x - a.x) * i128::from(p.y - a.y)
            - i128::from(b.y - a.y) * i128::from(p.x - a.x);
        if cross == 0
            && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
            && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
        {
            return edge;
        }
        if (a.y > p.y) != (b.y > p.y) && (cross > 0) == (b.y > a.y) {
            inside = !inside;
        }
    }
    inside
}

/// Whether a region holds a point, one on its outline included.
pub(crate) fn holds(region: &ExPolygon, p: Point2) -> bool {
    ring_holds(&region.contour, p, true) && !region.holes.iter().any(|h| ring_holds(h, p, false))
}

pub(crate) fn any_holds(regions: &[ExPolygon], [x, y]: [f64; 2]) -> bool {
    let p = Point2::from_mm(x, y);
    regions.iter().any(|region| holds(region, p))
}

pub(crate) fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum()
}

/// The box round some regions, in mm.
pub fn extents(regions: &[ExPolygon]) -> Option<[[f64; 2]; 2]> {
    regions
        .iter()
        .filter_map(ExPolygon::extents)
        .reduce(|(a, b), (c, d)| {
            let least = |p: Point2, q: Point2| Point2 {
                x: p.x.min(q.x),
                y: p.y.min(q.y),
            };
            let most = |p: Point2, q: Point2| Point2 {
                x: p.x.max(q.x),
                y: p.y.max(q.y),
            };
            (least(a, c), most(b, d))
        })
        .map(|(lo, hi)| [mm(lo), mm(hi)])
}

/// A rectangle as a region.
pub(crate) fn rectangle([lo, hi]: [[f64; 2]; 2]) -> ExPolygon {
    let points = [
        [lo[0], lo[1]],
        [hi[0], lo[1]],
        [hi[0], hi[1]],
        [lo[0], hi[1]],
    ]
    .map(|[x, y]| Point2::from_mm(x, y));
    ExPolygon {
        contour: Polygon {
            points: points.to_vec(),
        },
        holes: Vec::new(),
    }
}

const LEAF: usize = 4;

struct Node {
    lo: [f64; 2],
    hi: [f64; 2],
    /// A leaf's sides, or the second child (the first is the next node).
    from: usize,
    count: usize,
}

/// The sides of some outlines, in mm, to find the nearest of.
pub(crate) struct Sides {
    sides: Vec<[[f64; 2]; 2]>,
    order: Vec<usize>,
    nodes: Vec<Node>,
}

impl Sides {
    pub fn of(regions: &[ExPolygon]) -> Self {
        Self::new(
            regions
                .iter()
                .flat_map(ExPolygon::rings)
                .flat_map(sides)
                .map(|side| side.map(mm))
                .collect(),
        )
    }

    pub fn new(sides: Vec<[[f64; 2]; 2]>) -> Self {
        let mut out = Self {
            order: (0..sides.len()).collect(),
            sides,
            nodes: Vec::new(),
        };
        if !out.sides.is_empty() {
            out.build(0, out.sides.len());
        }
        out
    }

    fn build(&mut self, from: usize, to: usize) {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for &side in &self.order[from..to] {
            for p in self.sides[side] {
                for a in 0..2 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
        }
        let at = self.nodes.len();
        self.nodes.push(Node {
            lo,
            hi,
            from,
            count: to - from,
        });
        if to - from <= LEAF {
            return;
        }
        let axis = usize::from(hi[1] - lo[1] > hi[0] - lo[0]);
        let middle = (from + to) / 2;
        let sides = &self.sides;
        let key = |side: usize| sides[side][0][axis] + sides[side][1][axis];
        self.order[from..to].select_nth_unstable_by(middle - from, |a, b| {
            key(*a).total_cmp(&key(*b)).then(a.cmp(b))
        });
        self.build(from, middle);
        self.nodes[at].from = self.nodes.len();
        self.nodes[at].count = 0;
        self.build(middle, to);
    }

    fn away(node: &Node, p: [f64; 2]) -> f64 {
        let off = [0, 1].map(|a| (node.lo[a] - p[a]).max(p[a] - node.hi[a]).max(0.0));
        off[0].hypot(off[1])
    }

    /// The nearest side (the first of equals) and how far it is, in mm.
    pub fn nearest(&self, p: [f64; 2]) -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        let mut stack = if self.nodes.is_empty() {
            vec![]
        } else {
            vec![0]
        };
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at];
            if best.is_some_and(|(d, _)| Self::away(node, p) > d) {
                continue;
            }
            if node.count == 0 {
                let (first, second) = (at + 1, node.from);
                if Self::away(&self.nodes[first], p) <= Self::away(&self.nodes[second], p) {
                    stack.extend([second, first]);
                } else {
                    stack.extend([first, second]);
                }
                continue;
            }
            for &side in &self.order[node.from..node.from + node.count] {
                let [a, b] = self.sides[side];
                let found = (from_segment(p, a, b), side);
                if best.is_none_or(|best| found < best) {
                    best = Some(found);
                }
            }
        }
        best
    }

    pub fn distance(&self, p: [f64; 2]) -> f64 {
        self.nearest(p).map_or(f64::INFINITY, |(d, _)| d)
    }

    /// Whether some side reaches into the box, its edges included.
    pub fn reach_into(&self, lo: [f64; 2], hi: [f64; 2]) -> bool {
        let mut stack = if self.nodes.is_empty() {
            vec![]
        } else {
            vec![0]
        };
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at];
            if (0..2).any(|a| node.lo[a] > hi[a] || node.hi[a] < lo[a]) {
                continue;
            }
            if node.count == 0 {
                stack.extend([at + 1, node.from]);
                continue;
            }
            if self.order[node.from..node.from + node.count]
                .iter()
                .any(|side| crosses(self.sides[*side], lo, hi))
            {
                return true;
            }
        }
        false
    }
}

/// Whether a side touches a box (Liang and Barsky; `segment_touches_box`).
fn crosses([a, b]: [[f64; 2]; 2], lo: [f64; 2], hi: [f64; 2]) -> bool {
    let (mut t0, mut t1) = (0f64, 1f64);
    for k in 0..2 {
        let d = b[k] - a[k];
        for (p, q) in [(-d, a[k] - lo[k]), (d, hi[k] - a[k])] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
            } else if p < 0.0 {
                t0 = t0.max(q / p);
            } else {
                t1 = t1.min(q / p);
            }
        }
    }
    t0 <= t1
}

/// The stretches of a region's outline along the line `at` on coordinate
/// `coord` (0: u, 1: v), as spans of the other, in mm (`side_intervals`).
pub(crate) fn spans_along(region: &ExPolygon, coord: usize, at: Coord) -> Vec<[f64; 2]> {
    const NEAR: Coord = 10;
    let pick = |p: Point2| if coord == 0 { (p.x, p.y) } else { (p.y, p.x) };
    region
        .rings()
        .flat_map(sides)
        .filter_map(|[a, b]| {
            let ((on_a, a), (on_b, b)) = (pick(a), pick(b));
            if (on_a - at).abs() > NEAR || (on_b - at).abs() > NEAR {
                return None;
            }
            let span = [unscaled(a.min(b)), unscaled(a.max(b))];
            (span[1] - span[0] > 1e-6).then_some(span)
        })
        .collect()
}

pub(crate) fn overlap(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    a.iter()
        .any(|a| b.iter().any(|b| a[1].min(b[1]) - a[0].max(b[0]) > 1e-4))
}

pub(crate) fn units(mm: f64) -> Coord {
    scaled(mm)
}

/// The outlines of shapes as lines, two points each, put where `place` says.
pub(crate) fn lines(shapes: &[ExPolygon], place: impl Fn([f64; 2]) -> [f64; 3]) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for ring in shapes
        .iter()
        .flat_map(|shape| std::iter::once(&shape.contour).chain(&shape.holes))
    {
        let at: Vec<[f64; 3]> = (ring.points.iter())
            .map(|p| place(mm(*p)))
            .collect();
        for (index, from) in at.iter().enumerate() {
            out.extend([*from, at[(index + 1) % at.len()]]);
        }
    }
    out
}
