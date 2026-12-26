//! The place on a mesh nearest a point, as the reference finds it: a port of
//! the tree it keeps a mesh's triangles in and of its search in that
//! (AABBTreeIndirect.hpp `Tree::build_recursive`,
//! `squared_distance_to_indexed_primitives_recursive`), in its precision.
//!
//! [`crate::Bvh`] finds the same distance with less work. But a point beyond
//! the edge of a part is as near one of the two faces that meet there as the
//! other, and which of them it is given says whether that part's surface
//! faces it: only the reference's own order of looking tells.

use crate::{
    Triangles,
    bvh::{Boxed, arrange, boxes_of},
    sample::{dot, sub},
};

/// Above this many triangles the halves are ordered side by side.
const SIDE_BY_SIDE: usize = 1 << 13;

/// A mesh's triangles, halved down to single ones. A node's two halves are
/// at twice its place and one or two on.
pub(crate) struct Faces {
    corners: Vec<[[f32; 3]; 3]>,
    nodes: Vec<Node>,
}

#[derive(Clone, Copy, Default)]
struct Node {
    min: [f32; 3],
    max: [f32; 3],
    /// The triangle, of a node that holds one.
    triangle: Option<u32>,
}

/// The nearest place found so far.
#[derive(Clone, Copy)]
struct Nearest {
    square: f32,
    found: Option<(u32, [f32; 3])>,
}

impl Faces {
    pub(crate) fn new(mesh: &Triangles) -> Self {
        let boxes = boxes_of(mesh);
        let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
        arrange(&mut order, &boxes, SIDE_BY_SIDE);
        let count = 2 * order.len().next_power_of_two();
        let mut nodes = vec![Node::default(); if order.is_empty() { 0 } else { count }];
        fill(&mut nodes, 0, &order, &boxes);
        let corners = (mesh.indices.iter())
            .map(|triangle| triangle.map(|vertex| mesh.vertices[vertex as usize]))
            .collect();
        Self { corners, nodes }
    }

    /// The triangle nearest a point and the nearest place on it, where that
    /// is nearer than `reach` (`PartJoints::closest_point_within`).
    pub(crate) fn closest_within(&self, point: [f32; 3], reach: f32) -> Option<(u32, [f32; 3])> {
        let mut nearest = Nearest {
            square: reach * reach,
            found: None,
        };
        if !self.nodes.is_empty() {
            self.look(0, point, &mut nearest);
        }
        nearest.found
    }

    fn look(&self, at: usize, point: [f32; 3], nearest: &mut Nearest) {
        if let Some(triangle) = self.nodes[at].triangle {
            let on = closest_on_triangle(point, self.corners[triangle as usize]);
            let away = sub(point, on);
            let square = dot(away, away);
            if square < nearest.square {
                *nearest = Nearest {
                    square,
                    found: Some((triangle, on)),
                };
            }
            return;
        }
        // First the halves whose box the point is in, then the one whose box
        // is nearer; the second of two as near.
        let halves = [2 * at + 1, 2 * at + 2];
        let mut looked = [false; 2];
        for (half, looked) in halves.into_iter().zip(&mut looked) {
            if self.nodes[half].holds(point) {
                self.look(half, point, nearest);
                *looked = true;
            }
        }
        let away = halves.map(|half| self.nodes[half].distance(point));
        let turn = if away[0] < away[1] { [0, 1] } else { [1, 0] };
        for half in turn {
            if !looked[half] && away[half] < nearest.square {
                self.look(halves[half], point, nearest);
            }
        }
    }
}

impl Node {
    fn holds(&self, point: [f32; 3]) -> bool {
        (0..3).all(|axis| self.min[axis] <= point[axis] && point[axis] <= self.max[axis])
    }

    /// How far a point is out of the box, squared
    /// (`AlignedBox::squaredExteriorDistance`).
    fn distance(&self, point: [f32; 3]) -> f32 {
        let mut square = 0.0;
        for (axis, &at) in point.iter().enumerate() {
            let out = if self.min[axis] > at {
                self.min[axis] - at
            } else if at > self.max[axis] {
                at - self.max[axis]
            } else {
                continue;
            };
            square = out.mul_add(out, square);
        }
        square
    }
}

/// Puts the triangles of `order` at `at` and below, halved as they were put
/// in order.
fn fill(nodes: &mut [Node], at: usize, order: &[u32], boxes: &[Boxed]) {
    if let [triangle] = *order {
        let Boxed { min, max, .. } = boxes[triangle as usize];
        nodes[at] = Node {
            min,
            max,
            triangle: Some(triangle),
        };
        return;
    }
    if order.is_empty() {
        return;
    }
    let (first, second) = order.split_at((order.len() - 1) / 2 + 1);
    fill(nodes, 2 * at + 1, first, boxes);
    fill(nodes, 2 * at + 2, second, boxes);
    let (a, b) = (nodes[2 * at + 1], nodes[2 * at + 2]);
    nodes[at] = Node {
        min: std::array::from_fn(|axis| a.min[axis].min(b.min[axis])),
        max: std::array::from_fn(|axis| a.max[axis].max(b.max[axis])),
        triangle: None,
    };
}

/// The place on a triangle nearest `p` (`closest_point_to_triangle`, after
/// Ericson's Real-Time Collision Detection).
fn closest_on_triangle(p: [f32; 3], [a, b, c]: [[f32; 3]; 3]) -> [f32; 3] {
    let along = |from: [f32; 3], way: [f32; 3], part: f32| {
        std::array::from_fn(|axis| from[axis] + part * way[axis])
    };
    // The difference of two products, rounded once and not twice.
    let less = |a: f32, b: f32, c: f32, d: f32| a.mul_add(b, -(c * d));
    let (ab, ac) = (sub(b, a), sub(c, a));
    let ap = sub(p, a);
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = less(d1, d4, d3, d2);
    if a != b && vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return along(a, ab, d1 / (d1 - d3));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = less(d5, d2, d1, d6);
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return along(a, ac, d2 / (d2 - d6));
    }
    let va = less(d3, d6, d5, d4);
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return along(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let share = 1.0 / (va + vb + vc);
    let (v, w) = (vb * share, vc * share);
    std::array::from_fn(|axis| a[axis] + ab[axis] * v + ac[axis] * w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_beyond_an_edge_is_given_the_references_face() {
        let block = Triangles {
            vertices: vec![
                [4.0, 3.0, 0.0],
                [4.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.0, 3.0, 0.0],
                [4.0, 3.0, 2.0],
                [0.0, 3.0, 2.0],
                [0.0, 0.0, 2.0],
                [4.0, 0.0, 2.0],
            ],
            indices: vec![
                [0, 1, 2],
                [0, 2, 3],
                [4, 5, 6],
                [4, 6, 7],
                [0, 4, 7],
                [0, 7, 1],
                [1, 7, 6],
                [1, 6, 2],
                [2, 6, 5],
                [2, 5, 3],
                [4, 0, 3],
                [4, 3, 5],
            ],
        };
        let faces = Faces::new(&block);
        // Each point with the triangle and the place the reference's tree
        // gives it at 6ebfe26d14 (AABBTreeIndirect.hpp). All but the first
        // lie off an edge or a corner, as near one face as the next.
        for (point, triangle, place) in [
            ([4.1, 1.0, 1.0], 5, [4.0, 1.0, 1.0]),
            ([4.1, 3.1, 1.0], 4, [4.0, 3.0, 1.0]),
            ([4.1, 3.1, 2.1], 4, [4.0, 3.0, 2.0]),
            ([-0.1, -0.1, 0.5], 7, [0.0, 0.0, 0.5]),
            ([2.0, -0.1, 2.1], 3, [2.0, 0.0, 2.0]),
            ([-0.1, 3.1, 1.9], 11, [0.0, 3.0, 1.9]),
            ([4.1, -0.1, 1.0], 5, [4.0, 0.0, 1.0]),
        ] {
            let (found, at) = faces.closest_within(point, 1.0).unwrap();
            assert_eq!(found, triangle, "{point:?}");
            for axis in 0..3 {
                assert!((at[axis] - place[axis]).abs() < 1e-6, "{point:?} {at:?}");
            }
        }
        // Nothing within reach.
        assert!(faces.closest_within([4.1, 1.0, 1.0], 0.05).is_none());
    }
}
