//! Triangulating a flat polygon with holes by cutting off ears, every
//! corner of the polygon kept: the cap over a cut ([`crate::cut`]).
//!
//! The method is Mapbox's earcut (ISC licence), whose steps this follows:
//! holes joined to the outline by bridges from their leftmost corners, ears
//! taken off while there are any, and a polygon with none split along a
//! diagonal that lies inside it. Unlike earcut it never drops a corner: a
//! corner on a line between its neighbours is a corner of the side of the
//! half next to it, and the cap has to meet it there or the half is not
//! closed. So no triangle of three corners on a line is taken (an ear has
//! to turn), and nothing is "cured" by leaving corners out.
//!
//! An outline whose sides cross by a hair, as rounding or a mesh that
//! passes through itself makes them, can have no ear left and no diagonal.
//! The corner is then taken off that does the least harm ([`Ring::least`]).
//! Some of the triangles are then turned over and lie over others, by about
//! as little as the sides cross: of a few ways the one is taken that turns
//! over least. Their edges are still the outline's and one another's, each
//! once each way, so the solid is closed, and their areas still come to the
//! outline's.

/// One corner of the ring being cut down.
struct Node {
    /// The vertex, as given.
    v: u32,
    x: f64,
    y: f64,
    prev: usize,
    next: usize,
}

struct Ring {
    nodes: Vec<Node>,
    /// How near a corner may come to an ear, in mm, for the ear to be left.
    hair: f64,
    /// Whether a corner was taken off that is no ear.
    forced: bool,
}

/// The sign of the turn at `q` from `p` to `r`, as earcut measures it:
/// negative for a turn to the left (a convex corner of an anticlockwise
/// ring).
fn area(p: &Node, q: &Node, r: &Node) -> f64 {
    (q.y - p.y) * (r.x - q.x) - (q.x - p.x) * (r.y - q.y)
}

/// How small a turn's sine is taken as straight on.
const STRAIGHT: f64 = 1e-9;

fn length(p: &Node, q: &Node) -> f64 {
    (q.x - p.x).hypot(q.y - p.y)
}

fn same(p: &Node, q: &Node) -> bool {
    p.x == q.x && p.y == q.y
}

#[allow(clippy::too_many_arguments)]
fn in_triangle(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64, px: f64, py: f64) -> bool {
    (cx - px) * (ay - py) >= (ax - px) * (cy - py)
        && (ax - px) * (by - py) >= (bx - px) * (ay - py)
        && (bx - px) * (cy - py) >= (cx - px) * (by - py)
}

/// Whether `p` is in the anticlockwise triangle `a b c` or on its edges,
/// or so near an edge that it may have been worked out to lie on it, or
/// nearer than `hair`.
fn near_triangle(a: &Node, b: &Node, c: &Node, p: &Node, hair: f64) -> bool {
    let side = |s: &Node, e: &Node| {
        let cross = (e.x - s.x) * (p.y - s.y) - (e.y - s.y) * (p.x - s.x);
        cross >= -(STRAIGHT * length(s, p) + hair) * length(s, e)
    };
    side(a, b) && side(b, c) && side(c, a)
}

impl Ring {
    fn n(&self, i: usize) -> &Node {
        &self.nodes[i]
    }

    fn insert(&mut self, v: u32, [x, y]: [f64; 2], last: Option<usize>) -> usize {
        let at = self.nodes.len();
        match last {
            None => self.nodes.push(Node {
                v,
                x,
                y,
                prev: at,
                next: at,
            }),
            Some(last) => {
                let next = self.nodes[last].next;
                self.nodes.push(Node {
                    v,
                    x,
                    y,
                    prev: last,
                    next,
                });
                self.nodes[next].prev = at;
                self.nodes[last].next = at;
            }
        }
        at
    }

    fn remove(&mut self, i: usize) {
        let (prev, next) = (self.nodes[i].prev, self.nodes[i].next);
        self.nodes[next].prev = prev;
        self.nodes[prev].next = next;
    }

    /// Drops a corner that follows itself (two nodes of one vertex next to
    /// each other, as a bridge can leave). Corners on a line stay.
    fn tidy(&mut self, start: usize) -> usize {
        let mut start = start;
        let mut p = start;
        loop {
            let next = self.nodes[p].next;
            if next != p && self.nodes[p].v == self.nodes[next].v {
                self.remove(next);
                if next == start {
                    start = p;
                }
                if self.nodes[p].next == p {
                    return p;
                }
                continue;
            }
            p = next;
            if p == start {
                return start;
            }
        }
    }

    fn is_ear(&self, ear: usize) -> bool {
        let b = self.n(ear);
        let a = self.n(b.prev);
        let c = self.n(b.next);
        // A turn too slight to tell from a straight line, where the corners
        // were worked out to lie on one, is taken as none: its triangle
        // would have no area once its corners are rounded.
        if area(a, b, c) >= -STRAIGHT * length(a, b) * length(b, c) {
            return false;
        }
        let (x0, x1) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
        let (y0, y1) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
        let mut p = c.next;
        while p != b.prev {
            let q = self.n(p);
            if q.x >= x0 - self.hair
                && q.x <= x1 + self.hair
                && q.y >= y0 - self.hair
                && q.y <= y1 + self.hair
                && !same(q, a)
                && !same(q, c)
                && near_triangle(a, b, c, q, self.hair)
            {
                return false;
            }
            p = q.next;
        }
        true
    }

    /// Takes ears off the ring until it is gone.
    fn cut_down(&mut self, ear: usize, out: &mut Vec<[u32; 3]>, pass: u8) {
        let mut ear = ear;
        let mut stop = ear;
        let mut pass = pass;
        loop {
            let (prev, next) = (self.n(ear).prev, self.n(ear).next);
            if prev == next {
                // Two corners left: nothing to cover.
                return;
            }
            if self.n(prev).prev == next {
                // The last three: a triangle, however thin.
                let (a, b, c) = (self.n(prev), self.n(ear), self.n(next));
                let turns = area(a, b, c) < 0.0;
                self.take(ear, out);
                self.forced |= !turns;
                return;
            }
            if self.is_ear(ear) {
                self.take(ear, out);
                ear = self.n(next).next;
                stop = ear;
                continue;
            }
            ear = next;
            if ear == stop {
                if pass == 0 {
                    ear = self.tidy(ear);
                    pass = 1;
                } else if self.split(ear, out) {
                    return;
                } else {
                    let least = self.least(ear);
                    ear = self.n(least).next;
                    self.take(least, out);
                    self.forced = true;
                    ear = self.tidy(ear);
                }
                stop = ear;
            }
        }
    }

    /// Takes a corner off with its triangle, or with none where the ring
    /// comes back the way it went.
    fn take(&mut self, ear: usize, out: &mut Vec<[u32; 3]>) {
        let b = self.n(ear);
        let (a, c) = (self.n(b.prev), self.n(b.next));
        if a.v != b.v && b.v != c.v && c.v != a.v {
            out.push([a.v, b.v, c.v]);
        }
        self.remove(ear);
    }

    /// The corner of a ring without an ear that does the least harm taken
    /// off as if it were one: the least far that its triangle is turned
    /// over, or that another corner is inside it, the first of those alike.
    /// Corners that hardly turn come last, as their triangles have no area.
    fn least(&self, start: usize) -> usize {
        let mut found = (true, f64::INFINITY, start);
        let mut at = start;
        loop {
            let b = self.n(at);
            let (a, c) = (self.n(b.prev), self.n(b.next));
            if a.v == c.v {
                // There and back again: no triangle at all.
                return at;
            }
            // How far `p` is to the left of the line from `s` to `e`.
            let left = |s: &Node, e: &Node, p: &Node| {
                let long = length(s, e);
                if long == 0.0 {
                    0.0
                } else {
                    -area(s, e, p) / long
                }
            };
            let flat = area(a, b, c).abs() <= STRAIGHT * length(a, b) * length(b, c);
            let mut harm = left(a, c, b).max(0.0);
            let mut p = c.next;
            while p != b.prev {
                let q = self.n(p);
                if !same(q, a) && !same(q, b) && !same(q, c) {
                    let deep = left(a, b, q).min(left(b, c, q)).min(left(c, a, q));
                    harm = harm.max(deep);
                }
                p = q.next;
            }
            if (flat, harm) < (found.0, found.1) {
                found = (flat, harm, at);
            }
            at = b.next;
            if at == start {
                return found.2;
            }
        }
    }

    /// Splits a ring with no ear along a diagonal inside it and cuts down
    /// each side; false when it has none.
    fn split(&mut self, start: usize, out: &mut Vec<[u32; 3]>) -> bool {
        let mut a = start;
        loop {
            let mut b = self.n(self.n(a).next).next;
            while b != self.n(a).prev {
                if self.n(a).v != self.n(b).v && self.valid_diagonal(a, b) {
                    let c = self.join(a, b);
                    let a = self.tidy(a);
                    let c = self.tidy(c);
                    self.cut_down(a, out, 1);
                    self.cut_down(c, out, 1);
                    return true;
                }
                b = self.n(b).next;
            }
            a = self.n(a).next;
            if a == start {
                return false;
            }
        }
    }

    /// Joins `a` and `b` by two edges, one each way, making two rings of
    /// one (or one of two, for a hole): answers the copy of `b` that starts
    /// the second.
    fn join(&mut self, a: usize, b: usize) -> usize {
        let (av, ax, ay) = (self.n(a).v, self.n(a).x, self.n(a).y);
        let (bv, bx, by) = (self.n(b).v, self.n(b).x, self.n(b).y);
        let an = self.n(a).next;
        let bp = self.n(b).prev;
        let a2 = self.nodes.len();
        self.nodes.push(Node {
            v: av,
            x: ax,
            y: ay,
            prev: a2,
            next: a2,
        });
        let b2 = self.nodes.len();
        self.nodes.push(Node {
            v: bv,
            x: bx,
            y: by,
            prev: b2,
            next: b2,
        });
        self.nodes[a].next = b;
        self.nodes[b].prev = a;
        self.nodes[a2].next = an;
        self.nodes[an].prev = a2;
        self.nodes[b2].next = a2;
        self.nodes[a2].prev = b2;
        self.nodes[bp].next = b2;
        self.nodes[b2].prev = bp;
        b2
    }

    fn valid_diagonal(&self, a: usize, b: usize) -> bool {
        let (na, nb) = (self.n(a), self.n(b));
        self.n(na.next).v != nb.v
            && self.n(na.prev).v != nb.v
            && !self.crosses_ring(a, b)
            && ((self.locally_inside(a, b)
                && self.locally_inside(b, a)
                && self.middle_inside(a, b)
                && (area(self.n(na.prev), na, self.n(nb.prev)) != 0.0
                    || area(na, self.n(nb.prev), nb) != 0.0))
                || (same(na, nb)
                    && area(self.n(na.prev), na, self.n(na.next)) > 0.0
                    && area(self.n(nb.prev), nb, self.n(nb.next)) > 0.0))
    }

    fn crosses_ring(&self, a: usize, b: usize) -> bool {
        let (va, vb) = (self.n(a).v, self.n(b).v);
        let mut p = a;
        loop {
            let q = self.n(p).next;
            let (vp, vq) = (self.n(p).v, self.n(q).v);
            if vp != va
                && vq != va
                && vp != vb
                && vq != vb
                && intersects(self.n(p), self.n(q), self.n(a), self.n(b))
            {
                return true;
            }
            p = q;
            if p == a {
                return false;
            }
        }
    }

    fn locally_inside(&self, a: usize, b: usize) -> bool {
        let (na, nb) = (self.n(a), self.n(b));
        let (prev, next) = (self.n(na.prev), self.n(na.next));
        // A corner that folds back to within a hair has nothing inside it,
        // though by that hair it may look as if it had all round it.
        let ahead = (prev.x - na.x) * (next.x - na.x) + (prev.y - na.y) * (next.y - na.y);
        let long = length(prev, na).max(length(na, next));
        if self.hair > 0.0 && ahead > 0.0 && area(prev, na, next).abs() <= self.hair * long {
            return false;
        }
        if area(prev, na, next) < 0.0 {
            area(na, nb, next) >= 0.0 && area(na, prev, nb) >= 0.0
        } else {
            area(na, nb, prev) < 0.0 || area(na, next, nb) < 0.0
        }
    }

    fn middle_inside(&self, a: usize, b: usize) -> bool {
        let (na, nb) = (self.n(a), self.n(b));
        let (px, py) = ((na.x + nb.x) / 2.0, (na.y + nb.y) / 2.0);
        let mut inside = false;
        let mut p = a;
        loop {
            let q = self.n(p).next;
            let (np, nq) = (self.n(p), self.n(q));
            if (np.y > py) != (nq.y > py)
                && nq.y != np.y
                && px < (nq.x - np.x) * (py - np.y) / (nq.y - np.y) + np.x
            {
                inside = !inside;
            }
            p = q;
            if p == a {
                return inside;
            }
        }
    }

    fn leftmost(&self, start: usize) -> usize {
        let mut p = start;
        let mut left = start;
        loop {
            let (np, nl) = (self.n(p), self.n(left));
            if np.x < nl.x || (np.x == nl.x && np.y < nl.y) {
                left = p;
            }
            p = np.next;
            if p == start {
                return left;
            }
        }
    }

    /// The corner of the outline nearest to a hole's leftmost corner: where
    /// a hole is bridged to that has no outline to its left, because it
    /// sticks out of it by a hair.
    fn nearest(&self, hole: usize, outer: usize) -> usize {
        let mut found = (f64::INFINITY, outer);
        let mut p = outer;
        loop {
            let far = length(self.n(p), self.n(hole));
            if far < found.0 {
                found = (far, p);
            }
            p = self.n(p).next;
            if p == outer {
                return found.1;
            }
        }
    }

    /// The corner of the outline a hole's leftmost corner is bridged to.
    fn bridge(&self, hole: usize, outer: usize) -> Option<usize> {
        let (hx, hy) = (self.n(hole).x, self.n(hole).y);
        let mut p = outer;
        let mut qx = f64::NEG_INFINITY;
        let mut m: Option<usize> = None;
        loop {
            let (np, nn) = (self.n(p), self.n(self.n(p).next));
            if hy <= np.y && hy >= nn.y && nn.y != np.y {
                let x = np.x + (hy - np.y) * (nn.x - np.x) / (nn.y - np.y);
                if x <= hx && x > qx {
                    qx = x;
                    let pick = if np.x < nn.x { p } else { np.next };
                    m = Some(pick);
                    if x == hx {
                        return m;
                    }
                }
            }
            p = np.next;
            if p == outer {
                break;
            }
        }
        let mut m = m?;
        let stop = m;
        let (mx, my) = (self.n(m).x, self.n(m).y);
        let mut tan_min = f64::INFINITY;
        let mut p = m;
        loop {
            let np = self.n(p);
            if hx >= np.x && np.x >= mx && hx != np.x && {
                let (ax, cx) = if hy < my { (hx, qx) } else { (qx, hx) };
                in_triangle(ax, hy, mx, my, cx, hy, np.x, np.y)
            } {
                let tan = (hy - np.y).abs() / (hx - np.x);
                if self.locally_inside(p, hole)
                    && (tan < tan_min
                        || (tan == tan_min
                            && (np.x > self.n(m).x
                                || (np.x == self.n(m).x && self.sector_contains(m, p)))))
                {
                    m = p;
                    tan_min = tan;
                }
            }
            p = np.next;
            if p == stop {
                return Some(m);
            }
        }
    }

    fn sector_contains(&self, m: usize, p: usize) -> bool {
        let (nm, np) = (self.n(m), self.n(p));
        area(self.n(nm.prev), nm, self.n(np.prev)) < 0.0
            && area(self.n(np.next), nm, self.n(nm.next)) < 0.0
    }
}

fn sign(v: f64) -> i8 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

fn on_segment(p: &Node, q: &Node, r: &Node) -> bool {
    q.x <= p.x.max(r.x) && q.x >= p.x.min(r.x) && q.y <= p.y.max(r.y) && q.y >= p.y.min(r.y)
}

fn intersects(p1: &Node, q1: &Node, p2: &Node, q2: &Node) -> bool {
    let o1 = sign(area(p1, q1, p2));
    let o2 = sign(area(p1, q1, q2));
    let o3 = sign(area(p2, q2, p1));
    let o4 = sign(area(p2, q2, q1));
    (o1 != o2 && o3 != o4)
        || (o1 == 0 && on_segment(p1, p2, q1))
        || (o2 == 0 && on_segment(p1, q2, q1))
        || (o3 == 0 && on_segment(p2, p1, q2))
        || (o4 == 0 && on_segment(p2, q1, q2))
}

/// Turns the shared side of a triangle of no area and the one beside it, so
/// that neither is flat, where there is one beside it that lets it.
fn unflatten(triangles: &mut [[u32; 3]], xy: &impl Fn(u32) -> [f64; 2]) {
    let node = |v: u32| {
        let [x, y] = xy(v);
        Node {
            v,
            x,
            y,
            prev: 0,
            next: 0,
        }
    };
    let turns = |t: [u32; 3]| {
        let [a, b, c] = t.map(node);
        let sides = [length(&a, &b), length(&b, &c), length(&c, &a)];
        let long = sides.iter().copied().fold(0.0, f64::max);
        -area(&a, &b, &c) > STRAIGHT * long * long
    };
    loop {
        let mut turned = false;
        for at in 0..triangles.len() {
            let t = triangles[at];
            if turns(t) {
                continue;
            }
            // Its longest side, and the triangle that runs it back.
            let far = |k: usize| length(&node(t[k]), &node(t[(k + 1) % 3]));
            let k = (0..3).max_by(|a, b| far(*a).total_cmp(&far(*b)));
            let k = k.expect("three sides");
            let (u, v, w) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let beside = triangles.iter().enumerate().find_map(|(other, o)| {
                let k = (0..3).find(|k| o[*k] == v && o[(*k + 1) % 3] == u)?;
                Some((other, o[(k + 2) % 3]))
            });
            let Some((other, x)) = beside else { continue };
            let (first, second) = ([u, x, w], [x, v, w]);
            if x != w && turns(first) && turns(second) {
                triangles[at] = first;
                triangles[other] = second;
                turned = true;
            }
        }
        if !turned {
            return;
        }
    }
}

/// Triangulates an outline (anticlockwise) with its holes (clockwise),
/// each a ring of vertices placed by `xy`, adding the triangles
/// (anticlockwise) to `out`: with the rings' edges run back they are a
/// closed surface, whatever the rings. False, with nothing added, when a
/// ring has not three corners.
pub(crate) fn triangulate(
    outline: &[u32],
    holes: &[Vec<u32>],
    xy: &impl Fn(u32) -> [f64; 2],
    out: &mut Vec<[u32; 3]>,
) -> bool {
    if outline.len() < 3 || holes.iter().any(|hole| hole.len() < 3) {
        return false;
    }
    let (triangles, forced) = cut_rings(outline, holes, xy, 0.0);
    if !forced {
        out.extend(triangles);
        return true;
    }
    // With ears left where a corner nearly touches them, the places where
    // sides cross are come to last and by themselves.
    let turned_over = |triangles: &[[u32; 3]]| {
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(xy);
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        -(triangles.iter().map(area).filter(|a| *a < 0.0)).sum::<f64>()
    };
    let mut best = triangles;
    let mut least = turned_over(&best);
    for hair in [1e-6, 1e-5, 1e-4, 1e-3] {
        let (triangles, _) = cut_rings(outline, holes, xy, hair);
        let over = turned_over(&triangles);
        if over < least {
            (best, least) = (triangles, over);
        }
    }
    unflatten(&mut best, xy);
    out.extend(best);
    true
}

/// The triangles of a flat area to be looked at: its outline
/// (anticlockwise) without its holes (clockwise), any with less than three
/// corners left out.
pub fn filled(outline: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> Vec<[[f64; 2]; 3]> {
    let mut corners: Vec<[f64; 2]> = Vec::new();
    let mut ring = |ring: &[[f64; 2]]| -> Vec<u32> {
        let first = corners.len() as u32;
        corners.extend(ring);
        (first..corners.len() as u32).collect()
    };
    let outline = ring(outline);
    let holes: Vec<Vec<u32>> = (holes.iter().filter(|hole| hole.len() > 2))
        .map(|hole| ring(hole))
        .collect();
    let mut triangles = Vec::new();
    triangulate(&outline, &holes, &|v| corners[v as usize], &mut triangles);
    (triangles.into_iter())
        .map(|triangle| triangle.map(|v| corners[v as usize]))
        .collect()
}

/// The triangles of an outline with its holes, and whether any was cut that
/// is no ear.
fn cut_rings(
    outline: &[u32],
    holes: &[Vec<u32>],
    xy: &impl Fn(u32) -> [f64; 2],
    hair: f64,
) -> (Vec<[u32; 3]>, bool) {
    let mut ring = Ring {
        nodes: Vec::new(),
        hair,
        forced: false,
    };
    let mut last = None;
    for v in outline {
        last = Some(ring.insert(*v, xy(*v), last));
    }
    let mut outer = last.expect("an outline has corners");
    outer = ring.tidy(outer);
    let mut starts: Vec<usize> = Vec::new();
    for hole in holes {
        let mut last = None;
        for v in hole {
            last = Some(ring.insert(*v, xy(*v), last));
        }
        let start = ring.tidy(last.expect("a hole has corners"));
        starts.push(ring.leftmost(start));
    }
    starts.sort_by(|a, b| {
        let (na, nb) = (ring.n(*a), ring.n(*b));
        na.x.total_cmp(&nb.x)
            .then(na.y.total_cmp(&nb.y))
            .then(na.v.cmp(&nb.v))
    });
    for hole in starts {
        let bridge = ring.bridge(hole, outer);
        ring.forced |= bridge.is_none();
        let m = bridge.unwrap_or_else(|| ring.nearest(hole, outer));
        let back = ring.join(m, hole);
        ring.tidy(back);
        outer = ring.tidy(m);
    }
    let mut out = Vec::new();
    ring.cut_down(outer, &mut out, 0);
    (out, ring.forced)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(points: &[[f64; 2]], outline: &[u32], holes: &[Vec<u32>]) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        assert!(triangulate(
            outline,
            holes,
            &|v| points[v as usize],
            &mut out
        ));
        out
    }

    fn area_of(points: &[[f64; 2]], t: [u32; 3]) -> f64 {
        let [a, b, c] = t.map(|v| points[v as usize]);
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
    }

    #[test]
    fn a_flat_area_is_filled_without_its_holes() {
        let square = |from: f64, to: f64| vec![[from, from], [to, from], [to, to], [from, to]];
        let mut hole = square(1.0, 3.0);
        hole.reverse();
        let area = |triangles: &[[[f64; 2]; 3]]| -> f64 {
            (triangles.iter())
                .map(|points| area_of(points, [0, 1, 2]))
                .sum()
        };
        let filled_in = filled(&square(0.0, 4.0), &[hole, vec![[0.5, 0.5], [0.6, 0.6]]]);
        assert!((area(&filled_in) - 12.0).abs() < 1e-9);
        assert!((filled_in.iter()).all(|points| area_of(points, [0, 1, 2]) > 0.0));
        assert!((area(&filled(&square(0.0, 4.0), &[])) - 16.0).abs() < 1e-9);
        assert!(filled(&[[0.0, 0.0], [1.0, 0.0]], &[]).is_empty());
    }

    #[test]
    fn keeps_corners_on_a_line() {
        // A square with a corner halfway along each side.
        let points = [
            [0.0, 0.0],
            [1.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [2.0, 2.0],
            [1.0, 2.0],
            [0.0, 2.0],
            [0.0, 1.0],
        ];
        let out = run(&points, &[0, 1, 2, 3, 4, 5, 6, 7], &[]);
        assert_eq!(out.len(), 6);
        let total: f64 = out.iter().map(|t| area_of(&points, *t)).sum();
        assert_eq!(total, 4.0);
        assert!(out.iter().all(|t| area_of(&points, *t) > 0.0));
        let mut used: Vec<u32> = out.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(used.len(), 8);
    }

    /// That the triangles are a surface with the outline round it: every
    /// edge run once each way, once the outline is run back.
    fn closes(outline: &[u32], out: &[[u32; 3]]) {
        let mut runs = std::collections::BTreeMap::new();
        for t in out {
            for k in 0..3 {
                *runs.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
                *runs.entry((t[(k + 1) % 3], t[k])).or_insert(0) -= 1;
            }
        }
        for k in 0..outline.len() {
            let (a, b) = (outline[k], outline[(k + 1) % outline.len()]);
            *runs.entry((a, b)).or_insert(0) -= 1;
            *runs.entry((b, a)).or_insert(0) += 1;
        }
        assert!(runs.values().all(|n| *n == 0), "{runs:?}");
    }

    #[test]
    fn an_outline_that_crosses_itself_by_a_hair_is_cut_whole() {
        // A bridge of the 3DBenchy, whose sliver at the lower left has its
        // sides cross by 0.2 nm: no ear is left there.
        let points = [
            [1.80535, -8.899676],
            [1.803528, -8.91422],
            [0.97912, -8.830169],
            [0.979121, -8.830169],
            [1.953656, -8.929526],
            [2.943077, -9.00132],
            [9.334422, -9.360158],
            [9.385397, -9.311945],
            [9.387639, 0.0],
            [1.80535, 0.0],
        ];
        let outline: Vec<u32> = (0..10).collect();
        let out = run(&points, &outline, &[]);
        assert_eq!(out.len(), 8);
        closes(&outline, &out);
        let own: f64 = (0..10)
            .map(|k| {
                let ([a, b], [c, d]) = (points[k], points[(k + 1) % 10]);
                (a * d - c * b) / 2.0
            })
            .sum();
        let areas = || out.iter().map(|t| area_of(&points, *t));
        assert!((areas().sum::<f64>() - own).abs() < 1e-9);
        // What is turned over is as little as the sides cross.
        assert!(areas().filter(|a| *a < 0.0).sum::<f64>() > -1e-6);
    }

    #[test]
    fn a_ring_that_comes_back_the_way_it_went_is_taken_back() {
        // Out to 1 and back, then out to 2 and back.
        let points = [[0.0, 0.0], [-0.8, -0.2], [0.8, 5.6]];
        let outline = [0, 1, 0, 2];
        let out = run(&points, &outline, &[]);
        closes(&outline, &out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_hole_that_sticks_out_is_bridged_to_the_nearest_corner() {
        let points = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [-0.000_1, 4.0],
            [4.0, 6.0],
            [4.0, 4.0],
        ];
        let out = run(&points, &[0, 1, 2, 3], &[vec![4, 5, 6]]);
        assert_eq!(out.len(), 7);
        let total: f64 = out.iter().map(|t| area_of(&points, *t)).sum();
        assert!((total - 96.0).abs() < 1e-3);
        let over = out.iter().map(|t| area_of(&points, *t).min(0.0));
        assert!(over.sum::<f64>() > -1e-3);
    }

    #[test]
    fn bridges_holes() {
        let points = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [2.0, 2.0],
            [2.0, 4.0],
            [4.0, 4.0],
            [4.0, 2.0],
            [6.0, 6.0],
            [6.0, 8.0],
            [8.0, 8.0],
            [8.0, 6.0],
        ];
        let out = run(
            &points,
            &[0, 1, 2, 3],
            &[vec![4, 5, 6, 7], vec![8, 9, 10, 11]],
        );
        let total: f64 = out.iter().map(|t| area_of(&points, *t)).sum();
        assert!((total - 92.0).abs() < 1e-9);
        assert!(out.iter().all(|t| area_of(&points, *t) > 0.0));
        // n corners and h holes make n + 2h - 2 triangles.
        assert_eq!(out.len(), 12 + 4 - 2);
    }
}
