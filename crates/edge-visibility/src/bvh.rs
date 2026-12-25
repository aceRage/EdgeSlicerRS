//! Rays cast at a mesh: its triangles in a tree of boxes, so that a ray
//! is tried against few of them.
//!
//! The reference casts its rays through `AABBTreeIndirect`
//! (AABBTreeIndirect.hpp), whose triangle test is ported here as it is
//! (`intersect_triangle`, after Möller's `intersect_triangle1`, in double
//! precision with its epsilon of a millionth). The tree is this crate's
//! own: which triangle a ray meets first does not depend on the tree but
//! where two are met at the very same distance, as where two parts of an
//! object stand face to face. There the reference takes the one its tree
//! comes to first, so the order of the triangles in its tree is worked
//! out beside this one (`Tree::build_recursive`, `partition_input`): they
//! are halved by their middles along the longest side of the box round
//! them, down to single ones, with its own way of choosing a half. Its
//! boxes make for more than twice the work of these.

use crate::Triangles;

/// A place a ray meets the mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Which triangle.
    pub triangle: u32,
    /// How far along the ray, in lengths of its direction; kept in single
    /// precision as the reference keeps it (`igl::Hit`).
    pub t: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    min: [f64; 3],
    max: [f64; 3],
    /// For a leaf, where its triangles start in `order` and how many;
    /// else its second child (the first follows it) and 0.
    at: u32,
    count: u32,
}

/// A mesh's triangles in a tree of boxes. The tree holds the corners of
/// the triangles it was made of; the mesh its queries take is that one,
/// for the numbers of the triangles it gives back.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
    /// The corners of the triangle at each place in `order`, in double
    /// precision: what a ray is tried against, read in the order the
    /// leaves hold them and not looked up through the mesh each time.
    corners: Vec<[[f64; 3]; 3]>,
    /// Which each triangle is in the reference's tree, from the left.
    rank: Vec<u32>,
}

/// Triangles in a leaf, at most.
const LEAF: usize = 4;
/// The reference's epsilon for a ray that runs along a triangle's plane.
const EPSILON: f64 = 0.000_001;

fn corner(mesh: &Triangles, triangle: u32, which: usize) -> [f64; 3] {
    mesh.vertices[mesh.indices[triangle as usize][which] as usize].map(f64::from)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far along a ray it meets a triangle, if it does, before or behind
/// its origin (AABBTreeIndirect.hpp `intersect_triangle`).
fn intersect(origin: [f64; 3], direction: [f64; 3], corners: [[f64; 3]; 3]) -> Option<f64> {
    let edge1 = sub(corners[1], corners[0]);
    let edge2 = sub(corners[2], corners[0]);
    let pvec = cross(direction, edge2);
    let det = dot(edge1, pvec);
    let tvec = sub(origin, corners[0]);
    let qvec;
    if det > EPSILON {
        let u = dot(tvec, pvec);
        if u < 0.0 || u > det {
            return None;
        }
        qvec = cross(tvec, edge1);
        let v = dot(direction, qvec);
        if v < 0.0 || u + v > det {
            return None;
        }
    } else if det < -EPSILON {
        let u = dot(tvec, pvec);
        if u > 0.0 || u < det {
            return None;
        }
        qvec = cross(tvec, edge1);
        let v = dot(direction, qvec);
        if v > 0.0 || u + v < det {
            return None;
        }
    } else {
        // The ray runs along the triangle's plane.
        return None;
    }
    Some(dot(edge2, qvec) * (1.0 / det))
}

/// The place on a triangle nearest a point (after Ericson, Real-Time
/// Collision Detection, 5.1.5).
pub(crate) fn closest_on_triangle(p: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> [f64; 3] {
    let along = |from: [f64; 3], by: [f64; 3], t: f64| {
        [
            from[0] + by[0] * t,
            from[1] + by[1] * t,
            from[2] + by[2] * t,
        ]
    };
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return along(a, ab, d1 / (d1 - d3));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return along(a, ac, d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return along(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denominator = va + vb + vc;
    if denominator == 0.0 {
        // No area: the nearest of its corners.
        return [a, b, c]
            .into_iter()
            .min_by(|x, y| {
                let (dx, dy) = (sub(*x, p), sub(*y, p));
                dot(dx, dx).total_cmp(&dot(dy, dy))
            })
            .unwrap_or(a);
    }
    let (v, w) = (vb / denominator, vc / denominator);
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

/// Above this many triangles the two halves of a node are made side by
/// side; the tree is the same either way.
const SIDE_BY_SIDE: usize = 1 << 13;

/// The bins the places a node may be parted at are weighed by.
const BINS: usize = 16;

/// How deep a node may be parted where that is cheapest; from there on it
/// is halved, so a tree of all the triangles a `u32` can count is no deeper
/// than the 64 places its walks keep.
const PARTED: usize = 32;

/// Puts first the triangles that go in the first of a node's two halves,
/// and says how many: parted across the axis and at the place where the
/// boxes round the two, each by how many it holds, have the least surface,
/// as that is how often a ray has to look in them. `low` and `high` are the
/// least and greatest of the triangles' middles.
fn parted(
    order: &mut [u32],
    boxes: &[([f64; 3], [f64; 3])],
    low: [f64; 3],
    high: [f64; 3],
    depth: usize,
) -> usize {
    let key = |triangle: u32, axis: usize| {
        let (least, most) = boxes[triangle as usize];
        least[axis] + most[axis]
    };
    let bin = |triangle: u32, axis: usize| {
        let share = (key(triangle, axis) - low[axis]) / (high[axis] - low[axis]);
        ((share * BINS as f64) as usize).min(BINS - 1)
    };
    type Held = (usize, [f64; 3], [f64; 3]);
    let nothing: Held = (0, [f64::MAX; 3], [f64::MIN; 3]);
    let with = |a: Held, b: Held| -> Held {
        (
            a.0 + b.0,
            std::array::from_fn(|axis| a.1[axis].min(b.1[axis])),
            std::array::from_fn(|axis| a.2[axis].max(b.2[axis])),
        )
    };
    let cost = |(count, min, max): Held| {
        let [x, y, z] = std::array::from_fn(|axis| max[axis] - min[axis]);
        count as f64 * (x * y + y * z + z * x)
    };
    let mut best: Option<(f64, usize, usize)> = None;
    for axis in (0..3).filter(|&axis| depth < PARTED && high[axis] > low[axis]) {
        let mut bins = [nothing; BINS];
        for &triangle in order.iter() {
            let (least, most) = boxes[triangle as usize];
            let to = &mut bins[bin(triangle, axis)];
            *to = with(*to, (1, least, most));
        }
        let mut after = [nothing; BINS + 1];
        for at in (0..BINS).rev() {
            after[at] = with(after[at + 1], bins[at]);
        }
        let mut before = nothing;
        for at in 1..BINS {
            before = with(before, bins[at - 1]);
            if before.0 == 0 || after[at].0 == 0 {
                continue;
            }
            let cost = cost(before) + cost(after[at]);
            if best.is_none_or(|(least, _, _)| cost < least) {
                best = Some((cost, axis, at));
            }
        }
    }
    if let Some((_, axis, at)) = best {
        let (first, second): (Vec<u32>, Vec<u32>) =
            (order.iter()).partition(|&&triangle| bin(triangle, axis) < at);
        order[..first.len()].copy_from_slice(&first);
        order[first.len()..].copy_from_slice(&second);
        return first.len();
    }
    // Halved across the axis the triangles' middles spread furthest along.
    let axis = (0..3)
        .max_by(|&a, &b| {
            (high[a] - low[a])
                .total_cmp(&(high[b] - low[b]))
                .then(b.cmp(&a))
        })
        .unwrap_or(0);
    let half = order.len() / 2;
    order.select_nth_unstable_by(half, |&a, &b| {
        key(a, axis).total_cmp(&key(b, axis)).then(a.cmp(&b))
    });
    half
}

/// Makes the node of `order` (the triangles from `from` on in the tree's
/// order) and all beneath it at the end of `nodes`, the first child
/// straight after its parent and then the second's; gives its place.
fn grow(
    nodes: &mut Vec<Node>,
    order: &mut [u32],
    from: usize,
    boxes: &[([f64; 3], [f64; 3])],
    side_by_side: usize,
    depth: usize,
) -> usize {
    let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for &triangle in order.iter() {
        let (least, most) = boxes[triangle as usize];
        for axis in 0..3 {
            min[axis] = min[axis].min(least[axis]);
            max[axis] = max[axis].max(most[axis]);
            let middle = least[axis] + most[axis];
            low[axis] = low[axis].min(middle);
            high[axis] = high[axis].max(middle);
        }
    }
    let here = nodes.len();
    nodes.push(Node {
        min,
        max,
        at: from as u32,
        count: order.len() as u32,
    });
    if order.len() <= LEAF {
        return here;
    }
    let half = parted(order, boxes, low, high, depth);
    let large = order.len() > side_by_side;
    let (first, second) = order.split_at_mut(half);
    let second = if large {
        // Each half in a list of its own, its places counted from its
        // own start, then put after the parent with them moved on.
        let (mut made_first, mut made_second) = rayon::join(
            || {
                let mut made = Vec::new();
                grow(&mut made, first, from, boxes, side_by_side, depth + 1);
                made
            },
            || {
                let mut made = Vec::new();
                grow(
                    &mut made,
                    second,
                    from + half,
                    boxes,
                    side_by_side,
                    depth + 1,
                );
                made
            },
        );
        let moved = |made: &mut Vec<Node>, by: usize| {
            for node in made.iter_mut().filter(|node| node.count == 0) {
                node.at += by as u32;
            }
        };
        moved(&mut made_first, nodes.len());
        nodes.append(&mut made_first);
        let second = nodes.len();
        moved(&mut made_second, second);
        nodes.append(&mut made_second);
        second
    } else {
        grow(nodes, first, from, boxes, side_by_side, depth + 1);
        grow(nodes, second, from + half, boxes, side_by_side, depth + 1)
    };
    nodes[here].at = second as u32;
    nodes[here].count = 0;
    here
}

/// What the reference's tree goes by of each triangle: the box round it and its
/// middle, in single precision as the reference has them.
#[derive(Clone, Copy)]
pub(crate) struct Boxed {
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
    middle: [f32; 3],
}

/// Puts the `k`th of `order` along an axis where sorting would, with none
/// further along before it and none less far after it (`partition_input`:
/// quick select with the middle one of three for a pivot).
pub fn partition(order: &mut [u32], k: usize, along: impl Fn(u32) -> f32) {
    let (mut left, mut right) = (0, order.len() - 1);
    while left < right {
        let centre = usize::midpoint(left, right);
        if along(order[left]) > along(order[centre]) {
            order.swap(left, centre);
        }
        if along(order[left]) > along(order[right]) {
            order.swap(left, right);
        }
        if along(order[centre]) > along(order[right]) {
            order.swap(centre, right);
        }
        let pivot = along(order[centre]);
        if right <= left + 2 {
            // These are sorted already.
            return;
        }
        let (mut i, mut j) = (left, right - 1);
        order.swap(centre, j);
        loop {
            i += 1;
            while along(order[i]) < pivot {
                i += 1;
            }
            j -= 1;
            while along(order[j]) > pivot && i < j {
                j -= 1;
            }
            if i >= j {
                break;
            }
            order.swap(i, j);
        }
        order.swap(i, right - 1);
        match k.cmp(&i) {
            std::cmp::Ordering::Less => right = i - 1,
            std::cmp::Ordering::Equal => return,
            std::cmp::Ordering::Greater => left = i + 1,
        }
    }
}

/// Puts triangles in the order of the reference's tree
/// (`build_recursive`).
pub(crate) fn arrange(order: &mut [u32], boxes: &[Boxed], side_by_side: usize) {
    if order.len() < 2 {
        return;
    }
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for &triangle in order.iter() {
        let boxed = &boxes[triangle as usize];
        for axis in 0..3 {
            min[axis] = min[axis].min(boxed.min[axis]);
            max[axis] = max[axis].max(boxed.max[axis]);
        }
    }
    // Halved across the box's longest side, the first of those as long.
    let mut axis = 0;
    for other in 1..3 {
        if max[other] - min[other] > max[axis] - min[axis] {
            axis = other;
        }
    }
    let last = (order.len() - 1) / 2;
    partition(order, last, |triangle| {
        boxes[triangle as usize].middle[axis]
    });
    let large = order.len() > side_by_side;
    let (first, second) = order.split_at_mut(last + 1);
    if large {
        rayon::join(
            || arrange(first, boxes, side_by_side),
            || arrange(second, boxes, side_by_side),
        );
    } else {
        arrange(first, boxes, side_by_side);
        arrange(second, boxes, side_by_side);
    }
}

/// What the reference's tree goes by of each triangle of a mesh.
pub(crate) fn boxes_of(mesh: &Triangles) -> Vec<Boxed> {
    (mesh.indices.iter())
        .map(|triangle| {
            let [a, b, c] = triangle.map(|vertex| mesh.vertices[vertex as usize]);
            let each = |of: &dyn Fn(usize) -> f32| [of(0), of(1), of(2)];
            Boxed {
                min: each(&|axis| a[axis].min(b[axis]).min(c[axis])),
                max: each(&|axis| a[axis].max(b[axis]).max(c[axis])),
                middle: each(&|axis| (1.0f32 / 3.0) * (a[axis] + b[axis] + c[axis])),
            }
        })
        .collect()
}

/// Which each triangle of a mesh is in the reference's tree.
fn ranks(mesh: &Triangles, side_by_side: usize) -> Vec<u32> {
    let boxes = boxes_of(mesh);
    let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
    arrange(&mut order, &boxes, side_by_side);
    let mut rank = vec![0; order.len()];
    for (at, &triangle) in order.iter().enumerate() {
        rank[triangle as usize] = at as u32;
    }
    rank
}

impl Bvh {
    pub fn new(mesh: &Triangles) -> Self {
        Self::made(mesh, SIDE_BY_SIDE)
    }

    fn made(mesh: &Triangles, side_by_side: usize) -> Self {
        let count = mesh.indices.len();
        let mut bvh = Self {
            nodes: Vec::with_capacity(count / 2 + 1),
            order: (0..count as u32).collect(),
            corners: Vec::new(),
            rank: Vec::new(),
        };
        if count == 0 {
            return bvh;
        }
        let boxes: Vec<([f64; 3], [f64; 3])> = (0..count as u32)
            .map(|triangle| {
                let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
                for which in 0..3 {
                    let at = corner(mesh, triangle, which);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(at[axis]);
                        max[axis] = max[axis].max(at[axis]);
                    }
                }
                (min, max)
            })
            .collect();
        let mut order = std::mem::take(&mut bvh.order);
        grow(&mut bvh.nodes, &mut order, 0, &boxes, side_by_side, 0);
        bvh.corners = order
            .iter()
            .map(|&triangle| [0, 1, 2].map(|which| corner(mesh, triangle, which)))
            .collect();
        bvh.order = order;
        bvh.rank = ranks(mesh, side_by_side);
        bvh
    }

    /// Where a ray comes into a box, if it does before `far` and does not
    /// have it all behind it (`ray_box_intersect_invdir`).
    fn entered(node: &Node, origin: [f64; 3], inverse: [f64; 3], far: f64) -> Option<f64> {
        let (mut nearest, mut furthest) = (f64::NEG_INFINITY, f64::INFINITY);
        for axis in 0..3 {
            let (low, high) = if inverse[axis] < 0.0 {
                (node.max[axis], node.min[axis])
            } else {
                (node.min[axis], node.max[axis])
            };
            // A ray along a face of the box gives 0 times infinity,
            // which is no number: such a face rules nothing out, as `max`
            // and `min` give the other one then.
            nearest = nearest.max((low - origin[axis]) * inverse[axis]);
            furthest = furthest.min((high - origin[axis]) * inverse[axis]);
        }
        (nearest <= furthest && nearest < far && furthest > 0.0).then_some(nearest)
    }

    /// Every triangle a ray meets ahead of its origin, as they are come
    /// upon: `found` is given each and says how far to look from then on.
    /// Of two boxes the one the ray comes into first is looked in first,
    /// so that what it meets there rules out most of the other.
    fn each_hit(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        reach: f64,
        mut found: impl FnMut(Hit) -> f64,
    ) {
        let inverse = direction.map(|d| 1.0 / d);
        let mut far = reach;
        let entered = |at: usize, far: f64| {
            let node = self.nodes.get(at)?;
            Self::entered(node, origin, inverse, far).map(|nearest| (at, nearest))
        };
        // No deeper than the tree, see `PARTED`.
        let mut stack = [(0usize, 0.0f64); 64];
        let mut held = 0;
        let mut next = entered(0, far);
        loop {
            let Some((at, _)) = next else {
                // What is left was put by when less was known.
                if held == 0 {
                    return;
                }
                held -= 1;
                next = Some(stack[held]).filter(|(_, nearest)| *nearest < far);
                continue;
            };
            let node = &self.nodes[at];
            if node.count == 0 {
                next = match (entered(at + 1, far), entered(node.at as usize, far)) {
                    (Some(first), Some(second)) => {
                        let (near, other) = if second.1 < first.1 {
                            (second, first)
                        } else {
                            (first, second)
                        };
                        stack[held] = other;
                        held += 1;
                        Some(near)
                    }
                    (first, second) => first.or(second),
                };
                continue;
            }
            let from = node.at as usize;
            let to = from + node.count as usize;
            for (&triangle, &corners) in self.order[from..to].iter().zip(&self.corners[from..to]) {
                if let Some(t) =
                    intersect(origin, direction, corners).filter(|t| *t > 0.0 && *t <= reach)
                {
                    far = found(Hit {
                        triangle,
                        t: t as f32,
                    });
                }
            }
            next = None;
        }
    }

    /// The first triangle a ray meets ahead of its origin
    /// (`intersect_ray_first_hit`); of two at the very same distance,
    /// the one that comes first in the reference's tree.
    pub fn first_hit(
        &self,
        mesh: &Triangles,
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> Option<Hit> {
        self.first_hit_within(mesh, origin, direction, f64::INFINITY)
    }

    /// [`Self::first_hit`], if it is no further along the ray than
    /// `reach`: no box beyond that is looked in.
    pub fn first_hit_within(
        &self,
        _mesh: &Triangles,
        origin: [f64; 3],
        direction: [f64; 3],
        reach: f64,
    ) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        self.each_hit(origin, direction, reach, |hit| {
            if best.is_none_or(|kept| {
                hit.t < kept.t
                    || (hit.t == kept.t
                        && self.rank[hit.triangle as usize] < self.rank[kept.triangle as usize])
            }) {
                best = Some(hit);
            }
            // Nothing further than the nearest so far need be tried; a
            // box as far to single precision is, for the tie.
            best.map_or(f64::INFINITY, |kept| f64::from(kept.t.next_up()))
        });
        best
    }

    /// The triangle nearest a point, if one is within `reach` of it,
    /// with the nearest place on it and the square of the distance; of
    /// two as near, the one of the lower number (AABBTreeIndirect.hpp
    /// `squared_distance_to_indexed_primitives_recursive`).
    pub fn closest_within(
        &self,
        _mesh: &Triangles,
        point: [f64; 3],
        reach: f64,
    ) -> Option<(u32, [f64; 3], f64)> {
        if self.nodes.is_empty() {
            return None;
        }
        let box_distance = |node: &Node| {
            (0..3)
                .map(|axis| {
                    let away = (node.min[axis] - point[axis])
                        .max(point[axis] - node.max[axis])
                        .max(0.0);
                    away * away
                })
                .sum::<f64>()
        };
        let mut nearest = reach * reach;
        let mut best: Option<(u32, [f64; 3], f64)> = None;
        let mut stack = [0usize; 64];
        let mut held = 1;
        while held > 0 {
            held -= 1;
            let at = stack[held];
            let node = &self.nodes[at];
            if box_distance(node) > nearest {
                continue;
            }
            if node.count == 0 {
                // The nearer child is looked in first.
                let (first, second) = (at + 1, node.at as usize);
                let (near, far) =
                    if box_distance(&self.nodes[first]) <= box_distance(&self.nodes[second]) {
                        (first, second)
                    } else {
                        (second, first)
                    };
                stack[held] = far;
                stack[held + 1] = near;
                held += 2;
                continue;
            }
            let from = node.at as usize;
            let to = from + node.count as usize;
            for (&triangle, &corners) in self.order[from..to].iter().zip(&self.corners[from..to]) {
                let on = closest_on_triangle(point, corners);
                let away = sub(on, point);
                let distance = dot(away, away);
                let better = match best {
                    None => distance <= nearest,
                    Some((kept, _, kept_distance)) => {
                        distance < kept_distance || (distance == kept_distance && triangle < kept)
                    }
                };
                if better {
                    best = Some((triangle, on, distance));
                    nearest = distance;
                }
            }
        }
        best
    }

    /// Whether any triangle is within `reach` of a point: what
    /// [`Self::closest_within`] finds something for, without looking on
    /// for the nearest once one is found.
    pub fn any_within(&self, point: [f64; 3], reach: f64) -> bool {
        let square = reach * reach;
        let box_distance = |node: &Node| {
            (0..3)
                .map(|axis| {
                    let away = (node.min[axis] - point[axis])
                        .max(point[axis] - node.max[axis])
                        .max(0.0);
                    away * away
                })
                .sum::<f64>()
        };
        let mut stack = [0usize; 64];
        let mut held = usize::from(!self.nodes.is_empty());
        while held > 0 {
            held -= 1;
            let at = stack[held];
            let node = &self.nodes[at];
            if box_distance(node) > square {
                continue;
            }
            if node.count == 0 {
                stack[held] = node.at as usize;
                stack[held + 1] = at + 1;
                held += 2;
                continue;
            }
            let from = node.at as usize;
            for &corners in &self.corners[from..from + node.count as usize] {
                let away = sub(closest_on_triangle(point, corners), point);
                if dot(away, away) <= square {
                    return true;
                }
            }
        }
        false
    }

    /// Every triangle a ray meets ahead of its origin, nearest first
    /// (`intersect_ray_all_hits`).
    pub fn all_hits(&self, _mesh: &Triangles, origin: [f64; 3], direction: [f64; 3]) -> Vec<Hit> {
        let mut hits = Vec::new();
        self.each_hit(origin, direction, f64::INFINITY, |hit| {
            hits.push(hit);
            f64::INFINITY
        });
        hits.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.triangle.cmp(&b.triangle)));
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of little tilted squares, `n` by `n`, two triangles each.
    fn tiles(n: usize) -> Triangles {
        let mut mesh = Triangles::default();
        for i in 0..n {
            for j in 0..n {
                let (x, y) = (i as f32, j as f32);
                let z = ((i * 7 + j * 3) % 11) as f32 * 0.1;
                let at = mesh.vertices.len() as u32;
                mesh.vertices.extend([
                    [x, y, z],
                    [x + 1.0, y, z + 0.2],
                    [x + 1.0, y + 1.0, z],
                    [x, y + 1.0, z + 0.1],
                ]);
                mesh.indices
                    .extend([[at, at + 1, at + 2], [at, at + 2, at + 3]]);
            }
        }
        mesh
    }

    #[test]
    fn halves_made_side_by_side_make_the_same_tree() {
        let mesh = tiles(120);
        assert!(mesh.indices.len() > 4 * SIDE_BY_SIDE / 2);
        let alone = Bvh::made(&mesh, usize::MAX);
        let together = Bvh::new(&mesh);
        assert_eq!(alone.nodes, together.nodes);
        assert_eq!(alone.order, together.order);
        assert_eq!(alone.rank, together.rank);
        // And a ray finds what it found, and nothing past its reach.
        let hit = together.first_hit(&mesh, [10.5, 20.5, -1.0], [0.0, 0.0, 1.0]);
        assert_eq!(
            hit,
            alone.first_hit(&mesh, [10.5, 20.5, -1.0], [0.0, 0.0, 1.0])
        );
        let t = f64::from(hit.unwrap().t);
        assert_eq!(
            together.first_hit_within(&mesh, [10.5, 20.5, -1.0], [0.0, 0.0, 1.0], t + 1e-3),
            hit
        );
        assert_eq!(
            together.first_hit_within(&mesh, [10.5, 20.5, -1.0], [0.0, 0.0, 1.0], t - 1e-3),
            None
        );
    }

    #[test]
    fn of_two_faces_met_at_once_the_first_in_the_tree_counts() {
        // Two boxes face to face at x = 0, the wider given first: a ray
        // from one into the other meets both faces at the same distance.
        let mut mesh = Triangles::default();
        for (low, high) in [(-20.0, 0.0), (0.0, 14.0)] {
            let at = mesh.vertices.len() as u32;
            let block = crate::tests::block([low, -8.0, 10.0], [high, 8.0, 12.0]);
            mesh.vertices.extend(block.vertices);
            mesh.indices
                .extend(block.indices.iter().map(|face| face.map(|v| v + at)));
        }
        let bvh = Bvh::new(&mesh);
        for (origin, direction) in [([-1.0, 1.0, 11.0], 1.0), ([1.0, 1.0, 11.0], -1.0)] {
            let ray = [direction, 0.0, 0.0];
            let met: Vec<u32> = (bvh.all_hits(&mesh, origin, ray).iter())
                .filter(|hit| hit.t == 1.0)
                .map(|hit| hit.triangle)
                .collect();
            assert_eq!(met.len(), 2);
            let first = (met.iter().copied())
                .min_by_key(|&at| bvh.rank[at as usize])
                .unwrap();
            assert_eq!(bvh.first_hit(&mesh, origin, ray).unwrap().triangle, first);
        }
        // The order is that of halves along the longest side, each half
        // sorted no further than its middle one.
        let along = [5.0f32, 1.0, 4.0, 1.0, 3.0, 9.0, 2.0];
        let mut order: Vec<u32> = (0..7).collect();
        partition(&mut order, 3, |at| along[at as usize]);
        let kth = along[order[3] as usize];
        assert_eq!(kth, 3.0);
        assert!(order[..3].iter().all(|&at| along[at as usize] <= kth));
        assert!(order[4..].iter().all(|&at| along[at as usize] >= kth));
    }

    /// What a ray meets first is what trying every triangle finds, of two
    /// at once the first in the reference's tree, whichever box it was
    /// looked for in first.
    #[test]
    fn a_ray_finds_what_trying_every_triangle_finds() {
        // And small boxes in a stack, face to face with those above, below
        // and beside them: a slanting ray comes to both faces at once, give
        // or take the last places of a double.
        let mut stack = Triangles::default();
        for (x, y, z) in (0..216).map(|at| (at % 6, at / 6 % 6, at / 36)) {
            let at = stack.vertices.len() as u32;
            let low = [x, y, z].map(|c| 2.1 * c as f32);
            let block = crate::tests::block(low, low.map(|c| c + 2.1));
            stack.vertices.extend(block.vertices);
            stack
                .indices
                .extend(block.indices.iter().map(|face| face.map(|v| v + at)));
        }
        for mesh in [tiles(12), stack] {
            finds_what_trying_every_triangle_finds(&mesh);
        }
    }

    fn finds_what_trying_every_triangle_finds(mesh: &Triangles) {
        let bvh = Bvh::new(mesh);
        let mut met = 0;
        for at in 0..4000u32 {
            let part = |by: u32, of: u32| f64::from(at.wrapping_mul(by) % of) / f64::from(of);
            // Some straight down on corners and edges, where several are
            // met at once, and the rest from all sides.
            let (origin, direction) = if at % 4 == 0 {
                let [x, y] = [7, 5].map(|by| (part(by, 24) * 24.0).floor() / 2.0);
                ([x, y, 5.0], [0.0, 0.0, -1.0])
            } else {
                let to = [part(37, 101) * 12.0, part(53, 103) * 12.0, 0.5];
                let origin = [
                    part(71, 107) * 12.0,
                    part(89, 109) * 12.0,
                    part(97, 113) * 4.0 - 1.0,
                ];
                (origin, sub(to, origin))
            };
            let looked_for = (0..mesh.indices.len() as u32)
                .filter_map(|triangle| {
                    let corners = [0, 1, 2].map(|which| corner(mesh, triangle, which));
                    let t = intersect(origin, direction, corners).filter(|t| *t > 0.0)?;
                    Some((t as f32, bvh.rank[triangle as usize], triangle))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let hit = bvh.first_hit(mesh, origin, direction);
            assert_eq!(
                hit.map(|hit| (hit.t, hit.triangle)),
                looked_for.map(|(t, _, triangle)| (t, triangle)),
                "{origin:?} {direction:?}"
            );
            met += usize::from(hit.is_some());
        }
        assert!(met > 2000, "{met}");
    }

    /// Triangles each half as far along as the one before are parted from
    /// the rest one by one, and still the tree is no deeper than its walks
    /// have room for.
    #[test]
    fn a_lopsided_mesh_makes_no_deeper_a_tree_than_is_walked() {
        let mut mesh = Triangles::default();
        for at in 0..120i32 {
            let x = 2.0f32.powi(60 - at);
            let first = mesh.vertices.len() as u32;
            (mesh.vertices).extend([[x, 0.0, 0.0], [x * 1.1, 0.0, 0.0], [x, x * 0.1, 0.0]]);
            mesh.indices.push([first, first + 1, first + 2]);
        }
        let bvh = Bvh::new(&mesh);
        fn depth(nodes: &[Node], at: usize) -> usize {
            if nodes[at].count > 0 {
                return 1;
            }
            1 + depth(nodes, at + 1).max(depth(nodes, nodes[at].at as usize))
        }
        let deep = depth(&bvh.nodes, 0);
        assert!((PARTED..=PARTED + 8).contains(&deep), "{deep}");
        for (triangle, corners) in mesh.indices.iter().enumerate() {
            let [x, y, _] = mesh.vertices[corners[0] as usize].map(f64::from);
            let (x, y) = (x * 1.01, y + x * 0.01);
            let hit = bvh.first_hit(&mesh, [x, y, 1.0], [0.0, 0.0, -1.0]);
            let small = x < 0.01;
            assert!(
                small || hit.unwrap().triangle == triangle as u32,
                "{triangle}"
            );
        }
    }
}
