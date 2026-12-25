//! What of a mesh is seen from a place, as paint: "Project only on
//! visible" and the projection frame of "Texture displacement"
//! (GLGizmoTextureDisplacement.cpp `select_visible_faces`).
//!
//! A triangle is seen when it faces the eye and nothing is between the eye
//! and its middle. Through a window it is the middle of what of it is in
//! the window, and it is painted there alone, cut fine along the border:
//! the reference takes whole triangles by their middles, so of the two
//! that make a box's side a window on the side's middle paints none.

use rayon::prelude::*;

use super::code::{Node, split_corners, write};
use crate::Mesh;

type Point = [f64; 3];

/// Nearer than this to the eye's own plane nothing has a place in the
/// window (`project_uv_projective`).
const LEAST_DEPTH: f64 = 1e-6;
/// The border is cut to this share of the window.
const FINE: f64 = 1.0 / 256.0;
/// How often a triangle is cut in four at most.
const MOST_CUTS: u32 = 14;

/// How a mesh is looked at, in the mesh's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub eye: Point,
    /// Without perspective, the way all lines of sight go.
    pub ahead: Option<Point>,
    /// What is looked through: the first two rows by the third, each times
    /// (x, y, z, 1), are how far a point is across and down the window, 0
    /// to 1 inside it (`view_project_matrix`).
    pub window: Option<[[f64; 4]; 3]>,
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn middle([a, b, c]: [Point; 3]) -> Point {
    std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0)
}

/// How far a point is inside each of the window's four sides and before
/// the eye, below zero outside. Each is linear in the point.
fn inside(window: &[[f64; 4]; 3], at: Point) -> [f64; 5] {
    let [u, v, w] = window.map(|row| dot([row[0], row[1], row[2]], at) + row[3]);
    [u, w - u, v, w - v, w - LEAST_DEPTH]
}

/// The middle of what of a triangle is in the window; none when nothing is.
fn middle_in(window: &[[f64; 4]; 3], corners: [Point; 3]) -> Option<Point> {
    let mut ring: Vec<(Point, [f64; 5])> = corners
        .iter()
        .map(|at| (*at, inside(window, *at)))
        .collect();
    for side in 0..5 {
        let mut next = Vec::with_capacity(ring.len() + 1);
        for (k, (at, held)) in ring.iter().enumerate() {
            let (to, other) = &ring[(k + 1) % ring.len()];
            if held[side] >= 0.0 {
                next.push((*at, *held));
            }
            if (held[side] >= 0.0) != (other[side] >= 0.0) {
                let t = held[side] / (held[side] - other[side]);
                next.push((
                    std::array::from_fn(|k| at[k] + t * (to[k] - at[k])),
                    std::array::from_fn(|k| held[k] + t * (other[k] - held[k])),
                ));
            }
        }
        ring = next;
        if ring.len() < 3 {
            return None;
        }
    }
    let (mut sum, mut whole) = ([0.0; 3], 0.0);
    for pair in ring[1..].windows(2) {
        let piece = [ring[0].0, pair[0].0, pair[1].0];
        let across = cross(sub(piece[1], piece[0]), sub(piece[2], piece[0]));
        let area = dot(across, across).sqrt();
        let at = middle(piece);
        sum = std::array::from_fn(|k| sum[k] + area * at[k]);
        whole += area;
    }
    (whole > 0.0).then(|| sum.map(|c| c / whole))
}

/// Adds what of a triangle is in the window to `out`, as a code stores it.
fn cut(corners: [[f32; 3]; 3], window: &[[f64; 4]; 3], cuts: u32, out: &mut Vec<Node>) {
    let own = corners.map(|at| at.map(f64::from));
    let held = own.map(|at| inside(window, at));
    if held.iter().flatten().all(|by| *by >= 0.0) {
        out.push(Node::Leaf(1));
        return;
    }
    if (0..5).any(|side| held.iter().all(|by| by[side] <= 0.0)) {
        out.push(Node::Leaf(0));
        return;
    }
    let small = held.iter().all(|by| by[4] > 0.0) && {
        // The third row is the first two sides together.
        let places = held.map(|by| [by[0], by[2]].map(|c| c / (by[0] + by[1])));
        (0..2).all(|k| {
            let of = places.map(|at| at[k]);
            of.iter().copied().fold(f64::MIN, f64::max)
                - of.iter().copied().fold(f64::MAX, f64::min)
                <= FINE
        })
    };
    if small || cuts == 0 {
        let is_in = inside(window, middle(own)).iter().all(|by| *by >= 0.0);
        out.push(Node::Leaf(u8::from(is_in)));
        return;
    }
    let start = out.len();
    out.push(Node::Split {
        sides: 3,
        special: 0,
    });
    for child in split_corners(corners, 3, 0).into_iter().rev() {
        cut(child, window, cuts - 1, out);
    }
    // Four alike are one.
    if let [
        _,
        Node::Leaf(a),
        Node::Leaf(b),
        Node::Leaf(c),
        Node::Leaf(d),
    ] = out[start..]
        && a == b
        && b == c
        && c == d
    {
        out.truncate(start);
        out.push(Node::Leaf(a));
    }
}

/// The triangles that are seen, each with its code, painted 1. `clear`
/// tells whether nothing is between a point of the mesh and the eye.
pub fn seen(
    mesh: &Mesh,
    look: &Look,
    clear: &(dyn Fn(Point) -> bool + Sync),
) -> Vec<(u32, String)> {
    (0..mesh.triangles.len())
        .into_par_iter()
        .filter_map(|triangle| {
            let corners = mesh.triangle(triangle);
            let own = corners.map(|at| at.map(f64::from));
            let out = cross(sub(own[1], own[0]), sub(own[2], own[0]));
            // One with no area faces nowhere. The way from the eye is on
            // the same side for all of a plane.
            let ahead = look.ahead.unwrap_or_else(|| sub(own[0], look.eye));
            if dot(out, ahead) >= 0.0 {
                return None;
            }
            let at = match &look.window {
                Some(window) => middle_in(window, own)?,
                None => middle(own),
            };
            if !clear(at) {
                return None;
            }
            let mut nodes = Vec::new();
            match &look.window {
                Some(window) => cut(corners, window, MOST_CUTS, &mut nodes),
                None => nodes.push(Node::Leaf(1)),
            }
            (nodes != [Node::Leaf(0)]).then(|| (triangle as u32, write(&nodes)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raycast::Tree;
    use crate::selector::code::pieces;

    /// Boxes, each from its low to its high corner.
    fn boxes(list: &[[Point; 2]]) -> Mesh {
        let mut mesh = Mesh::default();
        for [low, high] in list {
            let first = mesh.vertices.len() as u32;
            for k in 0..8 {
                let at: Point = std::array::from_fn(|axis| {
                    if k >> axis & 1 == 1 {
                        high[axis]
                    } else {
                        low[axis]
                    }
                });
                mesh.vertices.push(at.map(|c| c as f32));
            }
            for [a, b, c, d] in [
                [0, 2, 3, 1],
                [4, 5, 7, 6],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 4, 6, 2],
                [1, 3, 7, 5],
            ] {
                mesh.triangles.push([first + a, first + b, first + c]);
                mesh.triangles.push([first + a, first + c, first + d]);
            }
        }
        mesh
    }

    /// The area painted, by the way it faces.
    fn painted(mesh: &Mesh, look: &Look) -> Vec<(Point, f64)> {
        let tree = Tree::new(mesh);
        let clear = |at: Point| match look.ahead {
            Some(ahead) => {
                let back = ahead.map(|c| -c);
                tree.hit(at, back, (1e-6, f64::INFINITY), &|_| true)
                    .is_none()
            }
            None => tree
                .hit(at, sub(look.eye, at), (1e-6, 1.0), &|_| true)
                .is_none(),
        };
        let mut found: Vec<(Point, f64)> = Vec::new();
        for (triangle, code) in seen(mesh, look, &clear) {
            for (piece, state) in pieces(&code, mesh.triangle(triangle as usize)).unwrap() {
                let [a, b, c] = piece.map(|at| at.map(f64::from));
                let across = cross(sub(b, a), sub(c, a));
                let twice = dot(across, across).sqrt();
                if state == 0 || twice == 0.0 {
                    continue;
                }
                let way = across.map(|c| (c / twice).round() + 0.0);
                match found.iter_mut().find(|(known, _)| *known == way) {
                    Some((_, area)) => *area += twice / 2.0,
                    None => found.push((way, twice / 2.0)),
                }
            }
        }
        found.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        found
    }

    const FRONT: Point = [0.0, -1.0, 0.0];

    #[test]
    fn what_faces_the_eye_and_is_not_hidden_is_seen() {
        // From the front and above: the front and the top of a box 20 mm
        // wide, 10 deep and 30 high.
        let look = Look {
            eye: [10.0, -200.0, 100.0],
            ahead: None,
            window: None,
        };
        let one = boxes(&[[[0.0; 3], [20.0, 10.0, 30.0]]]);
        let up = [0.0, 0.0, 1.0];
        assert_eq!(painted(&one, &look), [(FRONT, 600.0), (up, 200.0)]);
        // A wall before it hides both (the line to the middle of the top is
        // 37.6 mm high where it passes); the wall's own are seen.
        let two = boxes(&[
            [[0.0; 3], [20.0, 10.0, 30.0]],
            [[-20.0, -20.0, 0.0], [40.0, -18.0, 40.0]],
        ]);
        assert_eq!(painted(&two, &look), [(FRONT, 2400.0), (up, 120.0)]);
        // Without perspective from the front, the top is on edge.
        let flat = Look {
            ahead: Some([0.0, 1.0, 0.0]),
            ..look
        };
        assert_eq!(painted(&one, &flat), [(FRONT, 600.0)]);
        assert_eq!(painted(&two, &flat), [(FRONT, 2400.0)]);
    }

    #[test]
    fn a_window_is_painted_to_its_border() {
        let one = boxes(&[[[0.0; 3], [20.0, 10.0, 30.0]]]);
        // A window from 5 to 13 mm across and from 21 mm down to 9, on the
        // front: it holds the middle of neither of its two triangles alone.
        let window = [
            [1.0 / 8.0, 0.0, 0.0, -5.0 / 8.0],
            [0.0, 0.0, -1.0 / 12.0, 21.0 / 12.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let flat = Look {
            eye: [10.0, -200.0, 15.0],
            ahead: Some([0.0, 1.0, 0.0]),
            window: Some(window),
        };
        let [(way, area)] = painted(&one, &flat)[..] else {
            panic!("the front alone");
        };
        assert_eq!(way, FRONT);
        assert!((area - 96.0).abs() < 1.0, "{area} for 96");
        // The same with perspective: a point is as far across as it is
        // before the eye at 200 mm, so the window holds on the front what
        // it held there, and more of what is behind.
        let deep = 200.0;
        let near = Look {
            ahead: None,
            window: Some([
                [1.0 / 8.0, 5.0 / 8.0 / deep, 0.0, -10.0 / 8.0 + 5.0 / 8.0],
                [0.0, 0.5 / deep, -1.0 / 12.0, 15.0 / 12.0 + 0.5],
                [0.0, 1.0 / deep, 0.0, 1.0],
            ]),
            ..flat
        };
        let [(way, area)] = painted(&one, &near)[..] else {
            panic!("the front alone");
        };
        assert_eq!(way, FRONT);
        assert!((area - 96.0).abs() < 1.0, "{area} for 96");
        // Behind the eye nothing is in the window.
        let behind = Look {
            eye: [10.0, 200.0, 15.0],
            ahead: Some([0.0, 1.0, 0.0]),
            window: Some(near.window.unwrap().map(|row| row.map(|c| -c))),
        };
        assert_eq!(painted(&one, &behind), []);
    }
}
