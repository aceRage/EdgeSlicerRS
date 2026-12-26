//! Which of a model's top is gentle enough to be curved
//! (`curved_tops_candidate_surfaces` of the reference's CurvedTops.cpp).
//!
//! The edge of such a surface is where the model reaches the steepest
//! angle allowed. The slope is taken at each corner of its triangles, from
//! those round it that make one surface with the triangle, and runs evenly
//! between; each triangle is cut where it reaches the angle. So the edge
//! runs smoothly over the triangles, not along their sides.

use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, Point2, Polygon, scaled};
use edge_mesh::Mesh;
use edge_mesh::raycast::Tree;

/// Triangles that meet at more than this make an edge, not one surface.
const CREASE: f64 = 30.0;
/// How much steeper than the limit a triangle may be that still gives the
/// part of it on the gentle side of the line, in degrees.
pub(super) const EDGE_TOLERANCE: f64 = 2.0;
/// What is narrower than twice this goes, and how far simplifying may move
/// the edge, in mm.
const OPENING: f64 = 0.2;
const SIMPLIFY: f64 = 0.05;

/// The part of one triangle that is gentle enough.
#[derive(Clone, Debug)]
pub(super) struct Facet {
    pub low: f64,
    pub high: f64,
    /// A point inside it.
    pub probe: Point2,
    /// The triangle's own slope, in degrees.
    pub slope: f64,
}

/// What of the top is gentle enough: by triangles, and their outlines.
#[derive(Clone, Debug, Default)]
pub(super) struct Gentle {
    pub facets: Vec<Facet>,
    pub pieces: Vec<ExPolygon>,
}

/// The model as it stands on the bed, for asking how high it is.
pub(super) struct Model<'a> {
    pub mesh: &'a Mesh,
    tree: Tree,
    /// From where rays are cast down.
    over: f64,
}

type Vector = [f64; 3];

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: Vector, b: Vector, times: f64) -> Vector {
    [0, 1, 2].map(|c| a[c] + b[c] * times)
}

impl<'a> Model<'a> {
    pub fn new(mesh: &'a Mesh) -> Self {
        let highest = mesh.vertices.iter().map(|v| f64::from(v[2]));
        Model {
            mesh,
            tree: Tree::new(mesh),
            over: highest.fold(f64::NEG_INFINITY, f64::max) + 5.0,
        }
    }

    /// How high the top is over a point; none beside the model.
    pub fn height(&self, at: Point2) -> Option<f64> {
        let (x, y) = (edge_geom::unscaled(at.x), edge_geom::unscaled(at.y));
        let hit = (self.tree).hit(
            [x, y, self.over],
            [0.0, 0.0, -1.0],
            (0.0, f64::INFINITY),
            &|_| true,
        )?;
        Some(self.over - hit.t)
    }

    /// Whether any of the model is over a point.
    fn covered(&self, [x, y, z]: Vector) -> bool {
        let up = [0.0, 0.0, 1.0];
        let far = (0.0, f64::INFINITY);
        (self.tree.hit([x, y, z + 1e-3], up, far, &|_| true)).is_some()
    }

    /// The parts of the top no steeper than `angle` degrees.
    pub fn gentle(&self, angle: f64) -> Result<Gentle, ClipError> {
        let mesh = self.mesh;
        let corners = |of: &[u32; 3]| of.map(|v| mesh.vertices[v as usize].map(f64::from));
        // Which way each triangle faces, by twice its area.
        let faces: Vec<Vector> = (mesh.triangles.iter())
            .map(|triangle| {
                let [a, b, c] = corners(triangle);
                let (u, v) = (add(b, a, -1.0), add(c, a, -1.0));
                [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ]
            })
            .collect();
        let size: Vec<f64> = faces.iter().map(|n| dot(*n, *n).sqrt()).collect();
        let mut round: Vec<Vec<u32>> = vec![Vec::new(); mesh.vertices.len()];
        for (index, triangle) in mesh.triangles.iter().enumerate() {
            if size[index] > 1e-12 {
                for corner in triangle {
                    round[*corner as usize].push(index as u32);
                }
            }
        }
        let gate = (angle + EDGE_TOLERANCE).min(89.0).to_radians().cos();
        let crease = CREASE.to_radians().cos();
        let mut out = Gentle::default();
        let mut parts: Vec<Polygon> = Vec::new();
        for (index, triangle) in mesh.triangles.iter().enumerate() {
            if size[index] <= 1e-12 || faces[index][2] / size[index] < gate {
                continue;
            }
            let own = faces[index].map(|n| n / size[index]);
            let slope = |corner: u32| {
                let one = (round[corner as usize].iter().map(|other| *other as usize))
                    .filter(|other| dot(faces[*other], own) / size[*other] >= crease)
                    .fold([0.0; 3], |sum, other| add(sum, faces[other], 1.0));
                let length = dot(one, one).sqrt();
                let up = if length > 1e-12 {
                    one[2] / length
                } else {
                    own[2]
                };
                up.clamp(-1.0, 1.0).acos().to_degrees()
            };
            let over = triangle.map(|corner| slope(corner) - angle);
            let part = up_to(corners(triangle), over);
            if part.len() < 3 {
                continue;
            }
            let middle = (part.iter()).fold([0.0; 3], |sum, p| add(sum, *p, 1.0));
            let middle = middle.map(|c| c / part.len() as f64);
            if self.covered(middle) {
                continue;
            }
            let mut points: Vec<Point2> =
                part.iter().map(|p| Point2::from_mm(p[0], p[1])).collect();
            points.dedup();
            if points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            let mut outline = Polygon { points };
            if outline.points.len() < 3 || outline.signed_area_mm2() == 0.0 {
                continue;
            }
            if !outline.is_ccw() {
                outline.points.reverse();
            }
            let heights = || part.iter().map(|p| p[2]);
            out.facets.push(Facet {
                low: heights().fold(f64::INFINITY, f64::min),
                high: heights().fold(f64::NEG_INFINITY, f64::max),
                probe: Point2::from_mm(middle[0], middle[1]),
                slope: own[2].clamp(-1.0, 1.0).acos().to_degrees(),
            });
            parts.push(outline);
        }
        if parts.is_empty() {
            return Ok(out);
        }
        // Closed by a hair where the triangles' projections miss each
        // other; opened, which only takes slivers.
        let whole = edge_clip::union(&parts)?;
        let whole = edge_clip::closing(&whole, scaled(0.01), Join::MITER)?;
        let whole = edge_clip::opening(&whole, scaled(OPENING), Join::MITER)?;
        out.pieces = edge_clip::simplify(&whole, scaled(SIMPLIFY))?;
        Ok(out)
    }
}

/// The part of a triangle where what is `over` at its corners, and runs
/// evenly between, is no more than nothing.
fn up_to(corners: [Vector; 3], over: [f64; 3]) -> Vec<Vector> {
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        if over[i] <= 0.0 {
            out.push(corners[i]);
        }
        if over[i] * over[j] < 0.0 {
            let t = over[i] / (over[i] - over[j]);
            let along = add(corners[j], corners[i], -1.0);
            out.push(add(corners[i], along, t));
        }
    }
    out
}

/// How often a ray from a point crosses a ring.
fn crossings(ring: &Polygon, p: Point2) -> usize {
    let points = &ring.points;
    let sides = points.iter().zip(points.iter().cycle().skip(1));
    sides
        .filter(|(a, b)| {
            (a.y > p.y) != (b.y > p.y) && {
                let along = (p.y - a.y) as f64 / (b.y - a.y) as f64;
                (p.x as f64) < a.x as f64 + along * (b.x - a.x) as f64
            }
        })
        .count()
}

/// Whether a ring, whichever way it runs, goes round a point.
pub(super) fn rounds(ring: &Polygon, p: Point2) -> bool {
    crossings(ring, p) % 2 == 1
}

/// Whether a point is in a region.
pub(super) fn holds(region: &ExPolygon, p: Point2) -> bool {
    region.rings().map(|ring| crossings(ring, p)).sum::<usize>() % 2 == 1
}

#[cfg(test)]
#[path = "surface_tests.rs"]
pub(super) mod tests;
